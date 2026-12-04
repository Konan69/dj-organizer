use std::path::{Path, PathBuf};
use std::sync::Mutex;

use dj_store::Store;

mod library;
pub mod prep;
pub mod rekordbox;
pub mod ytm;
pub use ytm::*;

pub use library::*;

pub struct Backend {
    pub store: Mutex<Store>,
    pub data_dir: PathBuf,
}

impl Backend {
    pub fn open() -> anyhow::Result<Self> {
        let data_dir = dj_core::paths::data_dir();
        std::fs::create_dir_all(&data_dir)?;
        let store = Store::open(&dj_core::paths::library_db())?;
        Ok(Self {
            store: Mutex::new(store),
            data_dir,
        })
    }

    pub fn import_legacy(&self, old_db: &Path) -> anyhow::Result<()> {
        self.store.lock().unwrap().import_legacy(old_db)
    }
}
