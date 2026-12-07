use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::Backend;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub tracks_matched: usize,
    pub tracks_added: usize,
    pub track_info: usize,
    pub playlists: usize,
    pub folders: usize,
    pub smart_lists: usize,
    pub histories: usize,
    pub memberships: usize,
    pub history_entries: usize,
    pub tags: usize,
    pub tag_links: usize,
    pub cues: usize,
    pub beats: usize,
    pub sections: usize,
    pub key_segments: usize,
    pub curves: usize,
    pub issues: Vec<String>,
}

impl Backend {
    pub fn import_rekordbox(&self) -> Result<ImportReport> {
        todo!("Unit A: copy the read-only rekordbox library into the store as source rekordbox")
    }
}
