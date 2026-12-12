use std::path::{Path, PathBuf};
use std::sync::Mutex;

use store::Store;

pub mod analysis;
pub mod analysis_write;
pub mod lessons;
mod library;
pub mod loudness_gain;
mod model;
mod paths;
pub mod practice;
pub mod prep;
pub mod rekordbox;
mod store;
pub mod ytm;
pub use ytm::*;

pub use library::*;
pub use paths::{data_dir, windows_to_wsl};

pub struct Backend {
    store: Mutex<Store>,
    rekordbox: Mutex<Option<rbox::MasterDb>>,
    data_dir: PathBuf,
}

impl Backend {
    pub fn open() -> anyhow::Result<Self> {
        let data_dir = paths::data_dir();
        Self::open_in(data_dir)
    }

    pub fn open_library() -> anyhow::Result<Self> {
        let backend = Self::open()?;
        backend.refresh_local_tracks()?;
        Ok(backend)
    }

    fn refresh_local_tracks(&self) -> anyhow::Result<()> {
        let custom_data = std::env::var_os("DJ_DATA_DIR").is_some();
        if (!custom_data || std::env::var_os("DJ_LIBRARY_DIR").is_some())
            && paths::library_dir()?.is_dir()
        {
            self.rescan(false)?;
        }
        Ok(())
    }

    pub fn open_in(data_dir: PathBuf) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&data_dir)?;
        let store = Store::open(&data_dir.join("library.db"))?;
        Ok(Self {
            store: Mutex::new(store),
            rekordbox: Mutex::new(None),
            data_dir,
        })
    }

    pub fn open_in_memory() -> anyhow::Result<Self> {
        let store = Store::open(Path::new(":memory:"))?;
        Ok(Self {
            store: Mutex::new(store),
            rekordbox: Mutex::new(None),
            data_dir: PathBuf::new(),
        })
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    pub fn visual_revision(&self, key: &str) -> anyhow::Result<Option<String>> {
        self.store.lock().unwrap().meta_get(&format!("visual:{key}"))
    }

    pub fn store_visual_revision(&self, key: &str, value: &str) -> anyhow::Result<()> {
        self.store.lock().unwrap().meta_set(&format!("visual:{key}"), value)
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }

    pub fn import_legacy(&self, old_db: &Path) -> anyhow::Result<()> {
        self.store.lock().unwrap().import_legacy(old_db)
    }
}
