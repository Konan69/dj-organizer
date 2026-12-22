mod direction;
mod layers;
mod lyrics;
mod motion;

pub use direction::{Direction, World};

use std::path::Path;

use anyhow::Result;
use backend::analysis::AnalysisBeat;
use serde::Serialize;

use crate::{BeatEngine, beats, decode, iron_grid::Spectrum};

const RATE: usize = 22_050;
const TRACE_RATE: usize = 8000;
const HOP: usize = 441;
const FFT: usize = 2048;
const HZ: f64 = RATE as f64 / HOP as f64;
const EDGES: [usize; 10] = [25, 65, 120, 220, 450, 900, 1600, 2600, 4000, 9500];
const BANDS: usize = EDGES.len() - 1;

#[derive(Clone, Copy, Default)]
struct Frame {
    bands: [f32; BANDS],
    spectrum: [f32; 16],
    power: [f32; 4],
    flux: f32,
    pitch: [f32; 12],
    impact: f32,
    level: f32,
    width: f32,
    travel: f32,
    drums: [f32; 4],
    voices: [f32; 4],
    tone: [f32; 4],
    path: [f32; 4],
    arc: [f32; 4],
}

#[derive(Serialize)]
pub struct Motif {
    pub time: f64,
    pub end: f64,
    pub source: f64,
    pub similarity: f32,
    pub shape: [f32; 4],
    pub focus: [f32; 4],
    pub activity: [f32; 4],
}

#[derive(Serialize)]
pub struct Score {
    #[serde(skip)]
    pub fingerprint: Option<String>,
    pub direction: Direction,
    pub directed: bool,
    pub duration: f64,
    pub bpm: Option<f64>,
    pub motifs: Vec<Motif>,
    pub cues: Vec<Cue>,
    pub separated_stems: bool,
    pub identity: [f32; 4],
    pub character: [f32; 4],
    pub pattern: [[f32; 4]; 16],
    pub refrains: Vec<[f32; 2]>,
    pub refrain_seconds: f32,
    #[serde(skip)]
    beats: Vec<f64>,
    #[serde(skip)]
    frames: Vec<Frame>,
    #[serde(skip)]
    parts: [Vec<layers::Note>; 4],
    #[serde(skip)]
    words: Vec<lyrics::Line>,
    #[serde(skip)]
    trace: Vec<[i16; 2]>,
}

#[derive(Default, Clone, Copy, Serialize)]
pub struct Moment {
    pub clock: [f32; 4],
    pub levels: [f32; 4],
    pub shape: [f32; 4],
    pub focus: [f32; 4],
    pub change: [f32; 4],
    pub pitch: [f32; 12],
    pub from: [f32; 4],
    pub to: [f32; 4],
    pub motion: [f32; 4],
    pub drums: [f32; 4],
    pub voices: [f32; 4],
    pub arc: [f32; 4],
    pub power: [f32; 4],
    pub activity: [f32; 4],
    pub tone: [f32; 4],
    pub path: [f32; 4],
    pub story: [f32; 4],
}

#[derive(Serialize)]
pub struct Cue {
    time: f64,
    form: [f32; 4],
    strength: f32,
    scene: f32,
}

impl Score {
    pub fn read(path: &Path, models: &Path, grid: &[AnalysisBeat]) -> Result<Self> {
        Self::rehearse(path, models, grid, None)
    }

