use std::{collections::HashMap, fs, io::Read, path::Path};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::{Frame, HZ, Motif};

#[derive(Deserialize)]
struct Attack {
    t: f32,
    strength: f32,
}

#[derive(Deserialize)]
struct Stem {
    rms: Vec<f32>,
    #[serde(default)]
    onsets: Vec<Attack>,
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
    sections: Option<Sections>,
}

pub(super) fn fingerprint(path: &Path) -> Option<String> {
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
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn genome(key: &str, models: &Path, duration: f64) -> Option<Genome> {
    let root = models.parent()?;
    let bytes = fs::read(root.join("genomes").join(format!("{key}.genome.json")))
        .or_else(|_| fs::read(root.join("av-scores").join(format!("{key}.json"))))
        .ok()?;
    let g: Genome = serde_json::from_slice(&bytes).ok()?;
    if g.version != 3
        || g.track_sha256 != key
        || (duration - g.duration).abs() > 0.25
        || g.stems.rms_frame_rate <= 0.
        || g.sections.as_ref().is_some_and(|s| s.frame_rate <= 0.)
    {
        return None;
    }
    for name in ["bass", "vocals", "other", "drums"] {
        let stem = &g.stems.per_stem.get(name)?.rms;
        if stem.is_empty() || stem.len() as f64 / g.stems.rms_frame_rate < duration - 0.5 {
            return None;
        }
    }
    Some(g)
}

pub(super) const BINS: usize = 48;
pub(super) type Spectrum = [f32; BINS];

pub(super) fn edges() -> [usize; BINS + 1] {
    std::array::from_fn(|k| {
        (k + 2).max((2.25 * 400f32.powf(k as f32 / BINS as f32)).round() as usize)
    })
}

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
    id: Option<&str>,
    models: &Path,
    duration: f64,
    motifs: &mut [Motif],
) -> bool {
    let g = id.and_then(|key| genome(key, models, duration));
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
        let stems = ["drums", "bass", "vocals", "other", "guitar", "piano"].map(|key| {
            data.stems
                .per_stem
                .get(key)
                .map_or(&[][..], |s| s.rms.as_slice())
        });
        let scales = stems.map(|rms| {
            if rms.is_empty() {
                return 1.;
            }
            let mut values = rms.to_vec();
            (*values
                .select_nth_unstable_by(rms.len() * 97 / 100, f32::total_cmp)
                .1)
                .max(0.08)
        });
        for (i, sample) in parts.iter_mut().enumerate() {
            let index = (i as f64 / HZ * data.stems.rms_frame_rate).round() as usize;
            let [kit, bass, voice, backing, guitar, piano] = std::array::from_fn(|k| {
                let rms = stems[k];
                if rms.is_empty() {
                    return 0.;
                }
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
        for onset in &data.stems.per_stem["vocals"].onsets {
            if let Some(f) = frames.get_mut((onset.t * HZ as f32).round() as usize) {
                f.tone[3] = f.tone[3].max(onset.strength.clamp(0., 1.));
            }
        }
    }
    let mut tail = [0f32; 7];
    for (f, sample) in frames.iter_mut().zip(parts) {
        for j in 0..7 {
            let release = [0.78, 0.84, 0.63, 0.84, 0.91, 0.93, 0.82][j];
            tail[j] = sample[j].max(tail[j] * release);
        }
        f.drums[..3].copy_from_slice(&tail[..3]);
        f.voices = [tail[3], tail[4], tail[5], tail[6]];
    }
    arrange(frames, motifs, g.as_ref().and_then(|g| g.sections.as_ref()));
    compose(frames, motifs);
    g.is_some()
}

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
    let mut stage = [0.; 2];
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
        let hit = ((now - before) * 1.65).clamp(0., 1.) * (-7. * p).exp();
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
        let follow = if i == 0 { 1. } else { 0.12 + 0.53 * hit };
        stage[0] += follow * (drive - stage[0]);
        stage[1] += follow * (contrast - stage[1]);
        f.arc = [stage[0], ascent.max(playing[0]), hit, stage[1]];
    }
}

pub(super) struct Note {
    pub time: f32,
    pub strength: f32,
    pub register: f32,
    pub length: f32,
}

