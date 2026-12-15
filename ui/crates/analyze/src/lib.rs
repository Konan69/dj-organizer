use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use backend::Backend;
use backend::Id as TrackId;
use backend::analysis::Source;
use backend::analysis_write::{AnalysisPayload, RekordboxLayers};
use serde::Serialize;

mod audio_evidence;
pub use audio_evidence::{AudioEvidence, excerpt as inspect_audio};
mod beats;
mod decode;
mod iron_grid;
mod key;
mod loudness;
mod nano_spec;
mod ort_env;
mod phrases;
mod waveform;

pub mod decompose;
pub mod diagnostics;
pub mod fingerprint;
pub mod lesson;
pub mod pair;
pub mod queue;
pub mod stems;
pub mod trackbrain_nano;
pub mod visual;

pub use decompose::{DecomposeOptions, decompose_mix};
pub use diagnostics::analyze_attempt_events;
pub use fingerprint::{
    AudioMatch, FINGERPRINT_VERSION, compute_fingerprint, compute_fingerprint_pcm,
    index_library_fingerprints, match_audio_to_library, match_pcm_to_library,
};
pub use queue::{AnalysisQueue, JobKind, Priority, QueueEvent, QueueStatus};

pub const MODEL_VERSION: &str = "3";

pub fn source() -> Source {
    Source::Model(MODEL_VERSION.into())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum BeatEngine {
    TrackBrainNano,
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

pub fn analyze_file(path: &Path, models_dir: &Path) -> Result<Analyzed> {
    let pcm = decode::decode(path).with_context(|| format!("decode {}", path.display()))?;
    let duration = pcm.mono.len() as f64 / f64::from(pcm.rate);
    let loudness = loudness::measure(&pcm.stereo, pcm.rate)?;
    drop(pcm.stereo);
    let mono_44k = decode::resample(&pcm.mono, pcm.rate, 44_100);
    let curves = waveform::curves(&mono_44k, 44_100);
    let mono_22k = decode::resample(&pcm.mono, pcm.rate, 22_050);

    // TrackBrain-Nano v3 unified ONNX forward pass (~19 MB FP16, ~25 ms GPU / ~200 ms CPU!)
    let mono_24k = decode::resample(&pcm.mono, pcm.rate, 24_000);
    if let Ok(Some(nano)) = trackbrain_nano::analyze_nano(
        &mono_24k,
        &mono_22k,
        &mono_44k,
        Some(loudness),
        models_dir,
        duration,
    ) {
        return Ok(Analyzed {
            payload: AnalysisPayload {
                duration: Some(duration),
                bpm: nano.bpm,
                key: Some(nano.meta.primary_camelot.clone()),
                beats: nano.beats,
                phrases: nano.phrases,
                keys: nano.keys,
                loudness: Some(loudness),
                curves,
                track_brain: Some(nano.meta),
            },
            engine: BeatEngine::TrackBrainNano,
        });
    }

    let (beats, bpm, engine) = beats::analyze(&mono_22k, &mono_44k, models_dir, duration);
    let phrases = phrases::segment(&beats, &curves, duration);
    let keys = key::estimate(&mono_22k, duration);
    Ok(Analyzed {
        payload: AnalysisPayload {
            duration: Some(duration),
            bpm,
            key: keys.first().map(|segment| segment.key.clone()),
            beats,
            phrases,
            keys,
            loudness: Some(loudness),
            curves,
            track_brain: None,
        },
        engine,
    })
}

pub fn measure_loudness_file(path: &Path) -> Result<AnalysisPayload> {
    let pcm = decode::decode(path).with_context(|| format!("decode {}", path.display()))?;
    let duration = pcm.mono.len() as f64 / f64::from(pcm.rate);
    let loudness = loudness::measure(&pcm.stereo, pcm.rate)?;
    Ok(AnalysisPayload {
        duration: Some(duration),
        loudness: Some(loudness),
        ..Default::default()
    })
}

pub fn measure_loudness_track(backend: &Backend, track: TrackId) -> Result<TrackReport> {
    measure_loudness_track_with(backend, track, |payload| {
        backend.write_analysis(track, &source(), payload)?;
        Ok(true)
    })?
    .context("analysis cancelled")
}

fn measure_loudness_track_with(
    backend: &Backend,
    track: TrackId,
    commit: impl FnOnce(&AnalysisPayload) -> Result<bool>,
) -> Result<Option<TrackReport>> {
    let path = backend
        .audio_path(track)
        .with_context(|| format!("audio file unavailable for track {track}"))?;
    let payload = measure_loudness_file(&path)?;
    if !commit(&payload)? {
        return Ok(None);
    }
    let loudness = payload.loudness;
    Ok(Some(TrackReport {
        track_id: track,
        path,
        source: source().as_str().into_owned(),
        engine: None,
        duration: payload.duration,
        bpm: None,
        key: None,
        beats: 0,
        downbeats: 0,
        phrases: Vec::new(),
        integrated_lufs: loudness.and_then(|level| level.integrated_lufs),
        peak_db: loudness.and_then(|level| level.peak_db),
        curves: Vec::new(),
        error: None,
    }))
}

fn preserve_rekordbox_layers(
    payload: &mut AnalysisPayload,
    engine: BeatEngine,
    existing: RekordboxLayers,
) {
    if existing.beats && !matches!(engine, BeatEngine::BeatThis | BeatEngine::TrackBrainNano) {
        payload.beats.clear();
        payload.bpm = None;
    }
    if existing.phrases && engine != BeatEngine::TrackBrainNano {
        payload.phrases.clear();
    }
    if existing.key && engine != BeatEngine::TrackBrainNano {
        payload.keys.clear();
        payload.key = None;
    }
    if existing.curves {
        payload.curves.retain(|curve| curve.kind == "energy");
    }
}

pub fn analyze_track(backend: &Backend, track: TrackId) -> Result<TrackReport> {
    analyze_track_with(backend, track, |payload| {
        backend.write_analysis(track, &source(), payload)?;
        Ok(true)
    })?
    .context("analysis cancelled")
}

fn analyze_track_with(
    backend: &Backend,
    track: TrackId,
    commit: impl FnOnce(&AnalysisPayload) -> Result<bool>,
) -> Result<Option<TrackReport>> {
    let path = backend
        .audio_path(track)
        .with_context(|| format!("audio file unavailable for track {track}"))?;
    let Analyzed {
        mut payload,
        engine,
    } = analyze_file(&path, &backend.models_dir())?;
    preserve_rekordbox_layers(&mut payload, engine, backend.rekordbox_layers(track)?);
    if !commit(&payload)? {
        return Ok(None);
    }
    let loudness = payload.loudness;
    Ok(Some(TrackReport {
        track_id: track,
        path,
        source: source().as_str().into_owned(),
        engine: Some(engine),
        duration: payload.duration,
        bpm: payload.bpm,
        key: payload.key,
        beats: payload.beats.len(),
        downbeats: payload.beats.iter().filter(|beat| beat.beat == 1).count(),
        phrases: payload
            .phrases
            .into_iter()
            .map(|phrase| phrase.label)
            .collect(),
        integrated_lufs: loudness.and_then(|level| level.integrated_lufs),
        peak_db: loudness.and_then(|level| level.peak_db),
        curves: payload
            .curves
            .into_iter()
            .map(|curve| curve.kind.to_owned())
            .collect(),
        error: None,
    }))
}

pub fn analyze_file_into(backend: &Backend, path: &Path) -> Result<TrackReport> {
    analyze_track(backend, backend.register_audio_file(path)?)
}

pub fn analyze_missing(backend: &Backend) -> Result<Vec<TrackReport>> {
    Ok(backend
        .tracks_missing_analysis()?
        .into_iter()
        .map(|track| {
            analyze_track(backend, track).unwrap_or_else(|error| TrackReport {
                track_id: track,
                path: backend.audio_path(track).unwrap_or_default(),
                source: source().as_str().into_owned(),
                engine: None,
                duration: None,
                bpm: None,
                key: None,
                beats: 0,
                downbeats: 0,
                phrases: Vec::new(),
                integrated_lufs: None,
                peak_db: None,
                curves: Vec::new(),
                error: Some(format!("{error:#}")),
            })
        })
        .collect())
}

#[cfg(test)]
mod tests;