    pub fn rehearse(
        path: &Path,
        models: &Path,
        grid: &[AnalysisBeat],
        proposal: Option<&Direction>,
    ) -> Result<Self> {
        let pcm = decode::decode(path)?;
        let duration = pcm.mono.len() as f64 / f64::from(pcm.rate);
        let mono = decode::resample(&pcm.mono, pcm.rate, RATE as u32);
        let (mut frames, spectra) = extract(&mono, &pcm.stereo, pcm.rate);
        let (grid, bpm) = if grid.len() > 1 {
            (grid.to_vec(), Some(grid[0].bpm))
        } else {
            let full = decode::resample(&pcm.mono, pcm.rate, 44_100);
            let (beats, bpm, engine) = beats::analyze(&mono, &full, models, duration);
            match (engine, bpm) {
                (BeatEngine::Dsp, Some(tempo)) if tempo * 1.5 <= 190. => {
                    check_triplet_grid(&frames, tempo).unwrap_or((beats, bpm))
                }
                _ => (beats, bpm),
            }
        };
        let mut motifs = score_motifs(&frames, &grid, duration);
        let id = layers::fingerprint(path);
        let direction = if let Some(proposal) = proposal {
            proposal.check(duration)?;
            Some(proposal.clone())
        } else {
            id.as_ref().and_then(|key| {
                let file = models
                    .parent()?
                    .join("av-scores")
                    .join(format!("{key}.show.json"));
                let plan: Direction = serde_json::from_slice(&std::fs::read(file).ok()?).ok()?;
                plan.check(duration).ok()?;
                Some(plan)
            })
        };
        let words = if let Some(text) = direction.as_ref().and_then(|p| p.lyrics.as_deref()) {
            let lines = lyrics::parse(text, duration as f32);
            anyhow::ensure!(
                text.trim().is_empty() || !lines.is_empty(),
                "No timed LRC lines within the recording"
            );
            lines
        } else {
            lyrics::read(path, id.as_deref(), models, duration as f32)
        };
        let separated_stems = layers::perform(
            &mut frames,
            &spectra,
            id.as_deref(),
            models,
            duration,
            &mut motifs,
        );
        let mut parts = layers::transcribe(&frames, &spectra, separated_stems);
        motion::conduct(&mut frames, &mut parts[2], &motifs);
        for m in &mut motifs {
            for (rate, lane) in m.activity.iter_mut().zip(&parts) {
                let start = lane.partition_point(|n| n.time < m.time as f32);
                let stop = lane.partition_point(|n| n.time < m.end as f32);
                let attacks = lane[start..stop]
                    .iter()
                    .filter(|n| n.strength > 0.62)
                    .count();
                *rate = attacks as f32 / (m.end - m.time).max(0.5) as f32;
            }
        }
        let mut pattern = [[0f32; 4]; 16];
        let first = parts
            .iter()
            .filter_map(|p| p.first())
            .map(|n| n.time)
            .fold(f32::INFINITY, f32::min);
        let step = 30. / bpm.unwrap_or(120.).clamp(40., 260.) as f32;
        let span = ((12. * step).clamp(1.6, 2.8) * HZ as f32).round() as usize;
        let refrains = layers::refrains(&spectra, &parts[2], span);
        for (lane, notes) in parts.iter().enumerate() {
            for n in notes {
                let i = ((n.time - first) / step).round() as usize;
                let Some(cell) = pattern.get_mut(i) else {
                    break;
                };
                cell[lane] = cell[lane].max(n.strength.min(1.));
            }
        }
        let mut character = [0.; 4];
        let mut hold = [0.; 4];
        for f in &mut frames {
            for (sum, x) in character
                .iter_mut()
                .zip([f.flux, f.power[3], f.width, f.power[0]])
            {
                *sum += x;
            }
            for (value, prior) in f.power.iter_mut().zip(&mut hold) {
                *prior += (*value - *prior) * if *value > *prior { 0.26 } else { 0.085 };
                *value = *prior;
            }
        }
        let character = character.map(|x| x / frames.len() as f32);
        let identity = layers::identity(&frames, &grid);
        let cues = direct(&frames, &motifs, bpm);
        let directed = direction.is_some();
        let direction = direction.unwrap_or_else(|| {
            Direction::arrange(
                &frames,
                &motifs,
                character,
                identity,
                separated_stems,
                &words,
            )
        });
        let trace = (0..(duration * TRACE_RATE as f64) as usize)
            .map(|i| {
                let sample =
                    |n: usize| (n * pcm.rate as usize / TRACE_RATE * 2).min(pcm.stereo.len());
                let a = sample(i);
                let b = sample(i + 1).max(a + 2).min(pcm.stereo.len());
                let mut pair = [0.; 2];
                for frame in pcm.stereo[a..b].chunks_exact(2) {
                    pair[0] += frame[0];
                    pair[1] += frame[1];
                }
                pair.map(|v| (v * (2. * 32767.) / (b - a).max(2) as f32) as i16)
            })
            .collect();
        Ok(Self {
            fingerprint: id,
            direction,
            directed,
            duration,
            bpm,
            motifs,
            cues,
            separated_stems,
            identity,
            character,
            pattern,
            refrains,
            refrain_seconds: span as f32 / HZ as f32,
            parts,
            trace,
            words,
            beats: grid.iter().map(|b| b.time).collect(),
            frames,
        })
    }

