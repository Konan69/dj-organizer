use std::path::Path;
use std::sync::OnceLock;

use dj_backend::analysis::AnalysisBeat;
use ort::{environment::Environment, ep, session::Session, value::Tensor};

use crate::{
    BeatEngine,
    iron_grid::{Spectrum, downbeat_phase, fit_ironed_grid, median},
};

const FPS: f64 = 50.0;
const RATE: usize = 22_050;
const HOP: usize = RATE / FPS as usize;
const FFT: usize = 1024;

struct Candidates {
    beats: Vec<f64>,
    downbeats: Vec<f64>,
    accents: Vec<f64>,
    period: f64,
}

pub(crate) fn analyze(
    mono_22k: &[f32],
    mono_44k: &[f32],
    models_dir: &Path,
    duration: f64,
) -> (Vec<AnalysisBeat>, Option<f64>, BeatEngine) {
    let mut engine = BeatEngine::Dsp;
    let model = models_dir.join("beat_this.onnx");
    let model_beats = model
        .is_file()
        .then(|| inference(mono_22k, &model, duration))
        .flatten();
    let candidates = match model_beats {
        Some(candidates) => {
            engine = BeatEngine::BeatThis;
            candidates
        }
        None => match dsp(mono_22k, duration) {
            Some(candidates) => candidates,
            None => return (Vec::new(), None, engine),
        },
    };
    let (times, beat_numbers, grid_bpm) = fit_ironed_grid(
        candidates.beats,
        &candidates.downbeats,
        &candidates.accents,
        FPS,
        mono_44k,
        duration,
        candidates.period,
    );
    let local_bpms: Vec<_> = times
        .windows(2)
        .map(|pair| 60.0 / (pair[1] - pair[0]))
        .collect();
    let bpm = median(local_bpms.clone()).unwrap_or(grid_bpm);
    let beats = times
        .into_iter()
        .zip(beat_numbers)
        .enumerate()
        .map(|(index, (time, beat))| AnalysisBeat {
            time,
            beat,
            bpm: local_bpms
                .get(index)
                .or_else(|| local_bpms.last())
                .copied()
                .unwrap_or(bpm),
        })
        .collect();
    (beats, Some(bpm), engine)
}

