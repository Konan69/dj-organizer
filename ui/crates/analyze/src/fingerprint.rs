use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use backend::Backend;
use backend::Id as TrackId;
use backend::practice::TrackFingerprint;
use serde::{Deserialize, Serialize};

use crate::{decode, iron_grid::Spectrum};

pub const FINGERPRINT_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioMatch {
    pub track_id: TrackId,
    pub title: String,
    pub artist: Option<String>,
    pub score: f32,
    pub offset_sec: f64,
}

const RATE: u32 = 22_050;
const FRAME: usize = 4096;
const HOP: usize = 2205;
const PITCH_CLASSES: usize = 12;

pub fn compute_fingerprint_pcm(
    track_id: TrackId,
    mono: &[f32],
    sample_rate: u32,
) -> Result<TrackFingerprint> {
    anyhow::ensure!(sample_rate > 0, "invalid sample rate");
    let mono = decode::resample(mono, sample_rate, RATE);
    let mut spectrum = Spectrum::new(FRAME);
    let pitches: Vec<_> = (0..=FRAME / 2)
        .filter_map(|bin| {
            let hz = bin as f32 * RATE as f32 / FRAME as f32;
            (65.0..=2500.0).contains(&hz).then(|| {
                let note = (69.0 + 12.0 * (hz / 440.0).log2()).round() as i32;
                (bin, note.rem_euclid(PITCH_CLASSES as i32) as usize)
            })
        })
        .collect();
    let mut previous = vec![0.0; FRAME / 2 + 1];
    let mut chroma = Vec::new();
    let mut flux = Vec::new();
    if !mono.is_empty() {
        for start in (0..=mono.len().saturating_sub(FRAME)).step_by(HOP) {
            let frame = spectrum.frame(&mono[start..(start + FRAME).min(mono.len())]);
            let mut bins = [0.0; PITCH_CLASSES];
            for &(bin, pitch) in &pitches {
                bins[pitch] += frame[bin].norm_sqr();
            }
            let norm = bins.iter().map(|value| value * value).sum::<f32>().sqrt();
            chroma.extend(bins.map(|value| quantize(value, norm)));

            let mut onset = 0.0;
            for (bin, last) in frame.iter().zip(&mut previous) {
                let magnitude = bin.norm();
                onset += (magnitude - *last).max(0.0);
                *last = magnitude;
            }
            flux.push(if start == 0 { 0.0 } else { onset });
        }
    }
    let peak = flux.iter().copied().fold(0.0, f32::max);
    Ok(TrackFingerprint {
        track_id,
        version: FINGERPRINT_VERSION,
        hop_sec: HOP as f64 / f64::from(RATE),
        frame_count: flux.len(),
        chroma,
        flux: flux
            .into_iter()
            .map(|value| quantize(value, peak))
            .collect(),
        updated_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64,
    })
}

fn quantize(value: f32, scale: f32) -> u8 {
    if scale > 0.0 {
        (255.0 * value / scale).round() as u8
    } else {
        0
    }
}

pub fn compute_fingerprint(track_id: TrackId, path: &Path) -> Result<TrackFingerprint> {
    let pcm = decode::decode(path)?;
    compute_fingerprint_pcm(track_id, &pcm.mono, pcm.rate)
}

pub fn index_library_fingerprints(backend: &Backend) -> Result<usize> {
    let indexed: HashSet<_> = backend
        .list_track_fingerprints()?
        .into_iter()
        .map(|fp| fp.track_id)
        .collect();
    let mut count = 0;
    for track in backend.state()?.tracks {
        if !indexed.contains(&track.id)
            && let Some(path) = backend.audio_path(track.id)
        {
            let fingerprint = match compute_fingerprint(track.id, &path) {
                Ok(fingerprint) => fingerprint,
                Err(_) if !path.is_file() => continue,
                Err(error) => return Err(error),
            };
            backend.upsert_track_fingerprint(&fingerprint)?;
            count += 1;
        }
    }
    Ok(count)
}

pub fn match_pcm_to_library(
    backend: &Backend,
    mono: &[f32],
    sample_rate: u32,
    limit: usize,
) -> Result<Vec<AudioMatch>> {
    if limit == 0 || mono.is_empty() {
        return Ok(Vec::new());
    }
    let query = compute_fingerprint_pcm(0, mono, sample_rate)?;
    let mut tracks: HashMap<_, _> = backend
        .state()?
        .tracks
        .into_iter()
        .map(|track| (track.id, track))
        .collect();
    let mut matches = Vec::new();
    for candidate in backend.list_track_fingerprints()? {
        if candidate.version != query.version
            || candidate.hop_sec != query.hop_sec
            || candidate.frame_count == 0
            || candidate.frame_count != candidate.flux.len()
            || candidate.frame_count.saturating_mul(PITCH_CLASSES) != candidate.chroma.len()
        {
            continue;
        }
        let Some(track) = tracks.remove(&candidate.track_id) else {
            continue;
        };
        let (lag, score) = align(&query, &candidate);
        if score > 0.0 {
            matches.push(AudioMatch {
                track_id: track.id,
                title: track.name().to_owned(),
                artist: track.artist,
                score,
                offset_sec: lag as f64 * query.hop_sec,
            });
        }
    }
    matches.sort_by(|left, right| right.score.total_cmp(&left.score));
    matches.truncate(limit);
    Ok(matches)
}