    /// Entry and exit times in source seconds. Bridge the gaps between
    /// consecutive strikes of a pattern, but keep the rests in a vocal edit.
    pub fn spans(&self) -> [Vec<[f64; 2]>; 6] {
        let join = (1.15 * 60. / self.bpm.unwrap_or(120.)).clamp(0.41, 0.82);
        let mut ranges: [Vec<[f64; 2]>; 6] = Default::default();
        for (i, frame) in self.frames.iter().enumerate() {
            let at = i as f64 / HZ;
            let [kick, body, high, _] = frame.drums;
            let [sub, lead, bed, detail] = frame.voices;
            let present = [
                frame.level < 0.007,
                frame.bands[0].max(frame.bands[1]) > 0.59 || sub > 0.41,
                kick.max(body) > 0.2,
                high > 0.21,
                lead > 0.23,
                bed.max(detail) > 0.24,
            ];
            for (lane, on) in present.into_iter().enumerate() {
                if !on {
                    continue;
                }
                let gap = match lane {
                    0 => 0.,
                    4 => 0.21,
                    _ => join,
                };
                let end = ((i + 1) as f64 / HZ).min(self.duration);
                if let Some(last) = ranges[lane].last_mut()
                    && at - last[1] <= gap
                {
                    last[1] = end;
                } else {
                    ranges[lane].push([at, end]);
                }
            }
        }
        for (lane, range) in ranges.iter_mut().enumerate() {
            range.retain(|&[a, b]| b - a >= if lane == 0 { 0.059 } else { 0.099 });
        }
        ranges
    }

