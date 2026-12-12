use anyhow::Result;
use backend::{Backend, analysis::Loudness};
use serde::Serialize;

use crate::{BeatEngine, beats, decode, iron_grid::Spectrum, key, loudness};

#[derive(Clone, Serialize)]
pub struct AudioEvidence {
    pub start_ms: u64,
    pub sample_rate: u32,
    pub loudness: Loudness,
    pub beat_engine: Option<BeatEngine>,
    pub estimated_bpm: Option<f64>,
    pub beats_ms_in_bar: Vec<(u64, u8)>,
    pub estimated_keys_ms: Vec<(u64, String)>,
    pub columns: &'static str,
    pub timeline_100ms: Vec<[i32; 11]>,
    pub listening: Option<String>,
    pub listening_error: Option<String>,
}

pub fn excerpt(backend: &Backend, path: &std::path::Path, moment: u64, listen: bool) -> Result<AudioEvidence> {
    let start = moment.saturating_sub(8);
    backend::lessons::with_audio_excerpt(path, start, |wav| {
        let pcm = decode::decode(wav)?;
        anyhow::ensure!(
            pcm.mono.len() > (moment - start) as usize * pcm.rate as usize,
            "Choose a point inside the audio"
        );
        measure(backend, &pcm, wav, start, listen)
    })
}

pub(crate) fn measure(
    backend: &Backend,
    pcm: &decode::Pcm,
    path: &std::path::Path,
    start: u64,
    listen: bool,
) -> Result<AudioEvidence> {
    let rate = pcm.rate as usize;
    let duration = pcm.mono.len() as f64 / rate as f64;
    let mono = decode::resample(&pcm.mono, pcm.rate, 22_050);
    let mono44 = decode::resample(&pcm.mono, pcm.rate, 44_100);
    let (grid, tempo, engine) = beats::analyze(&mono, &mono44, &backend.models_dir(), duration);
    let start_ms = start * 1000;
    let estimated_keys_ms = mono
        .chunks(6 * 22_050)
        .enumerate()
        .filter(|(_, samples)| samples.len() >= 2 * 22_050)
        .filter_map(|(i, samples)| {
            let key = key::estimate(samples, samples.len() as f64 / 22_050.0)
                .into_iter()
                .next()?;
            Some((start_ms + i as u64 * 6000, key.key))
        })
        .collect();
    let mut fft = Spectrum::new(4096);
    let mut audio = vec![0.0; 4096];
    let db = |power: f32| (10.0 * power.max(1e-10).log10()).round() as i32;
    let mut last = 0.0;
    let mut timeline = Vec::new();
    for (index, frame) in pcm.stereo.chunks(2 * (rate / 10)).enumerate() {
        let mut peak = 0.0f32;
        let mut left = 0.0;
        let mut right = 0.0;
        let mut cross = 0.0;
        let mut attack = (-1.0, 0);
        for (i, slice) in frame.chunks(2 * (rate / 100)).enumerate() {
            let mut power = 0.0;
            for lr in slice.chunks_exact(2) {
                let (l, r) = (lr[0], lr[1]);
                peak = peak.max(l.abs()).max(r.abs());
                left += l * l;
                right += r * r;
                cross += l * r;
                power += l * l + r * r;
            }
            let rms = (power / slice.len() as f32).sqrt();
            if rms - last > attack.0 {
                attack = (rms - last, i as i32 * 10);
            }
            last = rms;
        }
        let mut bands = [0.0f32; 6];
        let samples = frame.len() / 2;
        for offset in [samples / 4, 3 * samples / 4] {
            let center = index * (rate / 10) + offset;
            let first = center.saturating_sub(2048);
            let end = (center + 2048).min(pcm.mono.len());
            let pad = 2048usize.saturating_sub(center);
            for ch in 0..2 {
                audio.fill(0.0);
                for (sample, lr) in audio[pad..]
                    .iter_mut()
                    .zip(pcm.stereo[first * 2..end * 2].chunks_exact(2))
                {
                    *sample = lr[ch];
                }
                for (k, bin) in fft.frame(&audio).iter().enumerate().skip(1) {
                    let hz = k * rate / 4096;
                    if !(20..=20000).contains(&hz) {
                        continue;
                    }
                    let band = [60, 180, 500, 2000, 6000].partition_point(|&edge| edge <= hz);
                    bands[band] += bin.norm_sqr();
                }
            }
        }
        let norm = 2.0 / (4096.0 * 4096.0 * 0.375 * 4.0);
        let [sub, bass, body, mid, presence, air] = bands.map(|v| db(v * norm));
        let correlation = cross / (left * right).sqrt().max(1e-12);
        timeline.push([
            db((left + right) / frame.len() as f32),
            db(peak * peak),
            sub,
            bass,
            body,
            mid,
            presence,
            air,
            (100.0 * correlation).round() as i32,
            attack.1,
            db(attack.0.max(0.0).powi(2)),
        ]);
    }
    let (listening, listening_error) = match listen.then(|| backend::lessons::listen(path, start)) {
        Some(Ok(notes)) => (Some(notes), None),
        Some(Err(e)) => (None, Some(e.to_string())),
        None => (None, None),
    };
    Ok(AudioEvidence {
        start_ms,
        sample_rate: pcm.rate,
        loudness: loudness::measure(&pcm.stereo, pcm.rate)?,
        beat_engine: (!grid.is_empty()).then_some(engine),
        estimated_bpm: tempo.map(|v| (v * 100.0).round() / 100.0),
        beats_ms_in_bar: grid
            .into_iter()
            .map(|b| (start_ms + (b.time * 1000.0).round() as u64, b.beat))
            .collect(),
        estimated_keys_ms,
        columns: "From start_ms, every 100 ms: RMS, sample peak, 20-60, 60-180, 180-500, 500-2000, 2000-6000, 6000-20000 Hz (dBFS, floor -100), L/R correlation percent, strongest RMS rise offset within row (ms, 10 ms resolution), rise dBFS",
        timeline_100ms: timeline,
        listening,
        listening_error,
    })
}
