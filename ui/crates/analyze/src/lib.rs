use std::path::{Path, PathBuf};

use anyhow::Result;
use dj_backend::Backend;
use dj_backend::Id as TrackId;
use dj_backend::analysis::Source;
use dj_backend::analysis_write::AnalysisPayload;
use serde::Serialize;

pub mod queue;

pub use queue::{AnalysisQueue, Priority, QueueEvent};

pub const MODEL_VERSION: &str = "1";

pub fn source() -> Source {
    Source::Model(MODEL_VERSION.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BeatEngine {
    BeatThis,
    Dsp,
}

pub struct Analyzed {
    pub payload: AnalysisPayload,
    pub engine: BeatEngine,
}

#[derive(Debug, Clone, Serialize)]
pub struct TrackReport {
    pub track_id: TrackId,
    pub path: PathBuf,
    pub source: String,
    pub engine: Option<BeatEngine>,
    pub duration: Option<f64>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub beats: usize,
    pub downbeats: usize,
    pub phrases: Vec<String>,
    pub integrated_lufs: Option<f64>,
    pub peak_db: Option<f64>,
    pub curves: Vec<String>,
    pub error: Option<String>,
}

pub fn analyze_file(_path: &Path, _models_dir: &Path) -> Result<Analyzed> {
    todo!()
}

pub fn analyze_track(_backend: &Backend, _track: TrackId) -> Result<TrackReport> {
    todo!()
}

pub fn analyze_missing(_backend: &Backend) -> Result<Vec<TrackReport>> {
    todo!()
}