    pub fn lines(&self) -> impl Iterator<Item = (f32, f32, String)> + '_ {
        self.words.iter().map(|l| {
            (
                l.start,
                l.end,
                l.glyphs
                    .iter()
                    .filter_map(|g| char::from_u32(g[0] as u32))
                    .collect(),
            )
        })
    }

    pub fn lyric(&self, t: f32) -> Option<(f32, f32, &[[f32; 4]])> {
        let index = self.words.partition_point(|l| l.start <= t);
        let line = self.words.get(index.checked_sub(1)?)?;
        (t < line.end + 1.6).then_some((line.start, line.end, &line.glyphs))
    }

    pub fn trail(&self, seconds: f32) -> impl Iterator<Item = [f32; 4]> + '_ {
        let position = seconds * HZ as f32;
        (0..64).map(move |i| {
            let t = position - (2 * i) as f32;
            if t < 0. {
                return [0.; 4];
            }
            let k = (t as usize).min(self.frames.len() - 1);
            let a = self.frames[k].path;
            let b = self.frames[(k + 1).min(self.frames.len() - 1)].path;
            std::array::from_fn(|j| a[j] + (b[j] - a[j]) * t.fract())
        })
    }

    pub fn trace(&self, seconds: f32) -> impl Iterator<Item = [f32; 4]> + '_ {
        let end = (f64::from(seconds) * TRACE_RATE as f64) as usize;
        let window =
            &self.trace[end.saturating_sub(577).min(self.trace.len())..end.min(self.trace.len())];
        let mut bass = 0.;
        window
            .iter()
            .enumerate()
            .map(move |(i, &[l, r])| {
                let [l, r] = [l, r].map(|v| f32::from(v) / 32768.);
                bass += 0.105 * ((l + r) * 0.5 - bass);
                let delay = window[i.saturating_sub(29)];
                [
                    l,
                    r,
                    (f32::from(delay[0]) + f32::from(delay[1])) / 65536.,
                    bass,
                ]
            })
            .skip(64)
    }

    pub fn attacks(&self, seconds: f32) -> impl Iterator<Item = [f32; 4]> + '_ {
        let position = seconds * HZ as f32;
        (0..64).map(move |i| {
            let t = position - i as f32;
            if t < 0.0 {
                return [0.; 4];
            }
            let k = (t as usize).min(self.frames.len() - 1);
            let strike = |j: usize| {
                let now = self.frames[j];
                let prior = self.frames[j.saturating_sub(3)];
                let [bass, body, air, _] =
                    std::array::from_fn(|d| (now.drums[d] - prior.drums[d]).max(0.));
                [bass, body, air, now.impact]
            };
            let a = strike(k);
            let b = strike((k + 1).min(self.frames.len() - 1));
            std::array::from_fn(|d| a[d] + (b[d] - a[d]) * t.fract())
        })
    }

    pub fn spectrum(&self, seconds: f32) -> impl Iterator<Item = [f32; 16]> + '_ {
        let position = seconds * HZ as f32;
        (0..32).map(move |i| {
            let t = position - (2 * i) as f32;
            if t < 0. {
                return [0.; 16];
            }
            let k = (t as usize).min(self.frames.len() - 1);
            let a = &self.frames[k].spectrum;
            let b = &self.frames[(k + 1).min(self.frames.len() - 1)].spectrum;
            std::array::from_fn(|j| a[j] + t.fract() * (b[j] - a[j]))
        })
    }

    pub fn notes(&self, seconds: f32) -> [[f32; 4]; 32] {
        let mut notes = [[0.; 4]; 32];
        for (slots, part) in notes.chunks_exact_mut(8).zip(&self.parts) {
            let end = part.partition_point(|n| n.time <= seconds);
            for i in end.saturating_sub(slots.len())..end {
                let note = &part[i];
                let age = seconds - note.time;
                if age < note.length + 2.5 {
                    slots[i % 8] = [age, note.strength, note.register, note.length];
                }
            }
        }
        notes
    }

    pub fn refrain(&self, seconds: f32) -> Option<[f32; 4]> {
        let end = self.refrains.partition_point(|n| n[0] <= seconds);
        let [time, confidence] = self.refrains[end.checked_sub(1)?];
        let age = seconds - time;
        (age < self.refrain_seconds).then(|| {
            [
                age,
                confidence,
                self.refrains[0][0] + age,
                self.refrain_seconds,
            ]
        })
    }

    pub fn at(&self, seconds: f64) -> Moment {
        let t = seconds.clamp(0., self.duration);
        let at = t * HZ;
        let index = (at as usize).min(self.frames.len() - 1);
        let frame = self.frames[index];
        let next = self.frames[(index + 1).min(self.frames.len() - 1)];
        let interpolate = |a: f32, b: f32| a + (b - a) * at.fract() as f32;
        let i = self.beats.partition_point(|&beat| beat <= t);
        let beat = if self.beats.len() >= 2 {
            let k = i.clamp(1, self.beats.len() - 1);
            let step = (self.beats[k] - self.beats[k - 1]).max(0.001);
            (k - 1) as f64 + (t - self.beats[k - 1]) / step
        } else {
            0.
        };
        let m = self
            .motifs
            .partition_point(|m| m.time <= t)
            .saturating_sub(1);
        let current = &self.motifs[m];
        let target = self.motifs.get(m + 1).unwrap_or(current);
        let progress =
            ((t - current.time) / (current.end - current.time).max(0.001)).clamp(0., 1.) as f32;
        let blend = ((progress - 0.75) * 4.).max(0.);
        let blend = blend * blend * (3. - 2. * blend);
        let shape = std::array::from_fn(|i| {
            current.shape[i] + (target.shape[i] - current.shape[i]) * blend
        });
        let previous = &self.motifs[m.saturating_sub(1)];
        let boundary = ((current.time * HZ).round() as usize).min(self.frames.len() - 1);
        let arrival = self.frames[boundary].arc[2];
        let transition = 0.08 + 1.17 * (1. - arrival).powi(3) * (1. - 0.84 * current.focus[2]);
        let reveal = ((t - current.time) as f32 / transition).clamp(0., 1.);
        let reveal = reveal * reveal * (3. - 2. * reveal);
        let level = |i| interpolate(frame.bands[i], next.bands[i]);
        let cue = self
            .cues
            .partition_point(|cue| cue.time <= t)
            .saturating_sub(1);
        let from = &self.cues[cue];
        let to = self.cues.get(cue + 1).unwrap_or(from);
        let gap = (to.time - from.time).max(1. / HZ);
        let span = (gap * 0.78).min(0.68 - 0.54 * f64::from(to.strength));
        let x = (1. - (to.time - t) / span).clamp(0., 1.) as f32;
        let morph = x * x * (3. - 2. * x);
        let decay = (-8.0 * (t - from.time)).exp() as f32;
        let root = (current.source * HZ).round() as usize;
        let at_source = (root + index.saturating_sub(boundary)).min(self.frames.len() - 1);
        let earlier = self.frames[at_source].path;
        let following = self.frames[(at_source + 1).min(self.frames.len() - 1)].path;
        Moment {
            tone: std::array::from_fn(|k| interpolate(frame.tone[k], next.tone[k])),
            path: std::array::from_fn(|k| interpolate(frame.path[k], next.path[k])),
            story: [
                (t / self.duration.max(0.001)) as f32,
                (self.duration - t) as f32,
                interpolate(earlier[0], following[0]),
                interpolate(earlier[1], following[1]),
            ],
            activity: std::array::from_fn(|k| {
                previous.activity[k] + (current.activity[k] - previous.activity[k]) * reveal
            }),
            focus: std::array::from_fn(|k| {
                previous.focus[k] + (current.focus[k] - previous.focus[k]) * reveal
            }),
            power: std::array::from_fn(|k| interpolate(frame.power[k], next.power[k])),
            drums: std::array::from_fn(|k| interpolate(frame.drums[k], next.drums[k])),
            voices: std::array::from_fn(|k| interpolate(frame.voices[k], next.voices[k])),
            arc: std::array::from_fn(|k| interpolate(frame.arc[k], next.arc[k])),
            from: from.form,
            to: to.form,
            motion: [
                morph,
                from.strength * decay,
                from.scene + (to.scene - from.scene) * morph,
                current.source as f32,
            ],
            clock: [
                t as f32,
                beat as f32,
                progress,
                interpolate(frame.travel, next.travel),
            ],
            levels: [
                (level(0) + level(1)) * 0.5,
                (level(3) + level(4) + level(5)) / 3.,
                (level(7) + level(8)) * 0.5,
                interpolate(frame.impact, next.impact),
            ],
            shape,
            change: [
                interpolate(frame.width, next.width),
                previous.similarity + (current.similarity - previous.similarity) * reveal,
                blend,
                (current.time - current.source) as f32,
            ],
            pitch: std::array::from_fn(|k| interpolate(frame.pitch[k], next.pitch[k])),
        }
    }
}

