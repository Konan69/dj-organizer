use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use dj_store::Store;
use serde_json::Value;

mod library;
mod prep;
mod rekordbox;
mod ytm;

pub enum Reply {
    Json(Value),
    Text(String),
    Bytes(Vec<u8>),
}

pub type Outcome = Result<Reply, String>;

pub struct Req<'a> {
    pub method: &'a str,
    pub path: &'a str,
    pub segs: Vec<&'a str>,
    pub query: HashMap<String, String>,
    pub body: Option<Value>,
}

pub struct Backend {
    pub store: Mutex<Store>,
    pub data_dir: PathBuf,
}

impl Backend {
    pub fn open() -> anyhow::Result<Self> {
        let data_dir = dj_core::paths::data_dir();
        std::fs::create_dir_all(&data_dir)?;
        let store = Store::open(&dj_core::paths::library_db())?;
        Ok(Self { store: Mutex::new(store), data_dir })
    }

    pub fn import_legacy(&self, old_db: &Path) -> anyhow::Result<()> {
        self.store.lock().unwrap().import_legacy(old_db)
    }

    pub fn route(&self, method: &str, path_and_query: &str, body: Option<Value>) -> Outcome {
        let (path, query) = match path_and_query.split_once('?') {
            Some((p, q)) => (p, form_urlencoded::parse(q.as_bytes()).into_owned().collect()),
            None => (path_and_query, HashMap::new()),
        };
        let segs = path.split('/').filter(|s| !s.is_empty()).collect();
        let req = Req { method, path, segs, query, body };
        rekordbox::handle(self, &req)
            .or_else(|| prep::handle(self, &req))
            .or_else(|| ytm::handle(self, &req))
            .or_else(|| library::handle(self, &req))
            .unwrap_or_else(|| Err(format!("no route for {method} {path}")))
    }

    pub fn audio_path(&self, track: i64) -> Option<String> {
        library::audio_path(self, track)
    }
}
