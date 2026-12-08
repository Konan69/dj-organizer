use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use actions::{Invalidation, Invalidator, LiveStateReader, UiCommand, UiControl};
use anyhow::Result;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DISCOVERY_FILE: &str = "gui-ipc.json";
const GUI_REPLY_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub(crate) struct Endpoint {
    pub(crate) addr: SocketAddr,
    pub(crate) token: String,
}

pub(crate) struct Discovery {
    path: PathBuf,
    endpoint: Endpoint,
}

impl Discovery {
    pub(crate) fn publish(data_dir: &Path, endpoint: Endpoint) -> Result<Option<Self>> {
        if data_dir.as_os_str().is_empty() {
            return Ok(None);
        }
        let path = data_dir.join(DISCOVERY_FILE);
        let temporary = data_dir.join(format!(".{DISCOVERY_FILE}.{}", endpoint.token));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        let result = (|| -> Result<()> {
            serde_json::to_writer(&mut file, &endpoint)?;
            fs::rename(&temporary, &path)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result?;
        Ok(Some(Self { path, endpoint }))
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        if read_endpoint(&self.path).as_ref() == Some(&self.endpoint) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn read_endpoint(path: &Path) -> Option<Endpoint> {
    let file = fs::File::open(path).ok()?;
    serde_json::from_reader(file.take(4096)).ok()
}

pub struct IpcUiBridge {
    path: PathBuf,
}

impl IpcUiBridge {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join(DISCOVERY_FILE),
        }
    }

    fn post<T: Serialize + ?Sized, R: DeserializeOwned>(
        &self,
        path: &str,
        value: &T,
    ) -> Result<Option<R>> {
        let Some(Endpoint { addr, token }) = read_endpoint(&self.path) else {
            return Ok(None);
        };
        let body = serde_json::to_vec(value)?;
        let mut stream = TcpStream::connect_timeout(&addr, GUI_REPLY_TIMEOUT)?;
        stream.set_read_timeout(Some(GUI_REPLY_TIMEOUT))?;
        stream.set_write_timeout(Some(GUI_REPLY_TIMEOUT))?;
        write!(
            stream,
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len(),
        )?;
        stream.write_all(&body)?;

        let mut response = BufReader::new(stream.take(2 * 1024 * 1024));
        let mut line = String::new();
        response.read_line(&mut line)?;
        if !line.starts_with("HTTP/1.1 200 ") {
            return Ok(None);
        }
        loop {
            line.clear();
            if response.read_line(&mut line)? == 0 {
                return Ok(None);
            }
            if line == "\r\n" {
                break;
            }
        }
        Ok(serde_json::from_reader(response)?)
    }
}

impl UiControl for IpcUiBridge {
    fn send(&self, command: UiCommand) -> bool {
        self.post("/ipc/ui", &command)
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    fn live_state(&self) -> Option<Value> {
        self.read()
    }
}

impl LiveStateReader for IpcUiBridge {
    fn read(&self) -> Option<Value> {
        self.post("/ipc/live", &()).ok().flatten()
    }
}

impl Invalidator for IpcUiBridge {
    fn invalidate(&self, scopes: &[Invalidation]) {
        let _ = self.post::<_, bool>("/ipc/invalidate", scopes);
    }
}

pub fn connect_gui_bridge(data_dir: &Path) -> (Arc<dyn UiControl>, Arc<dyn Invalidator>) {
    let bridge = Arc::new(IpcUiBridge::new(data_dir));
    (bridge.clone(), bridge)
}