pub(super) fn transcribe(frames: &[Frame], spectra: &[Spectrum], stems: bool) -> [Vec<Note>; 4] {
    let mut parts: [Vec<Note>; 4] = std::array::from_fn(|_| Vec::new());
    let edges = edges();
    for (lane, (lo, hi, spacing, floor)) in [
        (0, 10, 7, 0.11),
        (10, 23, 5, 0.09),
        (23, 39, 5, 0.039),
        (41, 48, 3, 0.023),
    ]
    .into_iter()
    .enumerate()
    {
        let mut power = Vec::with_capacity(frames.len());
        let mut scores = Vec::with_capacity(frames.len());
        for (i, s) in spectra.iter().enumerate() {
            let prior = &spectra[i.saturating_sub(2)];
            let mut attack = 0.;
            let mut energy = 0.;
            let mut peak = (0., lo);
            for k in lo..hi {
                let delta = if lane == 2 {
                    let ahead = &spectra[(i + 1).min(frames.len() - 1)..(i + 5).min(frames.len())];
                    let before = &spectra[i.saturating_sub(3)..i.max(1)];
                    let mean =
                        |x: &[Spectrum]| x.iter().map(|f| f[k]).sum::<f32>() / x.len() as f32;
                    mean(ahead) - mean(before)
                } else {
                    s[k] - prior[k]
                };
                let bins = (edges[k + 1] - edges[k]) as f32;
                let value = delta.max(0.).powi(2) * bins;
                attack += value;
                energy += s[k] * s[k] * bins;
                if value > peak.0 {
                    peak = (value, k);
                }
            }
            let mut effort = attack.sqrt() / 620.;
            let f = &frames[i];
            if stems {
                let part = match lane {
                    0 => f.voices[0].max(f.drums[0]),
                    1 => f.drums[1],
                    2 => f.voices[1].max(f.voices[2]).max(f.voices[3]),
                    _ => f.drums[2],
                };
                effort *= 0.4 + 0.6 * part;
            }
            power.push(energy.sqrt());
            scores.push((effort, peak.1));
        }
        let mut scale: Vec<_> = scores.iter().map(|v| v.0).collect();
        let peak = (*scale
            .select_nth_unstable_by(frames.len() * 96 / 100, f32::total_cmp)
            .1)
            .max(floor * 2.5);
        let threshold = floor.max(peak * 0.32);
        for (i, &(effort, bin)) in scores.iter().enumerate() {
            if effort < threshold
                || scores[i.saturating_sub(spacing / 2)..i]
                    .iter()
                    .any(|v| v.0 >= effort)
                || scores[i + 1..(i + spacing / 2 + 1).min(frames.len())]
                    .iter()
                    .any(|v| v.0 > effort)
            {
                continue;
            }
            let register = (bin - lo) as f32 / (hi - lo - 1) as f32;
            let start = if lane == 2 {
                let floor = spectra[i.saturating_sub(4)][bin];
                (i.saturating_sub(1)..(i + 4).min(frames.len()))
                    .find(|&j| {
                        spectra[j][bin]
                            > floor
                                + 0.2 * effort * 620.
                                    / ((edges[bin + 1] - edges[bin]) as f32).sqrt()
                    })
                    .unwrap_or(i)
            } else {
                (i.saturating_sub(2)..=i)
                    .find(|&j| scores[j].0 > 0.4 * effort)
                    .unwrap_or(i)
            };
            let time = start as f32 / HZ as f32;
            let mut end = start + 1;
            let onset = power[start..(start + 4).min(frames.len())]
                .iter()
                .copied()
                .fold(0., f32::max);
            while end < (start + 75).min(frames.len()) && power[end] > onset * 0.32 {
                end += 1
            }
            if lane == 2 && end - start < 5 {
                continue;
            }
            if let Some(note) = parts[lane].last_mut() {
                if time - note.time < (spacing as f32 - 0.1) / HZ as f32 {
                    continue;
                }
                note.length = note.length.min(time - note.time);
            }
            parts[lane].push(Note {
                time,
                strength: (effort / peak).min(1.35),
                register,
                length: (end - start) as f32 / HZ as f32,
            });
        }
    }
    parts
}

