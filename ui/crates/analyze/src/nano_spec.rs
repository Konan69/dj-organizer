//! Exact Rust-parity Dual-Resolution Log-Semitone Spectrogram (50.0 Hz) for TrackBrain-Nano.
//!
//! Bit-for-bit equivalent of `nano_features.py`:
//!   - Sample rate: 24,000 Hz mono (RMS-normalized to 0.10)
//!   - Frame rate:  50.0 Hz exact (`hop = 480`)
//!   - Channel 0:   `n_fft = 1024` (42.7 ms transient view)
//!   - Channel 1:   `n_fft = 4096` (170.7 ms harmonic view)
//!   - Frequency:   96 log bins (84 exact semitones C1..B7 + 12 high-freq air bins 4.2..11.2 kHz)
//!   - Output:      flat `[2, 96, T_50]` float32 (`T_50` padded to a multiple of 8 for 6.25 Hz alignment)

use std::f32::consts::TAU;
use std::sync::OnceLock;

use rustfft::{FftPlanner, num_complex::Complex32};

pub(crate) const NANO_SR: u32 = 24_000;
pub(crate) const NANO_HOP: usize = 480;
pub(crate) const NANO_FPS: f64 = 50.0;
pub(crate) const NANO_STRIDE_6HZ: usize = 8;
pub(crate) const NANO_FPS_6HZ: f64 = 6.25;
pub(crate) const N_FFT_FAST: usize = 1024;
pub(crate) const N_FFT_HARM: usize = 4096;
pub(crate) const N_SEMITONES: usize = 84;
pub(crate) const N_HIGH_BINS: usize = 12;
pub(crate) const N_FREQ: usize = N_SEMITONES + N_HIGH_BINS; // 96

pub(crate) struct NanoSpec {
    /// Flattened `[2, 96, t50]` tensor ready for ONNX `spec` input `[1, 2, 96, t50]`.
    pub data: Vec<f32>,
    pub t50: usize,
    pub t6: usize,
    pub raw_rms_db: f32,
    /// Pure-DSP A4 reference tuning estimate in Hz (427..450 Hz) + cents offset from 440 Hz.
    pub a4_hz: f32,
    pub cents_offset: i32,
}

fn log_freq_centers() -> [f64; N_FREQ] {
    let mut centers = [0.0_f64; N_FREQ];
    for (k, c) in centers.iter_mut().take(N_SEMITONES).enumerate() {
        let midi = 24.0 + k as f64;
        *c = 440.0 * 2.0_f64.powf((midi - 69.0) / 12.0);
    }
    let hi_start = 440.0 * 2.0_f64.powf((108.0 - 69.0) / 12.0);
    let hi_end = 11_200.0_f64;
    let ratio = (hi_end / hi_start).powf(1.0 / (N_HIGH_BINS - 1) as f64);
    for j in 0..N_HIGH_BINS {
        centers[N_SEMITONES + j] = hi_start * ratio.powi(j as i32);
    }
    centers
}

/// Sparse triangular filterbank: for each of the 96 bands, `(fft_bin, weight)` pairs.
type SparseFilterbank = Vec<Vec<(usize, f32)>>;

fn build_sparse_filterbank(n_fft: usize) -> SparseFilterbank {
    let centers = log_freq_centers();
    let lo_edge = centers[0] / 2.0_f64.powf(1.0 / 12.0);
    let hi_edge = (f64::from(NANO_SR) / 2.0).min(centers[N_FREQ - 1] * (centers[N_FREQ - 1] / centers[N_FREQ - 2]));
    let mut edges = Vec::with_capacity(N_FREQ + 2);
    edges.push(lo_edge);
    edges.extend_from_slice(&centers);
    edges.push(hi_edge);

    let n_bins = n_fft / 2 + 1;
    let df = f64::from(NANO_SR) / n_fft as f64;

    let mut fb = Vec::with_capacity(N_FREQ);
    for i in 0..N_FREQ {
        let (f_l, f_c, f_r) = (edges[i], edges[i + 1], edges[i + 2]);
        let w_l = (f_c - f_l).max(1.15 * df);
        let w_r = (f_r - f_c).max(1.15 * df);
        let mut row = Vec::new();
        let mut sum = 0.0_f64;
        for b in 0..n_bins {
            let hz = b as f64 * df;
            let left = (hz - (f_c - w_l)) / w_l;
            let right = ((f_c + w_r) - hz) / w_r;
            let tri = left.min(right).max(0.0);
            if tri > 0.0 {
                row.push((b, tri));
                sum += tri;
            }
        }
        let sparse: Vec<(usize, f32)> = if sum > 0.0 {
            row.into_iter().map(|(b, w)| (b, (w / sum) as f32)).collect()
        } else {
            Vec::new()
        };
        fb.push(sparse);
    }
    fb
}

