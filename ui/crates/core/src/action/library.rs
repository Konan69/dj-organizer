use crate::model::{PlaylistId, TrackId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LibraryAction {
    /// List tracks, optionally filtered by a case-insensitive search over title, artist and path.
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
    /// Queue files for deletion. They go to the Recycle Bin on the next rekordbox Apply.
    QueueDelete { tracks: Vec<TrackId> },
    UnqueueDelete { tracks: Vec<TrackId> },
    ListDuplicates,
    ListOps,
    /// Reverse the newest op that is not undone.
    Undo,
    Rescan,
}
