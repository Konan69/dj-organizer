//! Rekordbox master.db and ANLZ through rbox.

mod apply;
mod read;

use dj_core::action::{Outcome, RekordboxAction};
use dj_store::Store;
use rbox::{ConnectionOptions, MasterDb, OpenMode};
use std::path::{Path, PathBuf};

pub use read::{analysis, catalog};

/// rekordbox's master.db: `DJ_RB_MASTER_DB` when set (a copy for the POC), else the installed library.
fn master_db() -> anyhow::Result<PathBuf> {
    match std::env::var_os("DJ_RB_MASTER_DB") {
        Some(path) => Ok(path.into()),
        None => Ok(rbox::core::locate::master_db_path()?),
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
    dj_core::paths::wsl_to_windows(path).replace('\\', "/").to_lowercase()
}

fn audio_path(path: &str) -> std::path::PathBuf {
    #[cfg(not(windows))]
    if let Some((drive, rest)) = path.replace('\\', "/").split_once(":/") {
        return format!("/mnt/{}/{rest}", drive.to_ascii_lowercase()).into();
    }
    path.into()
}

pub fn handle(store: &mut Store, action: RekordboxAction) -> Outcome {
    match action {
        RekordboxAction::Status => read::status(store),
        RekordboxAction::Plan => apply::plan(store),
        RekordboxAction::Apply => apply::apply(store),
    }
}
