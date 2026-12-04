mod exports;
mod sets;
mod suggestions;
mod transition;

use anyhow::{Result, anyhow};
use dj_core::model::{PlaylistId, TrackId};
use dj_store::Store;
use std::collections::HashSet;

pub use exports::{m3u8, run_sheet};
pub use sets::{Draft, OpenedSet, Registry, SetSummary};
pub use suggestions::{
    Gap, GapKind, NativeScope, Priority, SuggestionModel, SuggestionRequest, TrackFacts,
};
pub use transition::{
    Band, Eq, Fx, Mode, Point, PointKind, Preset, Rehearsal, Transition, anchors,
};

pub struct PrepPlaylist {
    pub id: PlaylistId,
    pub name: String,
    pub track_ids: Vec<TrackId>,
    pub unavailable: Vec<TrackId>,
}

pub fn playlist(store: &Store, playlist_id: PlaylistId) -> Result<PrepPlaylist> {
    let playlist = store
        .playlists()?
        .into_iter()
        .find(|playlist| playlist.id == playlist_id)
        .ok_or_else(|| anyhow!("Playlist not found"))?;
    let pending = pending_deletes(store)?;
    let mut track_ids = Vec::new();
    let mut unavailable = Vec::new();
    for id in playlist.track_ids {
        if store
            .track(id)?
            .is_some_and(|track| !track.missing && !pending.contains(&id))
        {
            track_ids.push(id);
        } else {
            unavailable.push(id);
        }
    }
    Ok(PrepPlaylist {
        id: playlist.id,
        name: playlist.name,
        track_ids,
        unavailable,
    })
}

fn pending_deletes(store: &Store) -> Result<HashSet<TrackId>> {
    let mut query = store.conn.prepare("SELECT track_id FROM pending_deletes")?;
    Ok(query
        .query_map([], |row| row.get(0))?
        .collect::<std::result::Result<_, _>>()?)
}

fn filename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