fn fb_fast() -> &'static SparseFilterbank {
    static FB: OnceLock<SparseFilterbank> = OnceLock::new();
    FB.get_or_init(|| build_sparse_filterbank(N_FFT_FAST))
}

fn fb_harm() -> &'static SparseFilterbank {
    static FB: OnceLock<SparseFilterbank> = OnceLock::new();
    FB.get_or_init(|| build_sparse_filterbank(N_FFT_HARM))
}

fn reflect_pad(samples: &[f32], pad: usize) -> Vec<f32> {
    let n = samples.len();
    let mut padded = Vec::with_capacity(n + 2 * pad);
    if n < 2 {
        padded.resize(n + 2 * pad, 0.0);
        return padded;
    }
    let last = n - 1;
    for i in (1..=pad).rev() {
        // Exact numpy reflect indexing for arbitrary pad length
        let idx = reflect_index(i, last);
        padded.push(samples[idx]);
    }
    padded.extend_from_slice(samples);
    for i in 1..=pad {
        let idx = last - reflect_index(i, last);
        padded.push(samples[idx]);
    }
    padded
}

#[inline]
fn reflect_index(i: usize, last: usize) -> usize {
    if last == 0 {
        return 0;
    }
    let period = 2 * last;
    let m = i % period;
    if m <= last { m } else { period - m }
}

fn stft_band_log(
    samples: &[f32],
    n_fft: usize,
    fb: &SparseFilterbank,
    collect_tuning_acc: Option<&mut Vec<f64>>,
) -> (Vec<f32>, usize) {
    let pad = n_fft / 2;
    let padded = reflect_pad(samples, pad);
    let n_frames = 1 + padded.len().saturating_sub(n_fft) / NANO_HOP;
    let n_bins = n_fft / 2 + 1;
    let scale = 1.0_f32 / n_fft as f32;

    let mut planner = FftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(n_fft);
    let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let mut buf = vec![Complex32::default(); n_fft];
    let win: Vec<f32> = (0..n_fft)
        .map(|k| 0.5 - 0.5 * (TAU * k as f32 / n_fft as f32).cos())
        .collect();
    let mut power = vec![0.0_f32; n_bins];
    // Store channel-first `[N_FREQ, n_frames]` directly
    let mut out = vec![0.0_f32; N_FREQ * n_frames];

    let mut tuning_acc = collect_tuning_acc;
    for frame in 0..n_frames {
        let start = frame * NANO_HOP;
        let slice = &padded[start..start + n_fft];
        for ((slot, &x), &w) in buf.iter_mut().zip(slice).zip(&win) {
            *slot = Complex32::new(x * w, 0.0);
        }
        fft.process_with_scratch(&mut buf, &mut scratch);
        for (p, c) in power.iter_mut().zip(&buf[..n_bins]) {
            *p = (c.re * c.re + c.im * c.im) * scale;
        }
        if let Some(acc) = tuning_acc.as_deref_mut()
            && frame % 4 == 0
        {
            for (a, &p) in acc.iter_mut().zip(&power) {
                *a += f64::from(p);
            }
        }
        for (band, taps) in fb.iter().enumerate() {
            let mut e = 0.0_f32;
            for &(bin, w) in taps {
                e += power[bin] * w;
            }
            out[band * n_frames + frame] = (1000.0 * e).ln_1p();
        }
    }
    (out, n_frames)
}

