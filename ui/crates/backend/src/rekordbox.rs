mod anlz;
mod apply;
mod changes;
mod dump;
mod import;
mod model;
mod stores;

use crate::Backend;
use rbox::MasterDb;
use rbox::db::{ConnectionOptions, OpenMode};
use std::path::{Path, PathBuf};

pub use import::ImportReport;
pub use model::*;

pub(crate) fn master_db() -> anyhow::Result<PathBuf> {
    match std::env::var_os("DJ_RB_MASTER_DB") {
        Some(path) => Ok(path.into()),
        None => Ok(rbox::core::locate::master_db_path()?),
    }
}

pub(crate) fn artwork(location: &str) -> Option<Vec<u8>> {
    let share = master_db().ok()?.parent()?.join("share");
    let analysis = anlz::resolve(&share, location).ok()?;
    let key = analysis.parent()?.strip_prefix(share.join("PIONEER/USBANLZ")).ok()?;
    std::fs::read(share.join("PIONEER/Artwork").join(key).join("artwork.jpg")).ok()
}

fn open_read_only(path: &Path) -> anyhow::Result<MasterDb> {
    let options = ConnectionOptions {
        open_mode: OpenMode::ReadOnly,
        ..Default::default()
    };
    Ok(MasterDb::new_with_open_options(path, &options)?)
}

impl Backend {
    fn rekordbox_master(&self) -> anyhow::Result<MasterDb> {
        let mut stored = self.rekordbox.lock().unwrap();
        if let Some(db) = stored.as_ref() {
            return Ok(db.clone());
        }
        let db = open_read_only(&master_db()?)?;
        *stored = Some(db.clone());
        Ok(db)
    }
}

pub(crate) fn path_key(path: &str) -> String {
    crate::paths::wsl_to_windows(path)
        .replace('\\', "/")
        .to_lowercase()
}

fn rb_path(path: &str) -> String {
    crate::paths::wsl_to_windows(path).replace('\\', "/")
}

fn audio_path(path: &str) -> PathBuf {
    crate::paths::local_path(path).into()
}

fn library_prefix() -> String {
    crate::paths::library_dir()
        .map(|dir| {
            let key = path_key(&dir.to_string_lossy());
            if key.ends_with('/') {
                key
            } else {
                format!("{key}/")
            }
        })
        .unwrap_or_default()
}

pub fn library_relative(path: &str) -> String {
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
