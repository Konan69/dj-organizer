use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Result;
use dj_actions::Dispatcher;

pub const SERVER_NAME: &str = "headroom";

pub struct HttpServer {
    pub addr: SocketAddr,
    pub token: String,
}

impl HttpServer {
    pub fn url(&self) -> String {
        format!("http://{}/mcp", self.addr)
    }
}

pub fn serve_stdio(_dispatcher: Arc<Dispatcher>) -> Result<()> {
    todo!()
}

pub fn serve_http(_dispatcher: Arc<Dispatcher>) -> Result<HttpServer> {
    todo!()
}
