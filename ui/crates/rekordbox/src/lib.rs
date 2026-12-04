mod analysis;
mod apply;
mod changes;
mod dump;
mod model;
mod stores;

use rbox::MasterDb;
use rbox::db::{ConnectionOptions, OpenMode};
use std::path::{Path, PathBuf};

pub use analysis::analysis;
pub use apply::apply;
pub use changes::{changes, changes_text};
pub use dump::{catalog, dump};
pub use model::*;
pub use stores::{comparison, plan, plan_text};

pub fn master_db() -> anyhow::Result<PathBuf> {
    match std::env::var_os("DJ_RB_MASTER_DB") {
        Some(path) => Ok(path.into()),
        None => Ok(rbox::core::locate::master_db_path()?),
    }
}

fn resolve(master_db_path: Option<&Path>) -> anyhow::Result<PathBuf> {
    match master_db_path {
        Some(path) => Ok(path.to_owned()),
        None => master_db(),
    }
}

fn open_read_only(path: &Path) -> anyhow::Result<MasterDb> {
    let options = ConnectionOptions {
        open_mode: OpenMode::ReadOnly,
        ..Default::default()
    };
    Ok(MasterDb::new_with_open_options(path, &options)?)
}

fn path_key(path: &str) -> String {
    dj_core::paths::wsl_to_windows(path)
        .replace('\\', "/")
        .to_lowercase()
}

fn rb_path(path: &str) -> String {
    dj_core::paths::wsl_to_windows(path).replace('\\', "/")
}

fn audio_path(path: &str) -> PathBuf {
    dj_core::paths::local_path(path).into()
}

fn library_prefix() -> String {
    dj_core::paths::library_dir()
        .map(|dir| {
            let key = path_key(&dir.to_string_lossy());
            if key.ends_with('/') { key } else { format!("{key}/") }
        })
        .unwrap_or_default()
}

pub fn relative(path: &str) -> String {
    let prefix = library_prefix();
    let normalized = rb_path(path);
    if !prefix.is_empty() && normalized.to_lowercase().starts_with(&prefix) {
        normalized[prefix.len()..].to_owned()
    } else {
        path.to_owned()
    }
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn running() -> bool {
    rbox::is_rekordbox_running()
}
