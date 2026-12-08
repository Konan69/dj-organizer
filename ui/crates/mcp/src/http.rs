use std::net::{Ipv4Addr, SocketAddr, TcpListener as StdListener};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use anyhow::{Context, Result};
use dj_actions::{Dispatcher, Invalidation, UiCommand};
use rmcp::model::{
    ClientJsonRpcMessage, ClientRequest, ErrorCode, ErrorData, JsonRpcResponse, JsonRpcVersion2_0,
    RequestId, ServerResult,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use uuid::Uuid;

use crate::ipc::{Discovery, Endpoint};
use crate::server::Headroom;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);

pub struct HttpServer {
    pub addr: SocketAddr,
    pub token: String,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
    discovery: Option<Discovery>,
}

impl HttpServer {
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.discovery.take();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn serve_http(dispatcher: Arc<Dispatcher>) -> Result<HttpServer> {
    let listener = StdListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let addr = listener.local_addr()?;
    let token = Uuid::new_v4().to_string();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let listener = {
        let _entered = runtime.enter();
        TcpListener::from_std(listener)?
    };

    let server = Arc::new(Headroom { dispatcher });
    let expected_auth = format!("Bearer {token}");
    let (stop, stopped) = oneshot::channel();
    let worker = thread::Builder::new()
        .name("headroom-mcp-http".into())
        .spawn({
            let server = server.clone();
            move || {
                runtime.block_on(async {
                    tokio::pin!(stopped);
                    loop {
                        let connection = tokio::select! {
                            _ = &mut stopped => break,
                            connection = listener.accept() => connection,
                        };
                        let Ok((stream, _)) = connection else { break };
                        let server = server.clone();
                        let expected_auth = expected_auth.clone();
                        tokio::spawn(async move {
                            let _ = handle(stream, &server, &expected_auth).await;
                        });
                    }
                })
            }
        })?;
    let mut http = HttpServer {
        addr,
        token,
        stop: Some(stop),
        worker: Some(worker),
        discovery: None,
    };
    http.discovery = Discovery::publish(
        server.dispatcher.backend().data_dir(),
        Endpoint {
            addr,
            token: http.token.clone(),
        },
    )?;
    Ok(http)
}

struct Request {
    path: String,
    body: Vec<u8>,
}

struct Response {
    status: &'static str,
    body: Vec<u8>,
}

impl Response {
    fn json(status: &'static str, value: impl Serialize) -> Self {
        Self {
            status,
            body: serde_json::to_vec(&value).expect("HTTP response serializes"),
        }
    }

    fn error(status: &'static str, message: &'static str) -> Self {
        Self::json(status, json!({ "error": message }))
    }

    fn unauthorized() -> Self {
        Self::error("401 Unauthorized", "Missing or invalid bearer token")
    }

    fn bad_request() -> Self {
        Self::error("400 Bad Request", "Invalid HTTP request")
    }

    fn too_large() -> Self {
        Self::error("413 Content Too Large", "Request exceeds size limit")
    }

    async fn send(self, stream: &mut TcpStream) -> std::io::Result<()> {
        let extra = match self.status {
            "401 Unauthorized" => "WWW-Authenticate: Bearer\r\n",
            "405 Method Not Allowed" => "Allow: POST\r\n",
            _ => "",
        };
        let header = format!(
            "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n",
            self.status,
            self.body.len(),
        );
        stream.write_all(header.as_bytes()).await?;
        stream.write_all(&self.body).await?;
        stream.shutdown().await
    }
}

async fn read_request(stream: &mut TcpStream, expected_auth: &str) -> Result<Request, Response> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let header_end = loop {
        let scan_start = bytes.len().saturating_sub(3);
        let read = stream
            .read(&mut chunk)
            .await
            .map_err(|_| Response::bad_request())?;
        if read == 0 {
            return Err(Response::bad_request());
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(index) = bytes[scan_start..]
            .windows(4)
            .position(|value| value == b"\r\n\r\n")
        {
            let header_end = scan_start + index;
            if header_end <= MAX_HEADER_BYTES {
                break header_end;
            }
        }
        if bytes.len() > MAX_HEADER_BYTES + 3 {
            return Err(Response::too_large());
        }
    };

    let header = std::str::from_utf8(&bytes[..header_end]).map_err(|_| Response::bad_request())?;
    let (request_line, headers) = header.split_once("\r\n").unwrap_or((header, ""));
    let mut authorization = headers
        .split("\r\n")
        .filter_map(|line| line.split_once(':'))
        .filter(|(name, _)| name.eq_ignore_ascii_case("authorization"));
    if !authorization
        .next()
        .is_some_and(|(_, value)| value.trim() == expected_auth)
        || authorization.next().is_some()
    {
        return Err(Response::unauthorized());
    }
    let mut parts = request_line.split_ascii_whitespace();
    let (Some(method), Some(path), Some("HTTP/1.1"), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Response::bad_request());
    };
    if method != "POST" {
        return Err(Response::error("405 Method Not Allowed", "Use POST"));
    }
    let path = path.to_owned();

