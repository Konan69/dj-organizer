use serde::{Deserialize, Serialize};

pub type TrackId = i64;
pub type PlaylistId = i64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub id: TrackId,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    pub sort: i64,
    pub is_manual: bool,
    pub track_ids: Vec<TrackId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedTrack {
    pub video_id: String,
    pub ytm_id: Option<String>,
    pub local_playlist: Option<String>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub status: String,
    pub flags: Option<String>,
    pub staged_at: Option<i64>,
}