pub(super) fn changes(
    frames: &[Frame],
    beats: &[backend::analysis::AnalysisBeat],
    duration: f64,
) -> Vec<f64> {
    let window =
        (120. * HZ / beats.first().map_or(120., |b| b.bpm.clamp(65., 205.))).round() as usize;
    let mut sum = vec![[0f64; 6]; frames.len() + 1];
    for (i, f) in frames.iter().enumerate() {
        let [bass, _, voice, air] = f.power;
        let energy = f.power.iter().map(|x| x * x).sum::<f32>().sqrt();
        for (j, value) in [
            energy * 1.6,
            bass * 1.45,
            voice * 1.12,
            air * 3.5,
            f.flux * 0.53,
            f.width * 0.42,
        ]
        .into_iter()
        .enumerate()
        {
            sum[i + 1][j] = sum[i][j] + value as f64;
        }
    }
    let mut edges = Vec::new();
    let mut strength = vec![0.; frames.len()];
    let mut difference = vec![0.; frames.len()];
    for i in window..frames.len().saturating_sub(window) {
        let contrast = |span: usize, j: usize| {
            let span = span.min(i).min(frames.len() - i);
            (sum[i + span][j] + sum[i - span][j] - 2. * sum[i][j]) / span as f64
        };
        let delta = |j| 0.44 * contrast(window, j) + 0.56 * contrast(window * 2, j);
        let change = (5.6 * delta(0).abs() + 4.6 * delta(5).abs()).min(1.);
        difference[i] = (0..6).map(|j| delta(j).powi(2)).sum::<f64>().sqrt();
        strength[i] = change * difference[i];
    }
    for (i, &value) in strength.iter().enumerate() {
        if value < 0.405
            || strength[i - window..i].iter().any(|&x| x >= value)
            || strength[i + 1..=i + window].iter().any(|&x| x > value)
        {
            continue;
        }
        let local = |k: usize| frames[k].flux / (1. + k.abs_diff(i) as f32 * 0.42);
        let k = (i - 4..=i + 4)
            .max_by(|&a, &b| local(a).total_cmp(&local(b)))
            .unwrap();
        let index = if local(k) > 0.35 { k } else { i };
        let time = index as f64 / HZ;
        let aligned = beats.iter().find(|b| (b.time - time).abs() <= 0.032);
        edges.push(aligned.map_or(time, |b| b.time));
    }
    let downbeat = beats.iter().position(|b| b.beat == 1).unwrap_or(0);
    let spaces: Vec<_> = beats
        .windows(2)
        .flat_map(|b| [b[0].time, (b[0].time + b[1].time) * 0.5])
        .enumerate()
        .map(|(n, time)| {
            let i = ((time * HZ).round() as usize).min(frames.len() - 1);
            let mut change = 0f64;
            let mut flux = 0f32;
            let mut bass = 0f32;
            for k in i.saturating_sub(3)..(i + 4).min(frames.len()) {
                change = change.max(difference[k]);
                flux = flux.max(frames[k].flux);
                bass = bass.max(frames[k].power[0] - frames[k.saturating_sub(3)].power[0]);
            }
            let prior = if n % 32 == 2 * downbeat { 0.024 } else { 0. };
            let accent = change * f64::from((0.24 + bass) * (0.9 + 0.38 * flux));
            (time, prior + if beats.len() >= 48 { accent } else { 0. })
        })
        .collect();
    let cadence: Vec<f64> = (0..spaces.len())
        .map(|i| {
            (-5i32..=5)
                .filter_map(|j| {
                    let other = i.checked_add_signed(j as isize * 32)?;
                    Some(spaces.get(other)?.1 * f64::from(6 - j.abs()))
                })
                .sum()
        })
        .collect();
    let rest = 2.4 * window as f64 / HZ;
    for (i, &(time, _)) in spaces.iter().enumerate() {
        let weight = cadence[i];
        if time > 0.5
            && time < duration - 0.5
            && weight > 0.
            && cadence[i.saturating_sub(20)..i].iter().all(|&x| x < weight)
            && cadence[i + 1..(i + 21).min(spaces.len())]
                .iter()
                .all(|&x| x <= weight)
            && !edges.iter().any(|t| (time - t).abs() < rest)
        {
            edges.push(time);
        }
    }
    edges
}