fn direct(frames: &[Frame], motifs: &[Motif], bpm: Option<f64>) -> Vec<Cue> {
    let mut cues = Vec::new();
    let beat = (60. * HZ / bpm.unwrap_or(120.).clamp(40., 260.)).round() as usize;
    for motif in motifs {
        let start = ((motif.time * HZ).round() as usize).min(frames.len() - 1);
        let end = ((motif.end * HZ).round() as usize).clamp(start + 1, frames.len());
        let [bass, air, width, pitch] = motif.shape;
        let scene = (0.5 + 0.62 * (air - bass) + 0.27 * (width - 0.35)).clamp(0., 1.);
        let mut last = start;
        for i in start..end {
            let f = &frames[i];
            if i != start {
                if i - last < beat * 2 || end - i < beat {
                    continue;
                }
                let movement = f
                    .pitch
                    .iter()
                    .zip(frames[last].pitch)
                    .map(|(x, y)| (x - y).abs())
                    .sum::<f32>();
                if movement < 0.65 || f.impact < 0.28 || f.impact < frames[i - 1].impact {
                    continue;
                }
            }
            let source = (motif.source * HZ).round() as usize + i - start;
            let sample = &frames[(source + 3).min(frames.len() - 1)];
            let root = sample
                .pitch
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            let [sub, low, _, body, _, vocal, edge, _, high] = sample.bands;
            let folds = 2. + (sample.pitch.iter().filter(|&&v| v > 0.09).count() as f32).min(8.);
            let ratio = 1. + ((root * 7) % 12) as f32 * 0.5;
            let contour =
                (sub * 0.39 + low * 0.22 + air * 0.46 - width * 0.42 + pitch * 0.3).clamp(0., 1.);
            let twist = ((edge - vocal) * 2.1 + high - body).clamp(-1.5, 1.5);
            cues.push(Cue {
                time: i as f64 / HZ,
                form: [folds, ratio.round(), contour, twist],
                strength: f.impact,
                scene,
            });
            last = i;
        }
    }
    cues
}

