use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::library::{LearnChapter, LearnKind, LearnVideo};
use crate::model::TrackId;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptMode {
    #[default]
    Drill,
    RunThrough,
    Free,
}

impl AttemptMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Drill => "drill",
            Self::RunThrough => "run_through",
            Self::Free => "free",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "drill" => Some(Self::Drill),
            "run_through" | "run-through" | "runthrough" => Some(Self::RunThrough),
            "free" => Some(Self::Free),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttemptRating {
    Landed,
    NeedsWork,
    Clash,
    #[default]
    Unrated,
}

impl AttemptRating {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Landed => "landed",
            Self::NeedsWork => "needs_work",
            Self::Clash => "clash",
            Self::Unrated => "unrated",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "landed" | "works" => Some(Self::Landed),
            "needs_work" | "needs-work" => Some(Self::NeedsWork),
            "clash" => Some(Self::Clash),
            "unrated" => Some(Self::Unrated),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attempt {
    pub id: i64,
    pub set_id: Option<String>,
    pub from_track_id: Option<TrackId>,
    pub to_track_id: Option<TrackId>,
    pub mode: AttemptMode,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub wav_path: Option<String>,
    pub rating: AttemptRating,
    pub summary: String,
    pub low_clash_bars: f64,
    pub beat_phase_error_ms: Option<f64>,
    pub entry_bar_offset: Option<f64>,
    pub gain_delta_db: Option<f64>,
    pub notes: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct NewAttempt {
    pub set_id: Option<String>,
    pub from_track_id: Option<TrackId>,
    pub to_track_id: Option<TrackId>,
    pub mode: AttemptMode,
    pub notes: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AttemptDiagnostics {
    pub rating: AttemptRating,
    pub summary: String,
    pub low_clash_bars: f64,
    pub beat_phase_error_ms: Option<f64>,
    pub entry_bar_offset: Option<f64>,
    pub gain_delta_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AttemptEvent {
    pub id: i64,
    pub attempt_id: i64,
    pub time_sec: f64,
    pub bar: Option<f64>,
    pub deck: u8,
    pub kind: String,
    pub value: f64,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewAttemptEvent {
    pub time_sec: f64,
    pub bar: Option<f64>,
    pub deck: u8,
    pub kind: String,
    pub value: f64,
    pub extra: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackFingerprint {
    pub track_id: TrackId,
    pub version: u32,
    pub hop_sec: f64,
    pub frame_count: usize,
    pub chroma: Vec<u8>,
    pub flux: Vec<u8>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixSegment {
    pub idx: usize,
    pub start_sec: f64,
    pub end_sec: Option<f64>,
    pub title: String,
    pub artist: String,
    pub transition_kind: String,
    pub transition_bars: Option<u8>,
    pub coaching_note: String,
    pub matched_track_id: Option<TrackId>,
    pub match_score: Option<f32>,
    pub match_offset_sec: Option<f64>,
    pub bpm: Option<f64>,
    pub key_label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MixDecomposition {
    pub video_id: String,
    pub title: String,
    pub channel: Option<String>,
    pub duration: Option<u64>,
    pub segments: Vec<MixSegment>,
}

impl Backend {
    pub fn create_attempt(&self, _input: &NewAttempt) -> Result<Attempt> {
        anyhow::bail!("practice store not implemented")
    }

    pub fn finish_attempt(
        &self,
        _attempt_id: i64,
        _wav_path: Option<&str>,
        _diagnostics: &AttemptDiagnostics,
    ) -> Result<Attempt> {
        anyhow::bail!("practice store not implemented")
    }

    pub fn record_attempt_events(
        &self,
        _attempt_id: i64,
        _events: &[NewAttemptEvent],
    ) -> Result<usize> {
        anyhow::bail!("practice store not implemented")
    }

    pub fn list_attempts(&self, _limit: usize) -> Result<Vec<Attempt>> {
        Ok(Vec::new())
    }

    pub fn get_attempt(&self, _attempt_id: i64) -> Result<Option<(Attempt, Vec<AttemptEvent>)>> {
        Ok(None)
    }

    pub fn update_attempt_notes(
        &self,
        _attempt_id: i64,
        _rating: Option<AttemptRating>,
        _notes: Option<&str>,
    ) -> Result<Attempt> {
        anyhow::bail!("practice store not implemented")
    }

    pub fn upsert_track_fingerprint(&self, _fp: &TrackFingerprint) -> Result<()> {
        anyhow::bail!("fingerprint store not implemented")
    }

    pub fn get_track_fingerprint(&self, _track_id: TrackId) -> Result<Option<TrackFingerprint>> {
        Ok(None)
    }

    pub fn list_track_fingerprints(&self) -> Result<Vec<TrackFingerprint>> {
        Ok(Vec::new())
    }

    pub fn replace_mix_decomposition(
        &self,
        _video_id: &str,
        _segments: &[MixSegment],
    ) -> Result<Vec<MixSegment>> {
        anyhow::bail!("mix decomposition store not implemented")
    }

    pub fn get_mix_decomposition(&self, _video_id: &str) -> Result<Vec<MixSegment>> {
        Ok(Vec::new())
    }

    pub fn list_mix_decompositions(&self) -> Result<Vec<MixDecomposition>> {
        Ok(Vec::new())
    }

    pub fn learn_add_manual(
        &self,
        _video_id: &str,
        _title: &str,
        _channel: Option<&str>,
        _duration: Option<u64>,
        _kind: LearnKind,
        _notes: &str,
        _chapters: &[LearnChapter],
    ) -> Result<LearnVideo> {
        anyhow::bail!("learn_add_manual not implemented")
    }
}