fn align(query: &TrackFingerprint, candidate: &TrackFingerprint) -> (isize, f32) {
    let count = query.frame_count.min(candidate.frame_count);
    let mut best = (0, 0.0);
    for shift in 0..=query.frame_count.abs_diff(candidate.frame_count) {
        let (q, c) = if query.frame_count <= candidate.frame_count {
            (0, shift)
        } else {
            (shift, 0)
        };
        let score = similarity(query, q, candidate, c, count);
        if score > best.1 {
            best = (c as isize - q as isize, score);
        }
    }
    best
}

fn similarity(
    query: &TrackFingerprint,
    q: usize,
    candidate: &TrackFingerprint,
    c: usize,
    count: usize,
) -> f32 {
    let chroma = cosine(
        &query.chroma[q * PITCH_CLASSES..(q + count) * PITCH_CLASSES],
        &candidate.chroma[c * PITCH_CLASSES..(c + count) * PITCH_CLASSES],
    );
    let flux = cosine(&query.flux[q..q + count], &candidate.flux[c..c + count]);
    0.85 * chroma + 0.15 * flux
}

pub(crate) type WindowHit = (TrackId, f32, f64);

// Look up four-second mix windows by dominant pitches, then verify the full
// chroma and onset patterns. Each second keeps its strongest covering window.
pub(crate) fn scan_mix(backend: &Backend, pcm: &decode::Pcm) -> Result<Vec<Option<WindowHit>>> {
    let mix = compute_fingerprint_pcm(0, &pcm.mono, pcm.rate)?;
    let library = backend.list_track_fingerprints()?;
    anyhow::ensure!(
        !library.is_empty(),
        "Index library fingerprints before matching a mix"
    );
    const SECOND: usize = RATE as usize / HOP;
    const WINDOW: usize = 4 * SECOND - 1;
    let pitches = |fp: &TrackFingerprint| {
        fp.chroma
            .chunks_exact(PITCH_CLASSES)
            .map(|frame| {
                frame
                    .iter()
                    .enumerate()
                    .max_by_key(|(_, power)| **power)
                    .unwrap()
                    .0 as u8
            })
            .collect::<Vec<_>>()
    };
    let signature = |notes: &[u8], i: usize| [0, 1, 2, 3].map(|n| notes[i + n * SECOND]);
    let notes = pitches(&mix);
    let mut windows = HashMap::new();
    for q in (0..mix.frame_count)
        .step_by(SECOND)
        .take_while(|q| q + WINDOW <= mix.frame_count)
    {
        for phase in [2, 7] {
            windows
                .entry(signature(&notes, q + phase))
                .or_insert_with(Vec::new)
                .push(q + phase);
        }
    }
    let mut hits = vec![None; pcm.mono.len().div_ceil(pcm.rate as usize)];
    for candidate in library {
        if candidate.version != mix.version
            || candidate.hop_sec != mix.hop_sec
            || candidate.frame_count != candidate.flux.len()
            || candidate.frame_count.saturating_mul(PITCH_CLASSES) != candidate.chroma.len()
        {
            continue;
        }
        let notes = pitches(&candidate);
        for anchor in 0..notes.len().saturating_sub(3 * SECOND) {
            let Some(starts) = windows.get(&signature(&notes, anchor)) else {
                continue;
            };
            for &start in starts {
                let q = start / SECOND * SECOND;
                let Some(c) = anchor.checked_sub(start - q) else {
                    continue;
                };
                if c + WINDOW > candidate.frame_count {
                    continue;
                }
                let score = similarity(&mix, q, &candidate, c, WINDOW);
                if score < 0.92 {
                    continue;
                }
                for (i, hit) in hits[q / SECOND..q / SECOND + 4].iter_mut().enumerate() {
                    if hit.is_none_or(|(_, best, _)| score > best) {
                        *hit = Some((
                            candidate.track_id,
                            score,
                            (c + i * SECOND) as f64 * mix.hop_sec,
                        ));
                    }
                }
            }
        }
    }
    Ok(hits)
}

fn cosine(left: &[u8], right: &[u8]) -> f32 {
    let (mut dot, mut left_norm, mut right_norm) = (0.0, 0.0, 0.0);
    for (&left, &right) in left.iter().zip(right) {
        let (left, right) = (f64::from(left), f64::from(right));
        dot += left * right;
        left_norm += left * left;
        right_norm += right * right;
    }
    if left_norm > 0.0 && right_norm > 0.0 {
        (dot / (left_norm * right_norm).sqrt()).min(1.0) as f32
    } else {
        0.0
    }
}

pub fn match_audio_to_library(
    backend: &Backend,
    path: &Path,
    start_sec: Option<f64>,
    duration_sec: Option<f64>,
    limit: usize,
) -> Result<Vec<AudioMatch>> {
    let pcm = decode::decode(path)?;
    let samples = |seconds: f64| (seconds * f64::from(pcm.rate)).round() as usize;
    let start = samples(start_sec.unwrap_or(0.0)).min(pcm.mono.len());
    let end = duration_sec.map_or(pcm.mono.len(), |duration| {
        start.saturating_add(samples(duration)).min(pcm.mono.len())
    });
    match_pcm_to_library(backend, &pcm.mono[start..end], pcm.rate, limit)
}
