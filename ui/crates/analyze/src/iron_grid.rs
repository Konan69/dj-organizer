use std::f32::consts::TAU;
use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

pub(crate) struct Spectrum {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    buffer: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl Spectrum {
    pub(crate) fn new(size: usize) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(size);
        let scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
        let window = (0..size)
            .map(|n| 0.5 - 0.5 * (TAU * n as f32 / size as f32).cos())
            .collect();
        Self {
            fft,
            window,
            buffer: vec![Complex32::default(); size],
            scratch,
        }
    }

    pub(crate) fn frame(&mut self, samples: &[f32]) -> &[Complex32] {
        for (index, (bin, &window)) in self.buffer.iter_mut().zip(&self.window).enumerate() {
            *bin = Complex32::new(
                samples.get(index).copied().unwrap_or_default() * window,
                0.0,
            );
        }
        self.fft
            .process_with_scratch(&mut self.buffer, &mut self.scratch);
        &self.buffer[..=self.buffer.len() / 2]
    }
}

struct KickOnsets {
    flux: Vec<f64>,
    times: Vec<f64>,
}

fn fast_kick_onset_env(samples: &[f32]) -> KickOnsets {
    const RATE: f64 = 44_100.0;
    const HOP: usize = 64;
    const FFT: usize = 2048;
    let mut spectrum = Spectrum::new(FFT);
    let first_bin = (30.0 * FFT as f64 / RATE).ceil() as usize;
    let last_bin = (180.0 * FFT as f64 / RATE).floor() as usize;
    let mut previous = vec![0.0; last_bin - first_bin + 1];
    let mut flux = Vec::new();
    let mut times = Vec::new();
    let last_start = samples.len().checked_sub(FFT);
    for start in last_start
        .into_iter()
        .flat_map(|last| (0..=last).step_by(HOP))
    {
        let bins = spectrum.frame(&samples[start..start + FFT]);
        let mut onset = 0.0;
        for (bin, last) in bins[first_bin..=last_bin].iter().zip(&mut previous) {
            let magnitude = (200.0 * f64::from(bin.norm()) / FFT as f64).ln_1p();
            onset += (magnitude - *last).max(0.0);
            *last = magnitude;
        }
        if start > 0 {
            flux.push(onset);
            times.push((start + FFT / 2) as f64 / RATE);
        }
    }
    KickOnsets { flux, times }
}

pub(crate) fn median(mut values: Vec<f64>) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let middle = values.len() / 2;
    let even = values.len().is_multiple_of(2);
    let (lower, median, _) = values.select_nth_unstable_by(middle, f64::total_cmp);
    if even {
        let previous = lower.iter().copied().max_by(f64::total_cmp).unwrap();
        Some((previous + *median) * 0.5)
    } else {
        Some(*median)
    }
}

fn line(points: impl Iterator<Item = (f64, f64)>) -> Option<(f64, f64)> {
    let (count, x, y, xx, xy) = points.fold(
        (0.0, 0.0, 0.0, 0.0, 0.0),
        |(n, sx, sy, sxx, sxy), (a, b)| (n + 1.0, sx + a, sy + b, sxx + a * a, sxy + a * b),
    );
    let variance = count * xx - x * x;
    (variance > 0.0).then(|| {
        let slope = (count * xy - x * y) / variance;
        (slope, (y - slope * x) / count)
    })
}

fn estimate_steady_period(beats: &[f64], fallback: f64, fps: f64) -> (f64, f64) {
    let intervals: Vec<_> = beats.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let period = median(intervals.clone()).unwrap_or(fallback);
    if beats.len() < 8 {
        return (period, beats[0]);
    }
    let tolerance = (0.05 * period).max(1.25 / fps);
    let mut longest = (0, 0);
    let mut start = 0;
    for (index, interval) in intervals.into_iter().enumerate() {
        if (interval - period).abs() < tolerance {
            if index + 1 - start > longest.1 - longest.0 {
                longest = (start, index + 1);
            }
        } else {
            start = index + 1;
        }
    }
    let (start, end) = longest;
    if end - start >= 12 {
        let segment = &beats[start..=end];
        if let Some((period, first)) = line(
            segment
                .iter()
                .enumerate()
                .map(|(index, &time)| (index as f64, time)),
        ) {
            return (period, first + period * (segment.len() / 2) as f64);
        }
    }
    (period, beats[beats.len() / 2])
}

fn nearest(sorted: &[f64], time: f64) -> usize {
    let right = sorted
        .partition_point(|&value| value < time)
        .min(sorted.len() - 1);
    if right > 0 && (sorted[right - 1] - time).abs() <= (sorted[right] - time).abs() {
        right - 1
    } else {
        right
    }
}

