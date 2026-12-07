use std::path::{Path, PathBuf};
use std::sync::Mutex;

use store::Store;

pub mod analysis;
mod library;
mod model;
mod paths;
pub mod prep;
pub mod rekordbox;
mod store;
pub mod ytm;
pub use ytm::*;

pub use library::*;

pub struct Backend {
    store: Mutex<Store>,
    rekordbox: Mutex<Option<rbox::MasterDb>>,
    data_dir: PathBuf,
}

impl Backend {
    pub fn open() -> anyhow::Result<Self> {
        let data_dir = paths::data_dir();
        std::fs::create_dir_all(&data_dir)?;
        let store = Store::open(&paths::library_db())?;
        Ok(Self {
            store: Mutex::new(store),
            rekordbox: Mutex::new(None),
            data_dir,
        })
    }

    pub fn import_legacy(&self, old_db: &Path) -> anyhow::Result<()> {
        self.store.lock().unwrap().import_legacy(old_db)
    }
}
