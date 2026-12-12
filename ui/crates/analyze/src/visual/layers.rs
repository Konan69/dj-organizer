use std::{collections::HashMap, fs, io::Read, path::Path};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Frame, HZ, Motif};

#[derive(Deserialize)]
struct Stem {
    rms: Vec<f32>,
}

#[derive(Deserialize)]
struct Stems {
    rms_frame_rate: f64,
    per_stem: HashMap<String, Stem>,
}

#[derive(Deserialize)]
struct Sections {
    frame_rate: f64,
    labels: Vec<String>,
    label_probs: Vec<Vec<f32>>,
}

#[derive(Deserialize)]
struct Genome {
    version: u32,
    track_sha256: String,
    duration: f64,
    stems: Stems,
    sections: Sections,
}

fn genome(path: &Path, models: &Path, duration: f64) -> Option<Genome> {
    let directory = models.parent()?.join("genomes");
    if !directory.is_dir() {
        return None;
    }
    let mut hash = Sha256::new();
    let mut file = fs::File::open(path).ok()?;
    let mut buffer = [0u8; 32768];
    loop {
        let size = file.read(&mut buffer).ok()?;
        if size == 0 {
            break;
        }
        hash.update(&buffer[..size]);
    }
    let key: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let g: Genome =
        serde_json::from_slice(&fs::read(directory.join(format!("{key}.genome.json"))).ok()?)
            .ok()?;
    if g.version != 3
        || g.track_sha256 != key
        || (duration - g.duration).abs() > 0.25
        || g.stems.rms_frame_rate <= 0.
        || g.sections.frame_rate <= 0.
    {
        return None;
    }
    for name in ["bass", "vocals", "other", "drums", "guitar", "piano"] {
        let stem = &g.stems.per_stem.get(name)?.rms;
        if stem.is_empty() || stem.len() as f64 / g.stems.rms_frame_rate < duration - 0.5 {
            return None;
        }
    }
    Some(g)
}

// A horizontal ridge in the spectrogram tends to sustain. A vertical one tends
// to be a hit. Compare the two medians before combining bins into envelopes.
pub(super) const BINS: usize = 48;
pub(super) type Spectrum = [f32; BINS];

fn split(spectra: &[Spectrum], i: usize) -> [f32; 7] {
    let mut lanes = [0.; 7];
    for k in 0..BINS {
        let energy = spectra[i][k];
        if energy < 1e-6 {
            continue;
        }
        let mut time: [f32; 11] = std::array::from_fn(|j| {
            spectra[(i + 2 * j).saturating_sub(10).min(spectra.len() - 1)][k]
        });
        let mut frequency: [f32; 7] =
            std::array::from_fn(|j| spectra[i][(k + j).saturating_sub(3).min(BINS - 1)]);
        let h = *time.select_nth_unstable_by(5, f32::total_cmp).1;
        let p = *frequency.select_nth_unstable_by(3, f32::total_cmp).1;
        let harmonic = h * h / (h * h + p * p + 1e-10);
        let attack = (energy - spectra[i.saturating_sub(3)][k]).max(0.);
        let hit = (1. - harmonic) * (energy * 0.23 + 0.77 * attack);
        let sustained = energy * harmonic;
        lanes[match k {
            0..=8 => 0,
            9..=34 => 1,
            _ => 2,
        }] += hit;
        lanes[match k {
            0..=9 => 3,
            10..=25 => 4,
            26..=36 => 5,
            _ => 6,
        }] += sustained;
    }
    lanes
}

