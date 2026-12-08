use std::path::Path;

use anyhow::Result;
use backend::Backend;
use backend::Id as TrackId;
use backend::practice::TrackFingerprint;
use serde::{Deserialize, Serialize};

pub const FINGERPRINT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMatch {
    pub track_id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    pub score: f32,
    pub offset_sec: f64,
}

pub fn compute_fingerprint_pcm(
    track_id: TrackId,
    _mono: &[f32],
    _sample_rate: u32,
) -> Result<TrackFingerprint> {
    Ok(TrackFingerprint {
        track_id,
        version: FINGERPRINT_VERSION,
        hop_sec: 0.1,
        frame_count: 0,
        chroma: Vec::new(),
        flux: Vec::new(),
        updated_at: 0,
    })
}

pub fn compute_fingerprint(track_id: TrackId, _path: &Path) -> Result<TrackFingerprint> {
    compute_fingerprint_pcm(track_id, &[], 22_050)
}

pub fn index_library_fingerprints(_backend: &Backend) -> Result<usize> {
    Ok(0)
}

pub fn match_pcm_to_library(
    _backend: &Backend,
    _mono: &[f32],
    _sample_rate: u32,
    _limit: usize,
) -> Result<Vec<AudioMatch>> {
    Ok(Vec::new())
}

pub fn match_audio_to_library(
    _backend: &Backend,
    _path: &Path,
    _start_sec: Option<f64>,
    _duration_sec: Option<f64>,
    _limit: usize,
) -> Result<Vec<AudioMatch>> {
    Ok(Vec::new())
}