fn check_triplet_grid(frames: &[Frame], bpm: f64) -> Option<(Vec<AnalysisBeat>, Option<f64>)> {
    let span = 32. * 60. * HZ / bpm;
    if (frames.len() as f64) < 3. * span {
        return None;
    }
    let mismatch = |lag: usize| {
        let mut error = 0.;
        for (a, b) in frames.iter().zip(&frames[lag..]) {
            for (x, y) in a.bands.iter().zip(b.bands) {
                error += (x - y).abs();
            }
        }
        error / (frames.len() - lag) as f32
    };
    let best = |n: f64| {
        let center = n.round() as usize;
        (center - 4..=center + 4)
            .map(|lag| (lag, mismatch(lag)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap()
    };
    let (fast, error) = best(span / 1.5);
    let max_relative_error = 0.9;
    if error >= best(span).1 * max_relative_error
        || best(fast as f64 / 2.).1 >= best(span / 2.).1 * max_relative_error
    {
        return None;
    }
    let period = best(fast as f64 * 4.).0 as f64 / 128.;
    let mut accents = vec![0.; (4. * period).ceil() as usize];
    for (start, pair) in frames.windows(2).enumerate() {
        let i = ((start + 1) as f64 % (4. * period)) as usize;
        accents[i] += (pair[1].bands[0] - pair[0].bands[0]).max(0.);
    }
    let offset = accents
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))?
        .0 as f64;
    let bpm = 60. * HZ / period;
    let grid = (-3i32..)
        .map(|n| AnalysisBeat {
            time: (offset + f64::from(n) * period) / HZ,
            bpm,
            beat: (n.rem_euclid(4) + 1) as u8,
        })
        .skip_while(|b| b.time < 0.)
        .take_while(|b| b.time * HZ < frames.len() as f64)
        .collect();
    Some((grid, Some(bpm)))
}