pub(super) fn perform(
    frames: &mut [Frame],
    spectra: &[Spectrum],
    path: &Path,
    models: &Path,
    duration: f64,
    motifs: &mut [Motif],
) -> bool {
    let g = genome(path, models, duration);
    let mut parts: Vec<_> = (0..frames.len()).map(|i| split(spectra, i)).collect();
    let mut scratch = vec![0.; frames.len()];
    for channel in 0..7 {
        for (value, signal) in scratch.iter_mut().zip(&parts) {
            *value = signal[channel];
        }
        let peak = (*scratch
            .select_nth_unstable_by(frames.len() * 97 / 100, f32::total_cmp)
            .1)
            .max(0.04);
        for sample in &mut parts {
            sample[channel] = (sample[channel] / peak).clamp(0., 1.).sqrt();
        }
    }
    if let Some(data) = &g {
        let stems = ["drums", "bass", "vocals", "other", "guitar", "piano"]
            .map(|key| &data.stems.per_stem[key].rms);
        let scales = stems.map(|rms| {
            let mut values = rms.clone();
            (*values
                .select_nth_unstable_by(rms.len() * 97 / 100, f32::total_cmp)
                .1)
                .max(0.08)
        });
        for (i, sample) in parts.iter_mut().enumerate() {
            let index = (i as f64 / HZ * data.stems.rms_frame_rate).round() as usize;
            let [kit, bass, voice, backing, guitar, piano] = std::array::from_fn(|k| {
                let rms = stems[k];
                (rms[index.min(rms.len() - 1)] / scales[k]).clamp(0., 1.)
            });
            for v in &mut sample[..3] {
                *v *= kit.sqrt();
            }
            sample[3] = bass;
            sample[4] = voice;
            sample[5] = backing;
            sample[6] = guitar.max(piano);
        }
    }
    let mut tail = [0f32; 7];
    for (f, sample) in frames.iter_mut().zip(parts) {
        for j in 0..7 {
            let release = [0.78, 0.84, 0.63, 0.84, 0.91, 0.93, 0.82][j];
            tail[j] = sample[j].max(tail[j] * release);
        }
        f.drums = [tail[0], tail[1], tail[2], f.impact];
        f.voices = [tail[3], tail[4], tail[5], tail[6]];
    }
    arrange(frames, motifs, g.as_ref().map(|g| &g.sections));
    compose(frames, motifs);
    g.is_some()
}

// Compare the body of each phrase with its neighbours. Start accumulating
// tension on the approach, hold the release at the actual boundary.
fn arrange(frames: &mut [Frame], motifs: &[Motif], sections: Option<&Sections>) {
    let index = |t: f64| (t * HZ).round() as usize;
    let power: Vec<_> = motifs
        .iter()
        .map(|m| {
            let start = index(m.time).min(frames.len() - 1);
            let stop = index(m.end).clamp(start + 1, frames.len());
            let mut sum = 0.;
            for f in &frames[start..stop] {
                sum +=
                    f.voices[0] * 0.42 + f.drums[0] * 0.28 + f.drums[1] * 0.18 + f.drums[2] * 0.12;
            }
            sum / (stop - start) as f32
        })
        .collect();
    let (min, max) = power
        .iter()
        .fold((1f32, 0f32), |(a, b), &e| (a.min(e), b.max(e)));
    let force =
        |k: usize| ((power[k.min(power.len() - 1)] - min) / (max - min).max(0.16)).clamp(0., 1.);
    let col = |name: &str| sections.and_then(|s| s.labels.iter().position(|l| l == name));
    let (build, drop) = (col("buildup"), col("drop"));
    let mut playing = [0.; 2];
    let mut k = 0;
    for (i, f) in frames.iter_mut().enumerate() {
        let time = i as f64 / HZ;
        if k + 1 < motifs.len() && time >= motifs[k + 1].time {
            k += 1;
        }
        let m = &motifs[k];
        let p = ((time - m.time) / (m.end - m.time)) as f32;
        let now = force(k);
        let before = force(k.saturating_sub(1));
        let after = force(k + 1);
        let ascent = (after - now).max(0.) * p * p;
        let hit = (now - before).max(0.) * (-7. * p).exp();
        let row = sections.and_then(|s| s.label_probs.get((time * s.frame_rate) as usize));
        let probability = |label: Option<usize>| {
            label
                .and_then(|col| row?.get(col))
                .copied()
                .unwrap_or(0.)
                .clamp(0., 1.)
        };
        let ramp = probability(build);
        let peak = probability(drop);
        playing[0] += 0.065 * (ramp - playing[0]);
        playing[1] += 0.16 * (peak - playing[1]);
        let drive = if sections.is_some() {
            0.52 * now + 0.48 * playing[1]
        } else {
            now
        };
        let contrast = (m.shape[2] * 1.6 + m.shape[3] * 0.7 - m.shape[1] * 0.37).clamp(0., 1.);
        f.arc = [drive, ascent.max(playing[0]), hit, contrast];
    }
}

