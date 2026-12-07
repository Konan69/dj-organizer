use std::borrow::Cow;

use anyhow::Result;
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::model::TrackId;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    UserEdit,
    Model(String),
    Rekordbox,
}

impl Source {
    const USER_EDIT: &str = "user-edit";
    const MODEL_PREFIX: &str = "headroom-model-";
    const REKORDBOX: &str = "rekordbox";

    pub fn as_str(&self) -> Cow<'static, str> {
        match self {
            Self::UserEdit => Cow::Borrowed(Self::USER_EDIT),
            Self::Model(version) => Cow::Owned(format!("{}{version}", Self::MODEL_PREFIX)),
            Self::Rekordbox => Cow::Borrowed(Self::REKORDBOX),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            Self::USER_EDIT => Some(Self::UserEdit),
            Self::REKORDBOX => Some(Self::Rekordbox),
            _ => text
                .strip_prefix(Self::MODEL_PREFIX)
                .map(|version| Self::Model(version.to_owned())),
        }
    }
}

pub(crate) const SOURCE_RANK: &str = "CASE WHEN source='user-edit' THEN 0 WHEN source LIKE 'headroom-model-%' THEN 1 ELSE 2 END";

impl ToSql for Source {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str().into_owned()))
    }
}

impl FromSql for Source {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        Self::parse(text).ok_or_else(|| FromSqlError::Other(format!("unknown source {text}").into()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CueKind {
    Hot,
    Memory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub id: String,
    pub time: f64,
    pub end_time: Option<f64>,
    pub kind: CueKind,
    pub index: Option<u8>,
    pub label: String,
    pub comment: Option<String>,
    pub color: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisStatus {
    Ready,
    Partial,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBeat {
    pub time: f64,
    pub beat: u8,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisPhrase {
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub kind: u16,
    pub mood: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeySegment {
    pub start: f64,
    pub end: Option<f64>,
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated_lufs: Option<f64>,
    pub peak_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waveform {
    pub samples: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBands {
    pub rate: f64,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub rate: Option<f64>,
    pub values: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub status: AnalysisStatus,
    pub duration: f64,
    pub beats: Vec<AnalysisBeat>,
    pub phrases: Vec<AnalysisPhrase>,
    pub cues: Vec<Cue>,
    pub keys: Vec<KeySegment>,
    pub loudness: Option<Loudness>,
    pub energy: Option<Curve>,
    pub waveform: Option<Waveform>,
    pub bands: Option<AnalysisBands>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub source_id: Option<String>,
    pub rating: Option<u8>,
    pub color: Option<String>,
    pub genre: Option<String>,
    pub album: Option<String>,
    pub label: Option<String>,
    pub remixer: Option<String>,
    pub year: Option<i64>,
    pub comment: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub added_at: Option<i64>,
    pub play_count: Option<i64>,
    pub tags: Vec<String>,
}

impl Backend {
    pub fn analysis(&self, track: TrackId) -> Result<Analysis> {
        todo!("Unit B: read every layer from the store, user-edit over headroom-model over rekordbox, track {track}")
    }

    pub fn edit_sections(&self, track: TrackId, sections: Vec<AnalysisPhrase>) -> Result<()> {
        todo!("Unit B: replace the user-edit sections layer of track {track} with {} sections", sections.len())
    }

    pub fn track_info(&self, track: TrackId) -> Result<TrackInfo> {
        todo!("Unit B: merge track_info rows of track {track} by source rank, plus tag names")
    }
}