fn extract(mono: &[f32], stereo: &[f32], rate: u32) -> (Vec<Frame>, Vec<layers::Spectrum>) {
    let mut spectrum = Spectrum::new(FFT);
    let mut frames = Vec::with_capacity(mono.len().div_ceil(HOP));
    let mut spectra = Vec::with_capacity(frames.capacity());
    let edges = layers::edges();
    let bins = EDGES.map(|hz| (hz * FFT).div_ceil(RATE));
    let mut energy: Vec<f32> = mono
        .chunks(RATE / 10)
        .map(|part| part.iter().map(|x| x * x).sum::<f32>() / part.len() as f32)
        .collect();
    let loud = energy.len() * 95 / 100;
    let reference = energy.select_nth_unstable_by(loud, f32::total_cmp).1.sqrt();
    let gain = 0.52 / reference.max(0.065);
    let mut padded = vec![0.; FFT / 2];
    padded.extend(mono.iter().map(|v| v * gain));
    let mut previous = Frame::default();
    let mut travel = 0.;
    let mut audible = 0f32;
    for start in (0..mono.len()).step_by(HOP) {
        let transform = spectrum.frame(&padded[start..]);
        spectra.push(std::array::from_fn(|k| {
            let slice = &transform[edges[k]..edges[k + 1]];
            (slice.iter().map(|x| x.norm_sqr()).sum::<f32>() / slice.len() as f32).sqrt()
        }));
        let mut f = Frame::default();
        f.tone = motion::pitch(transform, &previous);
        for (i, value) in f.spectrum.iter_mut().enumerate() {
            let bins = &transform[edges[i * 3]..edges[i * 3 + 3]];
            let amplitude = bins.iter().map(|v| v.norm_sqr()).sum::<f32>().sqrt();
            let level = (amplitude / 24.).ln_1p() / 3.;
            *value = level.max(previous.spectrum[i] * 0.82);
        }
        let energy_bands = [bins[0], bins[2], bins[5], bins[8], bins[9]];
        for (level, pair) in f.power.iter_mut().zip(energy_bands.windows(2)) {
            let sum = transform[pair[0]..pair[1]]
                .iter()
                .map(|x| x.norm_sqr())
                .sum::<f32>();
            *level = (sum * (16. / 3.)).sqrt() / FFT as f32;
        }
        for (i, edge) in bins.windows(2).enumerate() {
            let band = &transform[edge[0]..edge[1]];
            let energy = band.iter().map(|v| v.norm_sqr()).sum::<f32>() / band.len() as f32;
            f.bands[i] = energy.ln_1p();
        }
        for i in bins[2]..bins[6] {
            let mag = transform[i].norm_sqr();
            if mag <= transform[i - 1].norm_sqr() || mag < transform[i + 1].norm_sqr() {
                continue;
            }
            let note =
                (12. * (i as f32 * RATE as f32 / FFT as f32 / 440.).log2()).round() as i32 + 69;
            f.pitch[note.rem_euclid(12) as usize] += mag.sqrt();
        }
        let sum = f.pitch.iter().sum::<f32>().max(1.);
        for (x, old) in f.pitch.iter_mut().zip(previous.pitch) {
            *x = 0.88 * old + 0.12 * (*x / sum);
        }
        let sample = |n: usize| (n * rate as usize / RATE * 2).min(stereo.len());
        let (mut mid, mut side) = (0., 0.);
        for p in stereo[sample(start)..sample(start + HOP)].chunks_exact(2) {
            mid += (p[0] + p[1]).powi(2);
            side += (p[0] - p[1]).powi(2);
        }
        let samples = (sample(start + HOP) - sample(start)).max(2) as f32;
        let rms = ((mid + side) / (2. * samples)).sqrt();
        f.level = rms * gain;
        let input = (f.level * 32.).min(1.);
        audible += if input > audible { 0.53 } else { 0.13 } * (input - audible);
        f.drums[3] = audible;
        f.width = 0.82 * previous.width + 0.18 * (side / (mid + side + 1e-8)).sqrt();
        previous = f;
        frames.push(f);
    }
    let mut levels = vec![0.; frames.len()];
    for k in 0..BANDS {
        for (v, f) in levels.iter_mut().zip(&frames) {
            *v = f.bands[k];
        }
        let rank = levels.len() * 95 / 100;
        let scale = levels
            .select_nth_unstable_by(rank, f32::total_cmp)
            .1
            .max(1.);
        for f in &mut frames {
            f.bands[k] = (f.bands[k] / scale).min(1.4);
        }
    }
    previous = Frame::default();
    for f in &mut frames {
        let attack = f
            .bands
            .iter()
            .zip(previous.bands)
            .map(|(x, p)| (x - p).max(0.))
            .sum::<f32>();
        f.flux = attack;
        f.impact = (attack * 0.48).min(1.).max(previous.impact * 0.80);
        travel +=
            (0.65 * f.bands[0] + 0.4 * f.bands[3] + 0.7 * f.bands[7] + 0.55 * f.impact) / HZ as f32;
        f.travel = travel;
        previous = *f;
    }
    (frames, spectra)
}