fn dsp(mono: &[f32], duration: f64) -> Option<Candidates> {
    let mut spectrum = Spectrum::new(FFT);
    let mut previous = [0.0; FFT / 2 + 1];
    let mut flux = Vec::new();
    let mut accents = Vec::new();
    let mut padded = vec![0.0; FFT / 2];
    padded.extend_from_slice(mono);
    for start in (0..mono.len()).step_by(HOP) {
        let mut total = 0.0;
        let mut low = 0.0;
        let mut bass = 0.0;
        for (index, (bin, last)) in spectrum
            .frame(&padded[start..])
            .iter()
            .zip(&mut previous)
            .enumerate()
            .skip(2)
        {
            let magnitude = (10.0 * f64::from(bin.norm()) / FFT as f64).ln_1p();
            let change = (magnitude - *last).max(0.0);
            if index <= 9 {
                low += change;
                bass += magnitude;
            }
            total += change;
            *last = magnitude;
        }
        flux.push(low + 0.12 * total);
        accents.push(low + 0.15 * bass);
    }

    let period = tempo_period(&flux)?;
    let radius = (period * 0.22).round() as usize;
    let anchor = flux
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))?
        .0;
    let near_peak = |position: f64| {
        let center = (position.round() as usize).min(flux.len() - 1);
        let start = center.saturating_sub(radius);
        let end = (center + radius).min(flux.len() - 1);
        let peak = (start..=end)
            .max_by(|&a, &b| {
                let weight = |i: usize| {
                    1.0 - 0.5 * ((i as f64 - position).abs() / (radius + 1) as f64).min(1.0)
                };
                (flux[a] * weight(a)).total_cmp(&(flux[b] * weight(b)))
            })
            .unwrap();
        if peak == 0 || peak + 1 == flux.len() || flux[peak] < flux[anchor] * 0.06 {
            return position.max(0.0);
        }
        let [left, middle, right] = [flux[peak - 1], flux[peak], flux[peak + 1]];
        let denominator = left - 2.0 * middle + right;
        let offset = if denominator < 0.0 {
            (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        peak as f64 + offset
    };
    let anchor = anchor as f64;
    let start = anchor - period * (anchor / period).floor();
    let mut beats = Vec::new();
    let mut position = start;
    while position < duration * FPS {
        let peak = near_peak(position);
        if peak < duration * FPS {
            beats.push(peak / FPS);
        }
        position += period + 0.45 * (peak - position);
    }
    if beats.is_empty() {
        return None;
    }
    let accents: Vec<_> = (0..accents.len())
        .map(|i| {
            accents[i.saturating_sub(2)..(i + 3).min(accents.len())]
                .iter()
                .copied()
                .fold(0.0, f64::max)
        })
        .collect();
    let phase = downbeat_phase(&beats, &[], &accents, FPS);
    let downbeats = beats.iter().skip(phase).step_by(4).copied().collect();
    Some(Candidates {
        beats,
        downbeats,
        accents,
        period: period / FPS,
    })
}

fn tempo_period(flux: &[f64]) -> Option<f64> {
    const MIN: usize = 17;
    const MAX: usize = 43;
    if flux.len() < MAX + 1 || flux.iter().copied().fold(0.0, f64::max) < 1e-4 {
        return None;
    }
    let power = flux.iter().map(|onset| onset * onset).sum::<f64>();
    let correlation: Vec<_> = (0..=2 * (MAX + 1))
        .map(|lag| {
            flux.iter()
                .zip(flux.iter().skip(lag))
                .map(|(a, b)| a * b)
                .sum::<f64>()
                / power
        })
        .collect();
    let score = |lag: usize| {
        let bpm = 60.0 * FPS / lag as f64;
        let preference = if (95.0..=155.0).contains(&bpm) {
            1.08
        } else {
            1.0
        };
        (correlation[lag] + 0.35 * correlation[2 * lag]) * preference
    };
    let lag = (MIN..=MAX).max_by(|&a, &b| score(a).total_cmp(&score(b)))?;
    if correlation[lag] < 0.18 {
        return None;
    }
    let [left, middle, right] = [score(lag - 1), score(lag), score(lag + 1)];
    let denominator = left - 2.0 * middle + right;
    let offset = if denominator < 0.0 {
        (0.5 * (left - right) / denominator).clamp(-0.5, 0.5)
    } else {
        0.0
    };
    Some((lag as f64 + offset).clamp(60.0 * FPS / 180.0, 60.0 * FPS / 70.0))
}

fn inference(mono: &[f32], model: &Path, duration: f64) -> Option<Candidates> {
    static ENVIRONMENT: OnceLock<Option<Environment>> = OnceLock::new();
    let library = std::env::var_os("ORT_DYLIB_PATH")
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| {
            format!(
                "{}onnxruntime{}",
                std::env::consts::DLL_PREFIX,
                std::env::consts::DLL_SUFFIX
            )
            .into()
        });
    let config = ort::init_from(library).ok()?;
    let environment = ENVIRONMENT
        .get_or_init(|| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                config.with_telemetry(false).build().ok()
            }))
            .ok()
            .flatten()
        })
        .as_ref()?;
    let providers = [
        ep::CUDA::default().build(),
        ep::DirectML::default().build(),
        ep::CPU::default().build(),
    ];
    let mut mel = None;
    for (index, provider) in providers.into_iter().enumerate() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let builder = Session::builder(environment)
                .ok()?
                .with_execution_providers([provider.error_on_failure()])
                .ok()?;
            let mut builder = if index == 1 {
                builder
                    .with_memory_pattern(false)
                    .ok()?
                    .with_parallel_execution(false)
                    .ok()?
            } else {
                builder
            };
            let mut session = builder.commit_from_file(model).ok()?;
            let mel = mel.get_or_insert_with(|| log_mel(mono));
            predict(&mut session, mel, duration)
        }));
        if let Ok(Some(candidates)) = result {
            return Some(candidates);
        }
    }
    None
}