    let mut length = None;
    for line in headers.split("\r\n") {
        let (name, value) = line.split_once(':').ok_or_else(Response::bad_request)?;
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(Response::bad_request());
        }
        if name.eq_ignore_ascii_case("content-length") {
            if length.is_some() {
                return Err(Response::bad_request());
            }
            let value = value.trim();
            if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return Err(Response::bad_request());
            }
            length = Some(value.parse::<usize>().map_err(|_| Response::too_large())?);
        }
    }
    let length = length.unwrap_or(0);
    if length > MAX_BODY_BYTES {
        return Err(Response::too_large());
    }
    let start = header_end + 4;
    let mut body = bytes[start..bytes.len().min(start + length)].to_vec();
    let received = body.len();
    body.resize(length, 0);
    stream
        .read_exact(&mut body[received..])
        .await
        .map_err(|_| Response::bad_request())?;
    Ok(Request { path, body })
}

async fn handle(mut stream: TcpStream, server: &Headroom, expected_auth: &str) -> Result<()> {
    let response = match tokio::time::timeout(
        REQUEST_READ_TIMEOUT,
        read_request(&mut stream, expected_auth),
    )
    .await
    {
        Ok(Ok(request)) => route(server, request),
        Ok(Err(response)) => response,
        Err(_) => Response::error(
            "408 Request Timeout",
            "Request body or headers were incomplete",
        ),
    };
    response
        .send(&mut stream)
        .await
        .context("Write MCP HTTP response")
}

fn route(server: &Headroom, request: Request) -> Response {
    match request.path.as_str() {
        "/mcp" => rpc(server, &request.body),
        "/ipc/ui" => match serde_json::from_slice::<UiCommand>(&request.body) {
            Ok(command) => Response::json("200 OK", server.dispatcher.send_ui(command)),
            Err(_) => Response::bad_request(),
        },
        "/ipc/invalidate" => match serde_json::from_slice::<Vec<Invalidation>>(&request.body) {
            Ok(scopes) => {
                server.dispatcher.invalidate(&scopes);
                Response::json("200 OK", true)
            }
            Err(_) => Response::bad_request(),
        },
        _ => Response::error("404 Not Found", "Unknown endpoint"),
    }
}

fn rpc(server: &Headroom, body: &[u8]) -> Response {
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return rpc_error(
            None,
            ErrorData::new(ErrorCode::PARSE_ERROR, "Invalid JSON", None),
        );
    };
    let id = serde_json::from_value::<RequestId>(value["id"].clone()).ok();
    let request = match serde_json::from_value::<ClientJsonRpcMessage>(value) {
        Ok(ClientJsonRpcMessage::Request(request)) => request,
        Ok(ClientJsonRpcMessage::Notification(_)) if id.is_none() => {
            return Response {
                status: "202 Accepted",
                body: Vec::new(),
            };
        }
        _ => {
            return rpc_error(
                id,
                ErrorData::new(ErrorCode::INVALID_REQUEST, "Invalid JSON-RPC request", None),
            );
        }
    };

    let result: Result<ServerResult, ErrorData> = match request.request {
        ClientRequest::InitializeRequest(request) => Ok(server
            .initialize_http(request.params.protocol_version)
            .into()),
        ClientRequest::PingRequest(_) => Ok(ServerResult::empty(())),
        ClientRequest::ListToolsRequest(_) => Ok(server.tools().into()),
        ClientRequest::CallToolRequest(request) => server.run_tool(request.params).map(Into::into),
        ClientRequest::ListResourcesRequest(_) => Ok(server.resources().into()),
        ClientRequest::ReadResourceRequest(request) => {
            server.resource(request.params.uri).map(Into::into)
        }
        ClientRequest::CustomRequest(ref custom)
            if matches!(
                custom.method.as_str(),
                "initialize" | "tools/call" | "resources/read" | "tools/list" | "resources/list"
            ) =>
        {
            Err(ErrorData::invalid_params(
                "Invalid request parameters",
                None,
            ))
        }
        _ => Err(ErrorData::new(
            ErrorCode::METHOD_NOT_FOUND,
            "Method not found",
            None,
        )),
    };

    match result {
        Ok(mut result) => {
            result.strip_result_type_for_legacy_peer();
            Response::json(
                "200 OK",
                JsonRpcResponse {
                    jsonrpc: JsonRpcVersion2_0,
                    id: request.id,
                    result,
                },
            )
        }
        Err(error) => rpc_error(Some(request.id), error),
    }
}

fn rpc_error(id: Option<RequestId>, error: ErrorData) -> Response {
    Response::json(
        "200 OK",
        json!({ "jsonrpc": "2.0", "id": id, "error": error }),
    )
}
