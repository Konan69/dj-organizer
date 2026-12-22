use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use actions::{
    Action, Invalidation, Invalidator, LiveStateReader, NoopAnalysis, NoopInvalidator, NoopUi, Tab,
    UiCommand, UiControl,
};
use anyhow::Result;
use backend::Backend;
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
    let cases = [
        ("library_summary", json!({})),
        (
            "search_tracks",
            json!({"query": "house", "playlist_id": 1, "key": "8A", "bpm_min": 120, "bpm_max": 130, "limit": 5}),
        ),
        ("track_details", json!({"track": 1})),
        ("visual_score", json!({"track": 1, "lyric_start": 12})),
        ("rehearse_visual", json!({"track": 1, "seconds": [3.5], "yaw": 45.0, "wgsl": "fn scene(){}", "direction": null})),
        ("select_visual", json!({"revision": "builtin"})),
        ("analyze_tracks", json!({"tracks": [1]})),
        (
            "playlist_membership",
            json!({"playlist": 1, "tracks": [1], "add": true}),
        ),
        ("move_tracks", json!({"from": 1, "to": 2, "tracks": [1]})),
        (
            "edit_sections",
            json!({"track": 1, "sections": [{"start": 0, "end": 4, "label": "Intro", "kind": 1, "mood": 2}]}),
        ),
        ("library_quality", json!({"below_kbps":192})),
        ("discover_music", json!({"query":"ISOxo"})),
        ("sync_music", json!({"discover":false})),
        ("music_gaps", json!({"playlist_id":1})),
        ("download_tracks", json!({"folder":"House","video_ids":["abcdefghijk"]})),
        ("download_status", json!({"job_id":"job-1"})),
        ("export_rekordbox", json!({"set_id":"set-1","path":"set.m3u8"})),
        ("set_cue", json!({"track":1,"time":3.5,"hot_slot":1,"memory_id":null,"label":"Entry"})),
        ("taste_memory", json!({"notes":"Prefer sparse intros"})),
        ("update_track_note", json!({"set_id":null,"track":1,"notes":"First drop"})),
        ("save_sequence", json!({"set_id":null,"index":null,"name":"Bridge","track_ids":[1,2],"notes":"Drop"})),
        ("audition_pair", json!({"tracks":[1,2], "starts":[64.5, 32.25], "match_tempo":true, "listen_with_astra":false})),
        ("index_fingerprints", json!({"tracks":[1,2]})),
        ("list_sets", json!({})),
        ("get_set", json!({"set_id": "set-1"})),
        (
            "create_set",
            json!({"name": "Friday", "from_current": true}),
        ),
        ("open_set", json!({"id": "set-1"})),
        ("rename_set", json!({"id": "set-1", "name": "Saturday"})),
        ("delete_set", json!({"id": "set-1"})),
        (
            "set_tracks",
            json!({"set_id": "set-1", "track_ids": [1, 2]}),
        ),
        (
            "update_transition",
            json!({"set_id": "set-1", "from_track": 1, "to_track": 2, "bars": 8, "preset": "bass-swap", "notes": "Swap", "rehearsal": "works", "offset_beats": 0.5}),
        ),
        (
            "suggest_next",
            json!({"set_id": "set-1", "after_index": 0, "limit": 3}),
        ),
        ("set_gaps", json!({"set_id": "set-1"})),
        ("preview_play", json!({"track": 1})),
        ("preview_pause", json!({})),
        ("show_tab", json!({"tab": "learn"})),
        ("select_track", json!({"track": 1})),
        ("live_status", json!({})),
        ("deck_load", json!({"deck": 1, "track": 1, "cue_sec": 3.5})),
        (
            "deck_transport",
            json!({"deck": 2, "playing": true, "cue": false, "seek_sec": 4, "jump_bars": -8}),
        ),
        (
            "deck_controls",
            json!({
                "deck": 1, "eq_low": 0, "eq_mid": 0.5, "eq_high": 1, "trim": 0.5,
                "cfx": 0.5, "fader": 1, "echo": true, "echo_level": 0.4,
                "key_lock": true, "key_shift": 1.0, "separate_stems": true,
                "stem_mutes": [false, false, false, false],
                "stem_gains": [1.0, 1.0, 1.0, 1.0],
                "loop_bars": 4, "loop_active": true, "sync": false
            }),
        ),
        ("crossfader", json!({"value": 0.5})),
        (
            "headphone_cue",
            json!({"deck": 2, "enabled": true, "mix": 0.5}),
        ),
        (
            "start_drill",
            json!({"from_track": 1, "to_track": 2, "bars": 8, "preset": "bass-swap", "mode": "free"}),
        ),
        (
            "record_attempt",
            json!({"recording":true}),
        ),
        ("list_attempts", json!({"limit": 5})),
        ("get_attempt", json!({"attempt_id": 1})),
        (
            "review_attempt",
            json!({"attempt_id": 1, "rating": "landed", "notes": "Good"}),
        ),
        ("list_learn_videos", json!({})),
        ("list_lessons", json!({})),
        ("inspect_video_moment", json!({"video_id":"abcdefghijk", "moment":12, "listen_with_astra":true})),
        ("inspect_audio", json!({"track":1, "attempt_id":null, "moment":12, "listen_with_astra":false})),
        ("generate_lesson", json!({"video_id": "abcdefghijk","moment": 12, "exercise": "cut", "pair": [1,2], "listen_for": "Listen for the first kick.", "title":"Catch the kick", "guide":[{"title":"Play", "instruction":"Press PLAY on deck 1", "until":["hear1"]}], "try_it":"Cut the fader.", "reflect":"Did both kicks overlap?", "cue_points":null, "leave_gap":false})),
        (
            "save_learn_video",
            json!({"url": "https://youtu.be/abcdefghijk", "kind": "set", "topic": "house", "title": "Mix", "notes": "First track", "chapters": [{"start": 0, "title": "Opening"}]}),
        ),
        (
            "update_learn_video",
            json!({"video_id": "abcdefghijk", "status": "watching", "notes": "Good", "position": 20, "topic": "house"}),
        ),
        ("remove_learn_video", json!({"video_id": "abcdefghijk"})),
        (
            "decompose_mix",
            json!({"video_id": "abcdefghijk", "audio_path": "mix.wav"}),
        ),
        ("get_mix_decomposition", json!({"video_id": "abcdefghijk"})),
        (
            "match_audio_library",
            json!({"path": "mix.wav", "start_sec": 0, "duration_sec": 5, "limit": 2}),
        ),
        (
            "send_mix_to_set",
            json!({"video_id": "abcdefghijk", "set_name": "Mix", "set_id": "set-1"}),
        ),
    ];
    assert_eq!(tools.len(), cases.len());
    for (name, arguments) in cases {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert!(!tool["description"].as_str().unwrap().is_empty());
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object");
        let properties = schema["properties"].as_object().unwrap();
        assert!(!properties.contains_key("action"));
        assert_eq!(
            properties.len(),
            arguments.as_object().unwrap().len(),
            "{name}"
        );
        assert_schema_refs_resolve(schema, schema);

        let mut tagged = arguments;
        tagged["action"] = json!(name);
        let action: Action = serde_json::from_value(tagged.clone())?;
        assert_eq!(serde_json::to_value(action)?["action"], name);
        let required = schema["required"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        assert!(
            required
                .iter()
                .all(|field| properties.contains_key(field.as_str().unwrap()))
        );
        for field in properties.keys() {
            let mut invalid = tagged.clone();
            assert!(
                invalid.as_object_mut().unwrap().remove(field).is_some(),
                "{name}: {field}"
            );
            assert_eq!(
                serde_json::from_value::<Action>(invalid.clone()).is_err(),
                required.iter().any(|required| required == field),
                "{name}: {field}",
            );
            invalid[field] = json!({"invalid": true});
            assert!(
                serde_json::from_value::<Action>(invalid).is_err(),
                "{name}: {field}"
            );
        }
    }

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
    for name in [
        "apply_rekordbox",
        "apply_fs",
        "delete_files",
        "stage_deletes",
    ] {
        assert!(tools.iter().all(|tool| tool["name"] != name));
        let forbidden = rpc(&server, "tools/call", json!({ "name": name }))?;
        assert_eq!(forbidden["error"]["code"], -32602);
    }

    let listed = rpc(&server, "resources/list", Value::Null)?;
    let resources = listed["result"]["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 6);
    for uri in [
        "headroom://library",
        "headroom://sets",
        "headroom://set/active",
        "headroom://live",
        "headroom://attempts",
        "headroom://learn",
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
            "headroom://set/active" => {
                assert_eq!(value["draft"]["name"], "My first set");
                assert_eq!(value["gaps"], json!([]));
            }
            "headroom://live" => assert_eq!(value, json!({"available": false})),
            "headroom://attempts" => assert_eq!(value, json!([])),
            "headroom://learn" => assert_eq!(value, json!({"videos": [], "decompositions": []})),
            _ => unreachable!(),
        }
    }
    Ok(())
}