fn log_mel(mono: &[f32]) -> Vec<f32> {
    let mel = |hz: f64| {
        if hz < 1000.0 {
            hz * 0.015
        } else {
            15.0 + (hz / 1000.0).ln() / (6.4_f64.ln() / 27.0)
        }
    };
    let hz = |mel: f64| {
        if mel < 15.0 {
            mel / 0.015
        } else {
            1000.0 * ((mel - 15.0) * (6.4_f64.ln() / 27.0)).exp()
        }
    };
    let edges: Vec<_> = (0..130)
        .map(|index| hz(mel(30.0) + (mel(11_000.0) - mel(30.0)) * index as f64 / 129.0))
        .collect();
    let filters: Vec<Vec<_>> = edges
        .windows(3)
        .map(|edges| {
            (0..=FFT / 2)
                .filter_map(|index| {
                    let hz = index as f64 * RATE as f64 / FFT as f64;
                    let weight = ((hz - edges[0]) / (edges[1] - edges[0]))
                        .min((edges[2] - hz) / (edges[2] - edges[1]));
                    (weight > 0.0).then_some((index, weight as f32))
                })
                .collect()
        })
        .collect();
    let mut spectrum = Spectrum::new(FFT);
    let mut magnitudes = [0.0; FFT / 2 + 1];
    let mut padded = Vec::with_capacity(mono.len() + FFT);
    let last = mono.len() - 1;
    padded.extend((1..=FFT / 2).rev().map(|i| mono[i.min(last)]));
    padded.extend_from_slice(mono);
    padded.extend((1..=FFT / 2).map(|i| mono[last.saturating_sub(i)]));
    let mut output = Vec::with_capacity((mono.len() / HOP + 1) * 128);
    for start in (0..=mono.len()).step_by(HOP) {
        for (value, bin) in magnitudes
            .iter_mut()
            .zip(spectrum.frame(&padded[start..start + FFT]))
        {
            *value = bin.norm() * (1000.0 / 32.0);
        }
        output.extend(filters.iter().map(|filter| {
            filter
                .iter()
                .map(|&(index, weight)| magnitudes[index] * weight)
                .sum::<f32>()
                .ln_1p()
        }));
    }
    output
}

fn predict(session: &mut Session, mel: &[f32], duration: f64) -> Option<Candidates> {
    const BANDS: usize = 128;
    const BORDER: usize = 6;
    let [input] = session.inputs() else {
        return None;
    };
    let &[batch, frames, bands] = &input.dtype().tensor_shape()?[..] else {
        return None;
    };
    if (batch != 1 && batch != -1) || (bands != BANDS as i64 && bands != -1) {
        return None;
    }
    let window = if frames == -1 {
        1500
    } else {
        usize::try_from(frames).ok()?
    };
    let stride = window.checked_sub(2 * BORDER).filter(|&size| size > 0)?;
    let count = mel.len() / BANDS;
    let mut beat_logits = Vec::with_capacity(count);
    let mut downbeat_logits = Vec::with_capacity(count);
    for start in (0..count).step_by(stride) {
        let first = start.min(count.saturating_sub(stride));
        let left = first.saturating_sub(BORDER);
        let padding = BORDER.saturating_sub(first);
        let end = (first + stride + BORDER).min(count);
        let mut data = vec![0.0; window * BANDS];
        data[padding * BANDS..(padding + end - left) * BANDS]
            .copy_from_slice(&mel[left * BANDS..end * BANDS]);
        let tensor = Tensor::from_array(([1, window, BANDS], data)).ok()?;
        let result = session.run(ort::inputs![tensor]).ok()?;
        let (_, beats) = result
            .get("beat")
            .or_else(|| result.get("beat_logits"))?
            .try_extract_tensor::<f32>()
            .ok()?;
        let (_, downbeats) = result
            .get("downbeat")
            .or_else(|| result.get("downbeat_logits"))?
            .try_extract_tensor::<f32>()
            .ok()?;
        let from = BORDER + start - first;
        let to = from + stride.min(count - start);
        beat_logits.extend_from_slice(beats.get(from..to)?);
        downbeat_logits.extend_from_slice(downbeats.get(from..to)?);
    }
    let beats = pick_logits(&beat_logits, duration);
    let downbeats = pick_logits(&downbeat_logits, duration);
    let period = median(beats.windows(2).map(|pair| pair[1] - pair[0]).collect())?;
    if !(60.0 / 215.0..=60.0 / 55.0).contains(&period) {
        return None;
    }
    let accents = downbeat_logits
        .into_iter()
        .map(|logit| 1.0 / (1.0 + (-f64::from(logit)).exp()))
        .collect();
    Some(Candidates {
        beats,
        downbeats,
        accents,
        period,
    })
}

fn pick_logits(logits: &[f32], duration: f64) -> Vec<f64> {
    let mut peaks = Vec::new();
    let mut last = None;
    for (index, &logit) in logits.iter().enumerate() {
        let time = index as f64 / FPS;
        if time >= duration {
            break;
        }
        let start = index.saturating_sub(3);
        let end = (index + 4).min(logits.len());
        if logit > 0.0
            && logits[start..end].iter().all(|&neighbor| neighbor <= logit)
            && last.is_none_or(|previous| index - previous > 3)
        {
            peaks.push(time);
            last = Some(index);
        }
    }
    peaks
}
