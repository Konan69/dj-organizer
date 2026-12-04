use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub type TrackId = i64;
pub type PlaylistId = i64;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Track {
    pub id: TrackId,
    /// Native Windows path (`C:\Users\...`). The importer converts the old WSL paths.
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub duration: Option<f64>,
    pub bitrate: Option<i64>,
    pub size: Option<i64>,
    pub video_id: Option<String>,
    pub added_at: Option<i64>,
    pub missing: bool,
    pub favorite: bool,
    pub content_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    pub sort: i64,
    pub is_manual: bool,
    /// Member track IDs in playlist order.
    pub track_ids: Vec<TrackId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Op {
    pub id: i64,
    pub at: i64,
    pub kind: String,
    pub playlist: Option<String>,
    pub to_playlist: Option<String>,
    pub track_label: Option<String>,
    pub undone: bool,
    pub applied_rekordbox: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StagedTrack {
    pub video_id: String,
    pub ytm_id: Option<String>,
    pub local_playlist: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    /// `pending`, `approved`, `downloaded` or `rejected`.
    pub status: String,
    pub flags: Option<String>,
    pub staged_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LearnVideo {
    pub video_id: String,
    pub title: String,
    pub channel: Option<String>,
    pub duration: Option<i64>,
    /// `tutorial` or `set`.
    pub kind: String,
    pub topic: Option<String>,
    /// `queued`, `watching`, `done` or `skipped`.
    pub status: String,
    pub notes: String,
    pub position: i64,
}

/// Rekordbox analysis for one track, read from its ANLZ files.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Analysis {
    pub bpm: Option<f64>,
    pub key: Option<String>,
    /// Beat times in seconds.
    pub beats: Vec<f64>,
    /// Downbeat flags, one per entry in `beats`.
    pub downbeats: Vec<bool>,
    pub cues: Vec<Cue>,
    /// Peak amplitude per column, 0..=1, evenly spaced over the track.
    pub waveform: Vec<f32>,
    pub phrases: Vec<Phrase>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Cue {
    pub seconds: f64,
    pub label: Option<String>,
    pub hot_cue: Option<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Phrase {
    pub start: f64,
    pub kind: String,
}

/// One rekordbox track from master.db, for bulk joins (suggestions, gaps, status).
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RbTrack {
    pub content_id: String,
    /// Native Windows path as rekordbox stores it.
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub rating: Option<i64>,
    pub color: Option<String>,
    pub comment: Option<String>,
    pub cue_count: i64,
    pub hot_cue_count: i64,
    pub analysed: bool,
    pub playlists: Vec<String>,
}