// Measure each phrase against the same performance. A quiet lead can take
// over the picture even on a recording with very little midrange energy.
fn compose(frames: &[Frame], motifs: &mut [Motif]) {
    let mut voices: Vec<[f32; 10]> = motifs
        .iter()
        .map(|m| {
            let start = ((m.time * HZ).round() as usize).min(frames.len() - 1);
            let end = ((m.end * HZ).round() as usize).clamp(start + 1, frames.len());
            let mut v = [0.; 10];
            for f in &frames[start..end] {
                let [kick, snap, tick, _] = f.drums;
                let [bass, lead, bed, accent] = f.voices;
                let [drive, _, _, _] = f.arc;
                for (sum, x) in v.iter_mut().zip([
                    kick, snap, tick, bass, lead, bed, accent, drive, f.width, f.bands[7],
                ]) {
                    *sum += x;
                }
            }
            v.map(|x| x / (end - start) as f32)
        })
        .collect();
    for lane in 0..10 {
        let mut values: Vec<_> = voices.iter().map(|v| v[lane]).collect();
        values.sort_unstable_by(f32::total_cmp);
        let floor = values[values.len() / 8];
        let ceiling = values[values.len() * 7 / 8];
        for v in &mut voices {
            v[lane] = ((v[lane] - floor) / (ceiling - floor).max(0.14)).clamp(0., 1.);
        }
    }
    let mut recent = [0.; 4];
    for (v, motif) in voices.into_iter().zip(motifs) {
        let [kick, snap, tick, bass, lead, bed, accent, drive, width, air] = v;
        let build = frames[((motif.time + motif.end) * 0.5 * HZ) as usize].arc[1];
        // Scenography, line work, architecture and reflective surfaces can
        // share a shot. Avoid spending a whole section in the same framing.
        let mut focus = [
            0.56 * width + 0.71 * (1. - air) + 0.36 * bed + 0.58 * (1. - drive),
            0.72 * air + 0.39 * tick + 0.57 * (1. - bass) + 0.55 * build + 0.42 * (1. - drive),
            0.67 * drive + 0.65 * kick + 0.26 * snap + 0.39 * bass + 0.17 * (1. - width),
            0.84 * lead
                + 0.61 * bass
                + 0.28 * motif.shape[0]
                + 0.37 * accent
                + 0.28 * bed
                + 0.24 * drive,
        ];
        for (value, last) in focus.iter_mut().zip(recent) {
            *value -= 0.41 * last;
        }
        let top = focus.into_iter().fold(f32::NEG_INFINITY, f32::max);
        let weight = focus.map(|x| (1. + (x - top) * 2.45).max(0.).powi(2));
        let total = weight.iter().sum::<f32>();
        motif.focus = weight.map(|x| x / total);
        for (last, weight) in recent.iter_mut().zip(motif.focus) {
            *last = 0.48 * *last + weight;
        }
    }
}

// A circular mean keeps adjacent fifths close, including across the wrap.
// The other pair measures how tightly the low and high attacks lock to a
// particular point of the beat, even when the beat grid has a phase offset.
pub(super) fn identity(frames: &[Frame], beats: &[backend::analysis::AnalysisBeat]) -> [f32; 4] {
    use std::f32::consts::TAU;
    let mut notes = [0.; 12];
    let mut locks = [[0f32; 3]; 2];
    let mut beat = 0;
    for (i, f) in frames.iter().enumerate() {
        for (sum, v) in notes.iter_mut().zip(f.pitch) {
            *sum += v * f.bands[4];
        }
        let t = i as f64 / HZ;
        while beat + 1 < beats.len() && beats[beat + 1].time <= t {
            beat += 1;
        }
        if let Some(next) = beats.get(beat + 1) {
            let phase = ((t - beats[beat].time) / (next.time - beats[beat].time).max(0.01)) as f32;
            let (s, c) = (phase * TAU).sin_cos();
            for (acc, v) in locks.iter_mut().zip([f.drums[0], f.drums[2]]) {
                let weight = v.powi(4);
                acc[0] += weight * c;
                acc[1] += weight * s;
                acc[2] += weight;
            }
        }
    }
    let total = notes.iter().sum::<f32>().max(1.);
    let mut hue = [0.; 2];
    for (i, weight) in notes.iter().enumerate() {
        let (s, c) = (TAU * ((i * 7) % 12) as f32 / 12.).sin_cos();
        hue[0] += weight * c / total;
        hue[1] += weight * s / total;
    }
    let [bass, air] = locks.map(|[x, y, total]| x.hypot(y) / total.max(1.));
    [hue[0], hue[1], bass, air]
}