pub(crate) fn downbeat_phase(
    beats: &[f64],
    candidates: &[f64],
    accents: &[f64],
    fps: f64,
) -> usize {
    let mut scores = [0.0; 4];
    let mut counts = [0; 4];
    for (i, &beat) in beats.iter().enumerate() {
        scores[i % 4] += accents
            .get((beat * fps).round() as usize)
            .copied()
            .or_else(|| accents.last().copied())
            .unwrap_or_default();
        counts[i % 4] += 1;
    }
    for (score, count) in scores.iter_mut().zip(counts) {
        *score /= count.max(1) as f64;
    }
    let total = scores.iter().sum::<f64>() + 1e-9;
    let mut votes = [0; 4];
    for &time in candidates {
        let index = nearest(beats, time);
        if (time - beats[index]).abs() < 0.07 {
            votes[index % 4] += 1;
        }
    }
    let votes_total = votes.iter().sum::<usize>().max(1) as f64;
    let combined = |phase: usize| 0.5 * (scores[phase] / total + votes[phase] as f64 / votes_total);
    (0..4)
        .rev()
        .max_by(|&a, &b| combined(a).total_cmp(&combined(b)))
        .unwrap()
}

pub(crate) fn fit_ironed_grid(
    beats: Vec<f64>,
    d_min: &[f64],
    dact: &[f64],
    fps: f64,
    mono_44k: &[f32],
    duration: f64,
    fallback_period: f64,
) -> (Vec<f64>, Vec<u8>, f64) {
    let (mut period, mut anchor) = estimate_steady_period(&beats, fallback_period, fps);
    if beats.len() >= 16 {
        for _ in 0..5 {
            let inliers: Vec<_> = beats
                .iter()
                .filter_map(|&time| {
                    let rel = (time - anchor) / period;
                    let index = rel.round_ties_even();
                    ((rel - index).abs() < 0.15).then_some((index, time))
                })
                .collect();
            if inliers.len() < 16 {
                break;
            }
            if let Some((slope, intercept)) = line(inliers.into_iter()) {
                period = slope;
                anchor = intercept;
            }
        }

        let residuals: Vec<_> = beats
            .iter()
            .map(|&time| {
                let index = ((time - anchor) / period).round_ties_even();
                (time - (anchor + period * index)).abs()
            })
            .filter(|&residual| residual < 0.04)
            .collect();
        let share = residuals.len() as f64 / beats.len() as f64;
        if residuals.len() >= 16
            && share >= 0.70
            && median(residuals).is_some_and(|mad| mad < 0.015)
        {
            let first = -(anchor / period).floor() as i64;
            let last = ((duration - anchor) / period).ceil() as i64;
            let mut grid: Vec<_> = (first..=last)
                .map(|i| anchor + period * i as f64)
                .filter(|&time| (0.0..duration).contains(&time))
                .collect();
            let kick = fast_kick_onset_env(mono_44k);
            if !kick.flux.is_empty() {
                let mut best = (0.0, -1.0);
                for step in -100..=100 {
                    let shift = f64::from(step) * 0.00025;
                    let score = grid
                        .iter()
                        .map(|&time| {
                            let last = kick.flux.len() - 1;
                            let index = kick
                                .times
                                .partition_point(|&value| value < time + shift)
                                .min(last);
                            (-2..=2)
                                .map(|offset| {
                                    kick.flux[index.saturating_add_signed(offset).min(last)]
                                })
                                .sum::<f64>()
                        })
                        .sum();
                    if score > best.1 {
                        best = (shift, score);
                    }
                }
                for beat in &mut grid {
                    *beat += best.0;
                }
                grid.retain(|&time| (0.0..duration).contains(&time));
            }
            if !grid.is_empty() {
                let phase = downbeat_phase(&grid, d_min, dact, fps);
                let beat_numbers = (0..grid.len())
                    .map(|index| ((index + 4 - phase) % 4 + 1) as u8)
                    .collect();
                return (grid, beat_numbers, 60.0 / period);
            }
        }
    }
    let phase = downbeat_phase(&beats, d_min, dact, fps);
    let mut is_downbeat = vec![false; beats.len()];
    for &down in d_min {
        if let Some((index, &time)) = beats
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (*a - down).abs().total_cmp(&(*b - down).abs()))
            && (time - down).abs() < 0.07
        {
            is_downbeat[index] = true;
        }
    }
    let has_downbeats = is_downbeat.iter().any(|&flag| flag);
    let mut counter = ((4 - phase) % 4) as u8;
    let beat_numbers = (0..beats.len())
        .map(|index| {
            if has_downbeats {
                if is_downbeat[index] {
                    counter = 0;
                }
                let value = (counter % 4) + 1;
                counter = counter.wrapping_add(1);
                value
            } else {
                ((index + 4 - phase) % 4 + 1) as u8
            }
        })
        .collect();
    (beats, beat_numbers, 60.0 / period.max(0.1))
}
