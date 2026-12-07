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
    pub kind: PlaylistKind,
    pub parent_id: Option<PlaylistId>,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PlaylistKind {
    #[default]
    Playlist,
    Folder,
    Smart,
    History,
}

impl PlaylistKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playlist => "playlist",
            Self::Folder => "folder",
            Self::Smart => "smart",
            Self::History => "history",
        }
    }
}

impl rusqlite::types::FromSql for PlaylistKind {
    fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
        match value.as_str()? {
            "playlist" => Ok(Self::Playlist),
            "folder" => Ok(Self::Folder),
            "smart" => Ok(Self::Smart),
            "history" => Ok(Self::History),
            other => Err(rusqlite::types::FromSqlError::Other(format!("unknown playlist kind {other}").into())),
        }
    }
}

impl rusqlite::types::ToSql for PlaylistKind {
    fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
        Ok(self.as_str().into())
    }
}