const SLICES: usize = 64;

fn repeat(frames: &[Frame], start: usize, length: usize) -> (usize, f32) {
    if start < length || length < SLICES {
        return (start, 0.);
    }
    let offsets: [usize; SLICES] = std::array::from_fn(|j| (2 * j + 1) * length / (2 * SLICES));
    let mut shape = offsets.map(|j| frames[start + j].bands);
    let mut mean = [0.; BANDS];
    for sample in &shape {
        for (m, x) in mean.iter_mut().zip(sample) {
            *m += x / SLICES as f32;
        }
    }
    let mut norm = 0.;
    for sample in &mut shape {
        for (v, m) in sample.iter_mut().zip(mean) {
            *v -= m;
            norm += *v * *v;
        }
    }
    if norm < 0.01 {
        return (start, 0.);
    }
    let mut best = (start, 0.);
    for candidate in 0..=start - length {
        let mut sums = [0.; BANDS];
        let (mut dot, mut energy) = (0., 0.);
        for (pattern, offset) in shape.iter().zip(offsets) {
            let bands = frames[candidate + offset].bands;
            for k in 0..BANDS {
                sums[k] += bands[k];
                dot += pattern[k] * bands[k];
                energy += bands[k] * bands[k];
            }
        }
        let variance = energy - sums.iter().map(|v| v * v).sum::<f32>() / SLICES as f32;
        if variance > 0.01 {
            let corr = dot / (variance * norm).sqrt();
            if corr > 0.72 && corr > best.1 {
                best = (candidate, corr.min(1.));
            }
        }
    }
    best
}

fn score_motifs(frames: &[Frame], beats: &[AnalysisBeat], duration: f64) -> Vec<Motif> {
    let mut starts = vec![0.];
    starts.extend(layers::changes(frames, beats, duration));
    starts.sort_by(f64::total_cmp);
    starts.push(duration);
    starts
        .windows(2)
        .map(|pair| {
            let (time, end) = (pair[0], pair[1]);
            let start = ((time * HZ).round() as usize).min(frames.len() - 1);
            let stop = ((end * HZ).round() as usize).clamp(start + 1, frames.len());
            let (source, similarity) = repeat(frames, start, stop - start);
            let samples = &frames[source..source + stop - start];
            let mut shape = [0.; 4];
            for f in samples {
                shape[0] += (f.bands[0] + f.bands[1]) * 0.5;
                shape[1] += (f.bands[6] + f.bands[7] + f.bands[8]) / 3.;
                shape[2] += f.width;
                shape[3] += f
                    .pitch
                    .iter()
                    .enumerate()
                    .map(|(i, x)| x * i as f32 / 11.)
                    .sum::<f32>();
            }
            Motif {
                time,
                end,
                source: if similarity > 0. {
                    source as f64 / HZ
                } else {
                    time
                },
                similarity,
                focus: [0.; 4],
                activity: [0.; 4],
                shape: shape.map(|x| x / samples.len() as f32),
            }
        })
        .collect()
}
