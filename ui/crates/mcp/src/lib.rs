mod http;
pub mod ipc;
mod server;

use std::sync::Arc;

use anyhow::Result;
use dj_actions::Dispatcher;
use rmcp::ServiceExt;

pub use http::{HttpServer, serve_http};
pub use ipc::{IpcUiBridge, connect_gui_bridge};

pub const SERVER_NAME: &str = "headroom";

pub fn serve_stdio(dispatcher: Arc<Dispatcher>) -> Result<()> {
    fn run(dispatcher: Arc<Dispatcher>) -> Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                server::Headroom { dispatcher }
                    .serve(rmcp::transport::stdio())
                    .await?
                    .waiting()
                    .await?;
                Ok(())
            })
    }

    if tokio::runtime::Handle::try_current().is_ok() {
        return std::thread::Builder::new()
            .name("headroom-mcp-stdio".into())
            .spawn(move || run(dispatcher))?
            .join()
            .map_err(|_| anyhow::anyhow!("MCP stdio thread panicked"))?;
    }
    run(dispatcher)
}

#[cfg(test)]
mod tests;
