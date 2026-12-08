use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use dj_actions::{
    Invalidation, Invalidator, NoopAnalysis, NoopInvalidator, NoopUi, Tab, UiCommand, UiControl,
};
use dj_backend::Backend;
use serde_json::{Value, json};
use uuid::Uuid;

use super::*;

fn post(server: &HttpServer, path: &str, token: Option<&str>, body: Value) -> Result<(u16, Value)> {
    let mut stream = TcpStream::connect(server.addr)?;
    let auth = token.map_or(String::new(), |token| {
        format!("Authorization: Bearer {token}\r\n")
    });
    let body = serde_json::to_vec(&body)?;
    let mut request = format!(
        "POST {path} HTTP/1.1\r\nHost: {}\r\n{auth}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        server.addr,
        body.len(),
    ).into_bytes();
    request.extend(body);
    stream.write_all(&request)?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let (header, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(header.starts_with("HTTP/1.1 "));
    assert!(header.contains("Content-Type: application/json\r\n"));
    let status = header.split_ascii_whitespace().nth(1).unwrap().parse()?;
    Ok((
        status,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_str(body)?
        },
    ))
}

fn rpc(server: &HttpServer, method: &str, params: Value) -> Result<Value> {
    let mut request = json!({ "jsonrpc": "2.0", "id": "test", "method": method });
    if !params.is_null() {
        request["params"] = params;
    }
    let (status, body) = post(server, "/mcp", Some(&server.token), request)?;
    assert_eq!(status, 200);
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], "test");
    Ok(body)
}

fn headless() -> Result<HttpServer> {
    serve_http(Arc::new(Dispatcher::new(
        Arc::new(Backend::open_in_memory()?),
        Arc::new(NoopUi),
        Arc::new(NoopInvalidator),
        Arc::new(NoopAnalysis),
    )))
}

#[test]
fn authenticated_http_exposes_typed_tools_and_resources() -> Result<()> {
    let server = headless()?;
    let initialized = rpc(
        &server,
        "initialize",
        json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": { "name": "test", "version": "1.0" },
        }),
    )?;
    assert_eq!(initialized["result"]["serverInfo"]["name"], SERVER_NAME);
    assert_eq!(initialized["result"]["protocolVersion"], "2025-03-26");
    assert!(initialized["result"]["capabilities"]["tools"].is_object());
    assert!(initialized["result"]["capabilities"]["resources"].is_object());
    assert_eq!(
        post(
            &server,
            "/mcp",
            Some(&server.token),
            json!({
                "jsonrpc": "2.0", "method": "notifications/initialized",
            })
        )?
        .0,
        202
    );
    assert!(rpc(&server, "ping", Value::Null)?["result"].is_object());

    let listed = rpc(&server, "tools/list", Value::Null)?;
    let tools = listed["result"]["tools"].as_array().unwrap();
    let mut names: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "analyze_tracks",
            "create_set",
            "delete_set",
            "edit_sections",
            "get_set",
            "library_summary",
            "list_sets",
            "move_tracks",
            "open_set",
            "playlist_membership",
            "preview_pause",
            "preview_play",
            "rename_set",
            "search_tracks",
            "select_track",
            "set_gaps",
            "set_tracks",
            "show_tab",
            "suggest_next",
            "track_details",
            "update_transition",
        ]
    );
    let sections = tools
        .iter()
        .find(|tool| tool["name"] == "edit_sections")
        .unwrap();
    let schema = &sections["inputSchema"];
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["properties"]["sections"]["type"], "array");
    let section_ref = schema["properties"]["sections"]["items"]["$ref"]
        .as_str()
        .unwrap();
    assert_eq!(
        schema
            .pointer(section_ref.strip_prefix('#').unwrap())
            .unwrap()["type"],
        "object"
    );
    assert!(
        !schema["properties"]
            .as_object()
            .unwrap()
            .contains_key("action")
    );

    let result = rpc(&server, "tools/call", json!({ "name": "library_summary" }))?;
    assert_eq!(
        result["result"]["structuredContent"]["data"]["track_count"],
        0
    );
    let invalid = rpc(
        &server,
        "tools/call",
        json!({ "name": "select_track", "arguments": { "track": "x" } }),
    )?;
    assert_eq!(invalid["error"]["code"], -32602);
    let forbidden = rpc(&server, "tools/call", json!({ "name": "apply_fs" }))?;
    assert_eq!(forbidden["error"]["code"], -32602);

    let listed = rpc(&server, "resources/list", Value::Null)?;
    let resources = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 3);
    for uri in [
        "headroom://library",
        "headroom://sets",
        "headroom://set/active",
    ] {
        assert!(resources.iter().any(|resource| resource["uri"] == uri));
        let read = rpc(&server, "resources/read", json!({ "uri": uri }))?;
        let contents = &read["result"]["contents"][0];
        assert_eq!(contents["uri"], uri);
        assert_eq!(contents["mimeType"], "application/json");
        let value: Value = serde_json::from_str(contents["text"].as_str().unwrap())?;
        match uri {
            "headroom://library" => assert_eq!(value["track_count"], 0),
            "headroom://sets" => assert_eq!(value[0]["name"], "My first set"),
            _ => {
                assert_eq!(value["draft"]["name"], "My first set");
                assert_eq!(value["gaps"], json!([]));
            }
        }
    }
    Ok(())
}

