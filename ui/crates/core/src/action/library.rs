use crate::model::{PlaylistId, TrackId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LibraryAction {
    ListTracks { query: Option<String>, playlist: Option<PlaylistId> },
    ListPlaylists,
    CreatePlaylist { name: String },
    RenamePlaylist { playlist: PlaylistId, name: String },
    DeletePlaylist { playlist: PlaylistId },
    AddToPlaylist { playlist: PlaylistId, tracks: Vec<TrackId> },
    RemoveFromPlaylist { playlist: PlaylistId, tracks: Vec<TrackId> },
    MoveTracks { from: PlaylistId, to: PlaylistId, tracks: Vec<TrackId> },
    SetFavorite { track: TrackId, favorite: bool },
    EditTrack { track: TrackId, title: Option<String>, artist: Option<String> },
    QueueDelete {
        tracks: Vec<TrackId>,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    UnqueueDelete { tracks: Vec<TrackId> },
    ListDuplicates,
    ListOps,
    Undo,
    Rescan,
}