fn compose(frames: &[Frame], motifs: &mut [Motif]) {
    for m in motifs {
        let start = ((m.time * HZ).round() as usize).min(frames.len() - 1);
        let stop = ((m.end * HZ).round() as usize).clamp(start + 1, frames.len());
        let section = &frames[start..stop];
        let [low, body, voice, air, flux, width] = std::array::from_fn::<_, 6, _>(|j| {
            section
                .iter()
                .map(|f| {
                    [
                        f.power[0], f.power[1], f.power[2], f.power[3], f.flux, f.width,
                    ][j]
                })
                .sum::<f32>()
                / section.len() as f32
        });
        let curve = |x: f32| {
            let t = x.clamp(0., 1.);
            t * t * (3. - 2. * t)
        };
        let pressure = curve((low + body * 0.25 + voice * 0.1 + air * 0.6 - 0.15) / 0.19)
            .max(curve((m.shape[0] - 0.44) / 0.27) * curve((low - 0.085) / 0.105));
        let attack = curve((flux + air * 1.25 - width * 0.095 - 0.19) / 0.195);
        m.focus = [
            (1. - attack) * (1. - pressure),
            attack * (1. - pressure),
            attack * pressure,
            (1. - attack) * pressure,
        ];
    }
}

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
pub(super) fn refrains(spectra: &[Spectrum], lead: &[Note], span: usize) -> Vec<[f32; 2]> {
    let Some(anchor) = lead.iter().find(|n| n.strength > 0.62 && n.length > 0.12) else {
        return Vec::new();
    };
    let start = (anchor.time * HZ as f32).round() as usize;
    if start + span * 2 >= spectra.len() {
        return Vec::new();
    }
    let scale: [f32; 11] = std::array::from_fn(|j| {
        let mut column: Vec<_> = spectra.iter().map(|x| x[j + 28]).collect();
        let peak = *column
            .select_nth_unstable_by(spectra.len() * 92 / 100, f32::total_cmp)
            .1;
        (0.45 * peak).max(0.01)
    });
    let pitch: Vec<_> = spectra
        .iter()
        .map(|x| {
            let p: [f32; 11] = std::array::from_fn(|j| (x[j + 28] / scale[j]).ln_1p());
            let floor = p.iter().sum::<f32>() * 0.67 / 11.;
            p.map(|v| v - floor)
        })
        .collect();
    let target = &pitch[start..start + span];
    let profile = |part: &[[f32; 11]]| {
        let mut sum = [0.; 11];
        let mut energy = 0.;
        for x in part.iter().step_by(3) {
            for j in 0..11 {
                sum[j] += x[j];
                energy += x[j] * x[j];
            }
        }
        let mean = sum.map(|v| v / span.div_ceil(3) as f32);
        let variance = energy - mean.iter().zip(sum).map(|(x, y)| x * y).sum::<f32>();
        (mean, energy, variance)
    };
    let (mean, level, variance) = profile(target);
    let mut hits = vec![[anchor.time, 1.]];
    for i in start + span..=pitch.len() - span {
        let part = &pitch[i..i + span];
        let (_, power, energy) = profile(part);
        if power < level * 0.55 || energy < 1. {
            continue;
        }
        let mut dot = 0.;
        for (a, b) in target.iter().zip(part).step_by(3) {
            for j in 0..11 {
                dot += (a[j] - mean[j]) * b[j];
            }
        }
        let score = dot / (energy * variance).max(1.).sqrt();
        if score < 0.39 {
            continue;
        }
        let time = i as f32 / HZ as f32;
        let last = hits.last_mut().unwrap();
        if (time - last[0]) * HZ as f32 >= span as f32 {
            hits.push([time, score.min(1.)]);
        } else if score > last[1] {
            *last = [time, score.min(1.)];
        }
    }
    if !hits.iter().skip(1).any(|n| n[1] > 0.52) {
        hits.clear()
    }
    hits
}