#[test]
fn http_rejects_missing_and_invalid_tokens_on_every_route() -> Result<()> {
    let server = headless()?;
    assert_eq!(server.addr.ip(), Ipv4Addr::LOCALHOST);
    assert_eq!(Uuid::parse_str(&server.token)?.get_version_num(), 4);
    for path in ["/mcp", "/ipc/ui", "/ipc/invalidate"] {
        for token in [None, Some("wrong-token")] {
            let (status, body) = post(&server, path, token, Value::Null)?;
            assert_eq!(status, 401);
            assert!(body["error"].is_string());
        }
    }
    Ok(())
}

#[derive(Default)]
struct Gui {
    commands: Mutex<Vec<UiCommand>>,
    invalidation: Mutex<Vec<Invalidation>>,
}

impl UiControl for Gui {
    fn send(&self, command: UiCommand) -> bool {
        self.commands.lock().unwrap().push(command);
        true
    }
}

impl Invalidator for Gui {
    fn invalidate(&self, scopes: &[Invalidation]) {
        self.invalidation.lock().unwrap().extend_from_slice(scopes);
    }
}

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn bridge_forwards_to_live_gui_and_falls_back_headless() -> Result<()> {
    let temp = TempDir(std::env::temp_dir().join(format!("headroom-ipc-{}", Uuid::new_v4())));
    let path: &Path = &temp.0;
    let discovery = path.join("gui-ipc.json");
    let (ui, invalidator) = connect_gui_bridge(path);
    assert!(!ui.send(UiCommand::PreviewPause));

    let gui = Arc::new(Gui::default());
    let server = serve_http(Arc::new(Dispatcher::new(
        Arc::new(Backend::open_in(path.to_path_buf())?),
        gui.clone(),
        gui.clone(),
        Arc::new(NoopAnalysis),
    )))?;
    let endpoint = std::fs::read(&discovery)?;
    let command = UiCommand::ShowTab { tab: Tab::Set };
    assert!(ui.send(command.clone()));
    invalidator.invalidate(&[Invalidation::Sets]);
    assert_eq!(gui.commands.lock().unwrap().as_slice(), [command]);
    assert_eq!(
        gui.invalidation.lock().unwrap().as_slice(),
        [Invalidation::Sets]
    );

    let addr = server.addr;
    drop(server);
    assert!(!discovery.exists());
    assert!(TcpStream::connect(addr).is_err());
    std::fs::write(&discovery, endpoint)?;
    assert!(!ui.send(UiCommand::PreviewPause));
    invalidator.invalidate(&[Invalidation::Library]);
    assert_eq!(gui.commands.lock().unwrap().len(), 1);
    assert_eq!(gui.invalidation.lock().unwrap().len(), 1);
    Ok(())
}