fn assert_schema_refs_resolve(schema: &Value, item: &Value) {
    match item {
        Value::Object(fields) => {
            if let Some(reference) = fields.get("$ref") {
                let pointer = reference.as_str().unwrap().strip_prefix('#').unwrap();
                assert!(schema.pointer(pointer).is_some(), "{pointer}");
            }
            for value in fields.values() {
                assert_schema_refs_resolve(schema, value);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_schema_refs_resolve(schema, item);
            }
        }
        _ => {}
    }
}

#[test]
fn http_rejects_missing_and_invalid_tokens_on_every_route() -> Result<()> {
    let server = headless()?;
    assert_eq!(server.addr.ip(), Ipv4Addr::LOCALHOST);
    assert_eq!(Uuid::parse_str(&server.token)?.get_version_num(), 4);
    for path in ["/mcp", "/ipc/ui", "/ipc/invalidate", "/ipc/live"] {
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
    live: Option<Value>,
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

impl LiveStateReader for Gui {
    fn read(&self) -> Option<Value> {
        self.live.clone()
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

    let live = json!({
        "available": true,
        "decks": [{"deck": 1, "playing": true}, {"deck": 2, "playing": false}],
        "controller": {"name": "DDJ-FLX4"},
    });
    let gui = Arc::new(Gui {
        live: Some(live.clone()),
        ..Gui::default()
    });
    let stdio_dispatcher = Arc::new(Dispatcher::new(
        Arc::new(Backend::open_in_memory()?),
        ui.clone(),
        invalidator.clone(),
        Arc::new(NoopAnalysis),
    ));
    let stdio_handler = server::Headroom {
        dispatcher: stdio_dispatcher,
    };
    let read_live = || -> Result<Value> {
        let result =
            stdio_handler.run_tool(serde_json::from_value(json!({"name": "live_status"}))?)?;
        Ok(result.structured_content.unwrap()["data"].clone())
    };
    assert_eq!(read_live()?, json!({"available": false}));
    let server = serve_http(Arc::new(
        Dispatcher::new(
            Arc::new(Backend::open_in(path.to_path_buf())?),
            gui.clone(),
            gui.clone(),
            Arc::new(NoopAnalysis),
        )
        .with_live_state(gui.clone()),
    ))?;
    assert_eq!(read_live()?, live);
    assert_eq!(IpcUiBridge::new(path).read(), Some(live.clone()));
    let resource = stdio_handler.resource("headroom://live".into())?;
    let contents = serde_json::to_value(resource)?;
    assert_eq!(
        serde_json::from_str::<Value>(contents["contents"][0]["text"].as_str().unwrap())?,
        live
    );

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
    assert_eq!(read_live()?, json!({"available": false}));
    invalidator.invalidate(&[Invalidation::Library]);
    assert_eq!(gui.commands.lock().unwrap().len(), 1);
    assert_eq!(gui.invalidation.lock().unwrap().len(), 1);
    Ok(())
}

fn call_tool(server: &HttpServer, name: &str, arguments: Value) -> Result<Value> {
    let response = rpc(
        server,
        "tools/call",
        json!({ "name": name, "arguments": arguments }),
    )?;
    assert!(response.get("error").is_none(), "{response}");
    Ok(response["result"].clone())
}

#[test]
fn live_tools_dispatch_to_gui_and_reject_invalid_arguments() -> Result<()> {
    let backend = Arc::new(Backend::open_in_memory()?);
    let from = backend.register_audio_file(Path::new("From.wav"))?;
    let to = backend.register_audio_file(Path::new("To.wav"))?;
    let live = json!({"available": true, "decks": [{"deck": 1}, {"deck": 2}]});
    let gui = Arc::new(Gui {
        live: Some(live.clone()),
        ..Gui::default()
    });
    let server = serve_http(Arc::new(
        Dispatcher::new(backend, gui.clone(), gui.clone(), Arc::new(NoopAnalysis))
            .with_live_state(gui.clone()),
    ))?;
    assert_eq!(
        call_tool(&server, "live_status", json!({}))?["structuredContent"]["data"],
        live
    );

    for (name, arguments) in [
        (
            "deck_load",
            json!({"deck": 1, "track": from, "cue_sec": 3.5}),
        ),
        (
            "deck_transport",
            json!({"deck": 2, "playing": true, "cue": false, "seek_sec": 4.0, "jump_bars": -8}),
        ),
        (
            "deck_controls",
            json!({"deck": 1, "eq_low": 0.0, "eq_mid": 0.5, "eq_high": 1.0, "cfx": 0.5, "fader": 1.0, "echo": true, "loop_bars": 4, "loop_active": true, "sync": false}),
        ),
        ("crossfader", json!({"value": 0.5})),
        (
            "headphone_cue",
            json!({"deck": 2, "enabled": true, "mix": 0.5}),
        ),
        (
            "start_drill",
            json!({"from_track": from, "to_track": to, "bars": 8, "preset": "bass-swap", "mode": "run_through"}),
        ),
    ] {
        let result = call_tool(&server, name, arguments.clone())?;
        let outcome = &result["structuredContent"];
        assert_eq!(outcome["ui_dispatched"], true, "{name}: {result}");
        assert_eq!(outcome["data"], arguments, "{name}");
    }

    for (name, arguments, error) in [
        (
            "deck_load",
            json!({"deck": 0, "track": from}),
            "deck must be 1 or 2",
        ),
        ("deck_transport", json!({"deck": 3}), "deck must be 1 or 2"),
        (
            "deck_controls",
            json!({"deck": 1, "eq_low": 2}),
            "eq_low must be between 0 and 1",
        ),
        (
            "crossfader",
            json!({"value": -0.1}),
            "value must be between 0 and 1",
        ),
        (
            "headphone_cue",
            json!({"deck": 1, "enabled": true, "mix": 1.1}),
            "mix must be between 0 and 1",
        ),
        (
            "start_drill",
            json!({"from_track": from, "to_track": to, "bars": 0}),
            "bars must be between 1 and 64",
        ),
    ] {
        let result = call_tool(&server, name, arguments)?;
        assert_eq!(result["isError"], true, "{name}: {result}");
        assert_eq!(result["content"][0]["text"], error);
    }

    assert_eq!(
        serde_json::to_value(&*gui.commands.lock().unwrap())?,
        json!([
            {"command": "deck_load", "deck": 1, "track": from, "cue_sec": 3.5},
            {"command": "deck_transport", "deck": 2, "playing": true, "cue": false, "seek_sec": 4.0, "jump_bars": -8},
            {"command": "deck_controls", "deck": 1, "eq_low": 0.0, "eq_mid": 0.5, "eq_high": 1.0, "cfx": 0.5, "fader": 1.0, "echo": true, "loop_bars": 4, "loop_active": true, "sync": false},
            {"command": "crossfader", "value": 0.5},
            {"command": "headphone_cue", "deck": 2, "enabled": true, "mix": 0.5},
            {"command": "start_drill", "from_track": from, "to_track": to, "bars": 8, "preset": "bass-swap", "mode": "run_through"},
            {"command": "show_tab", "tab": "perform"},
        ])
    );
    Ok(())
}

#[test]
fn practice_and_learn_tools_return_reads_and_validation_errors() -> Result<()> {
    let server = headless()?;
    let temp = TempDir(std::env::temp_dir().join(format!("headroom-match-{}", Uuid::new_v4())));
    std::fs::create_dir(&temp.0)?;
    let path = temp.0.join("mix.wav");
    let sample_rate = 22_050u32;
    let data_len = sample_rate * 4 * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data_len).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend([1, 0, 1, 0]);
    wav.extend(sample_rate.to_le_bytes());
    wav.extend((sample_rate * 2).to_le_bytes());
    wav.extend([2, 0, 16, 0]);
    wav.extend(b"data");
    wav.extend(data_len.to_le_bytes());
    wav.resize(wav.len() + data_len as usize, 0);
    std::fs::write(&path, wav)?;

    for (name, arguments, expected) in [
        ("list_attempts", json!({"limit": 2}), json!([])),
        ("list_learn_videos", json!({}), json!([])),
        (
            "get_mix_decomposition",
            json!({"video_id": "mix"}),
            json!({"video_id": "mix", "segments": []}),
        ),
        (
            "match_audio_library",
            json!({"path": path, "start_sec": 0, "duration_sec": 4, "limit": 2}),
            json!([]),
        ),
    ] {
        let result = call_tool(&server, name, arguments)?;
        assert_eq!(
            result["structuredContent"]["data"], expected,
            "{name}: {result}"
        );
    }

    for (name, arguments, error) in [
        (
            "get_attempt",
            json!({"attempt_id": -1}),
            "Attempt not found",
        ),
        (
            "record_attempt",
            json!({"recording":true}),
            "Open Headroom to record a take",
        ),
        (
            "review_attempt",
            json!({"attempt_id": -1, "rating": "unknown"}),
            "Invalid attempt rating",
        ),
        (
            "save_learn_video",
            json!({"url": ""}),
            "url must not be empty",
        ),
        (
            "update_learn_video",
            json!({"video_id": "mix", "status": "unknown"}),
            "Invalid Learn status",
        ),
        (
            "match_audio_library",
            json!({"path": ""}),
            "path must not be empty",
        ),
    ] {
        let result = call_tool(&server, name, arguments)?;
        assert_eq!(result["isError"], true, "{name}: {result}");
        assert_eq!(result["content"][0]["text"], error);
    }
    Ok(())
}