/// Pure-DSP A4 reference tuning estimator (427..453 Hz, <1 cent precision)
/// via parabolic sub-bin interpolation on local spectral peaks of the 4096-FFT mean power.
fn estimate_a4_tuning(mean_power_4096: &[f64]) -> (f32, i32) {
    let df = f64::from(NANO_SR) / N_FFT_HARM as f64;
    let b_lo = ((130.0 / df).floor() as usize).max(2); // ~C3
    let b_hi = ((2200.0 / df).ceil() as usize).min(mean_power_4096.len().saturating_sub(3));
    if b_lo >= b_hi {
        return (440.0, 0);
    }

    // Histogram of cent offsets in [-50, +49] with Gaussian smoothing
    let mut hist = [0.0_f64; 100];
    let mut total_w = 0.0_f64;
    for b in b_lo..=b_hi {
        let m = mean_power_4096[b];
        if m <= 1e-12 || m < mean_power_4096[b - 1] || m < mean_power_4096[b + 1] {
            continue;
        }
        let bg = 0.5 * (mean_power_4096[b - 2] + mean_power_4096[b + 2]) + 1e-12;
        if m <= bg * 1.35 {
            continue;
        }
        let l = (mean_power_4096[b - 1] + 1e-12).ln();
        let c = (m + 1e-12).ln();
        let r = (mean_power_4096[b + 1] + 1e-12).ln();
        let denom = l - 2.0 * c + r;
        let delta = if denom < -1e-9 {
            (0.5 * (l - r) / denom).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let hz = (b as f64 + delta) * df;
        let midi_f = 69.0 + 12.0 * (hz / 440.0).log2();
        let cents_off = (midi_f - midi_f.round()) * 100.0; // [-50, +50]
        let w = (m / bg).ln_1p();
        total_w += w;
        for (idx, bin) in hist.iter_mut().enumerate() {
            let c_bin = idx as f64 - 50.0;
            let mut d = (cents_off - c_bin).abs();
            if d > 50.0 {
                d = 100.0 - d;
            }
            *bin += w * (-0.5 * (d / 4.0).powi(2)).exp();
        }
    }
    if total_w <= 1e-6 {
        return (440.0, 0);
    }
    let best_idx = hist
        .iter()
        .enumerate()
        .max_by(|(_, a), (_, b)| a.total_cmp(b))
        .map_or(50, |(i, _)| i);
    let best_cents = best_idx as i32 - 50;
    let a4_hz = (440.0 * 2.0_f64.powf(f64::from(best_cents) / 1200.0)) as f32;
    (a4_hz, best_cents)
}

pub(crate) fn compute_nano_spec(mono_24k: &[f32]) -> NanoSpec {
    let mean_sq = if mono_24k.is_empty() {
        1e-12_f64
    } else {
        mono_24k.iter().map(|&x| f64::from(x) * f64::from(x)).sum::<f64>() / mono_24k.len() as f64
    };
    let rms = (mean_sq + 1e-12).sqrt();
    let raw_rms_db = (20.0 * rms.max(1e-6).log10()) as f32;
    let gain = (0.10 / rms.max(1e-4)) as f32;
    let norm: Vec<f32> = mono_24k.iter().map(|&x| x * gain).collect();

    let (ch0, t0) = stft_band_log(&norm, N_FFT_FAST, fb_fast(), None);
    let mut tuning_acc = vec![0.0_f64; N_FFT_HARM / 2 + 1];
    let (ch1, t1) = stft_band_log(&norm, N_FFT_HARM, fb_harm(), Some(&mut tuning_acc));
    let (a4_hz, cents_offset) = estimate_a4_tuning(&tuning_acc);

    let t_raw = t0.min(t1).max(1);
    let rem = t_raw % NANO_STRIDE_6HZ;
    let t50 = if rem == 0 {
        t_raw
    } else {
        t_raw + (NANO_STRIDE_6HZ - rem)
    };
    let mut data = vec![0.0_f32; 2 * N_FREQ * t50];

    for (ch_idx, (src, src_t)) in [(&ch0, t0), (&ch1, t1)].into_iter().enumerate() {
        let ch_off = ch_idx * N_FREQ * t50;
        for band in 0..N_FREQ {
            let dst_row = &mut data[ch_off + band * t50..ch_off + (band + 1) * t50];
            let src_row = &src[band * src_t..band * src_t + t_raw];
            dst_row[..t_raw].copy_from_slice(src_row);
            let edge = src_row[t_raw - 1];
            dst_row[t_raw..].fill(edge);
        }
    }

    NanoSpec {
        data,
        t50,
        t6: t50 / NANO_STRIDE_6HZ,
        raw_rms_db,
        a4_hz,
        cents_offset,
    }
}
