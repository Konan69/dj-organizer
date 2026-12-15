//! Pure-Rust ONNX 4-Stem Neural Mix (`neuralmix_dj_4stem_fp16.onnx`, 94 MiB).
//!
//! Separates 44.1 kHz stereo audio into 4 unity-gain DJ stems:
//!   `[0] bass`, `[1] drums`, `[2] harmonic (other/synths/guitar/piano)`, `[3] vocals`
//! Exact parity with Mini-BS-RoFormer-V2.5 ONNX contract:
//!   - `CHUNK = 44100 * 8 = 352,800` samples, `HOP = 512`, `FRAMES = 690`
//!   - Input `stft`: `[1, 690, 2049 * 4]` (4096-FFT stereo real/imag)
//!   - Output `mask`: `[1, 4, 690, 1025, 2, 2]` (2048-FFT complex stereo mask per stem)

use std::f32::consts::TAU;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use ort::value::Tensor;
use rustfft::{FftPlanner, num_complex::Complex32};

use crate::decode;
use crate::ort_env::load_cached_session;

pub const STEM_SR: u32 = 44_100;
const CHUNK: usize = 44_100 * 8; // 352,800 samples
const HOP: usize = 512;
const FRAMES: usize = CHUNK / HOP + 1; // 690
const MODEL_FFT: usize = 4096;
const MASK_FFT: usize = 2048;
const MODEL_BINS: usize = MODEL_FFT / 2 + 1; // 2049
const MASK_BINS: usize = MASK_FFT / 2 + 1;   // 1025
pub const NUM_STEMS: usize = 4;

pub const STEM_NAMES: [&str; NUM_STEMS] = ["bass", "drums", "harmonic", "vocals"];

/// Separated stereo 44.1 kHz stems (`[L, R]` interleaved pairs per stem).
#[derive(Debug, Clone)]
pub struct SeparatedStems {
    pub sample_rate: u32,
    pub bass: Vec<[f32; 2]>,
    pub drums: Vec<[f32; 2]>,
    pub harmonic: Vec<[f32; 2]>,
    pub vocals: Vec<[f32; 2]>,
}

fn hann_window(n: usize) -> Vec<f32> {
    (0..n)
        .map(|k| 0.5 - 0.5 * (TAU * k as f32 / n as f32).cos())
        .collect()
}

fn reflect_pad_chunk(x: &[f32], pad: usize) -> Vec<f32> {
    let n = x.len();
    let mut out = Vec::with_capacity(n + 2 * pad);
    if n < 2 {
        out.resize(n + 2 * pad, 0.0);
        return out;
    }
    let last = n - 1;
    for i in (1..=pad).rev() {
        out.push(x[i.min(last)]);
    }
    out.extend_from_slice(x);
    for i in 1..=pad {
        out.push(x[last.saturating_sub(i)]);
    }
    out
}

/// Forward real-input STFT returning `[FRAMES * n_bins]` Complex32.
fn stft_channel(
    samples: &[f32],
    n_fft: usize,
    win: &[f32],
    fft: &dyn rustfft::Fft<f32>,
    buf: &mut [Complex32],
    scratch: &mut [Complex32],
) -> Vec<Complex32> {
    let n_bins = n_fft / 2 + 1;
    let padded = reflect_pad_chunk(samples, n_fft / 2);
    let mut spec = vec![Complex32::default(); FRAMES * n_bins];
    for f in 0..FRAMES {
        let start = f * HOP;
        let sl = &padded[start..start + n_fft];
        for ((b, &s), &w) in buf.iter_mut().zip(sl).zip(win) {
            *b = Complex32::new(s * w, 0.0);
        }
        fft.process_with_scratch(buf, scratch);
        spec[f * n_bins..(f + 1) * n_bins].copy_from_slice(&buf[..n_bins]);
    }
    spec
}

/// Centered overlap-add iSTFT matching `torch.istft(..., center=True, length=CHUNK)`.
fn istft_channel(
    spec: &[Complex32],
    n_fft: usize,
    win: &[f32],
    ifft: &dyn rustfft::Fft<f32>,
    buf: &mut [Complex32],
    scratch: &mut [Complex32],
) -> Vec<f32> {
    let n_bins = n_fft / 2 + 1;
    let pad = n_fft / 2;
    let total = CHUNK + 2 * pad;
    let mut acc = vec![0.0_f32; total];
    let mut w_acc = vec![0.0_f32; total];
    let inv_n = 1.0_f32 / n_fft as f32;

    for f in 0..FRAMES {
        let row = &spec[f * n_bins..(f + 1) * n_bins];
        buf[..n_bins].copy_from_slice(row);
        // Hermitian mirror for real iFFT
        for k in 1..(n_fft / 2) {
            buf[n_fft - k] = row[k].conj();
        }
        ifft.process_with_scratch(buf, scratch);
        let start = f * HOP;
        for j in 0..n_fft {
            let w = win[j];
            acc[start + j] += buf[j].re * inv_n * w;
            w_acc[start + j] += w * w;
        }
    }
    let mut out = vec![0.0_f32; CHUNK];
    for i in 0..CHUNK {
        let d = w_acc[pad + i];
        out[i] = if d > 1e-8 { acc[pad + i] / d } else { 0.0 };
    }
    out
}

/// Separate interleaved stereo PCM (`[L0, R0, L1, R1, ...]`) at `sample_rate` into 4 DJ stems.
/// `overlap_ratio`: `0.25` (fastest, 53x RT, 27.0 dB recon SNR) or `0.50` (max quality, 27.2 dB recon SNR).
pub fn separate_stereo_pcm(
    stereo_interleaved: &[f32],
    sample_rate: u32,
    models_dir: &Path,
    overlap_ratio: f32,
) -> Result<SeparatedStems> {
    let model_path = models_dir.join("neuralmix_dj_4stem_fp16.onnx");
    let session_arc = load_cached_session(&model_path)
        .with_context(|| format!("failed to load NeuralMix ONNX at {}", model_path.display()))?;

    // Deinterleave & resample to 44.1 kHz if needed
    let n_in = stereo_interleaved.len() / 2;
    ensure!(n_in > 0, "empty stereo audio");
    let mut left_raw = Vec::with_capacity(n_in);
    let mut right_raw = Vec::with_capacity(n_in);
    for pair in stereo_interleaved.chunks_exact(2) {
        left_raw.push(pair[0]);
        right_raw.push(pair[1]);
    }
    let left = decode::resample(&left_raw, sample_rate, STEM_SR);
    let right = decode::resample(&right_raw, sample_rate, STEM_SR);
    let length = left.len().min(right.len());

    let mut planner = FftPlanner::<f32>::new();
    let fft_m = planner.plan_fft_forward(MODEL_FFT);
    let fft_o = planner.plan_fft_forward(MASK_FFT);
    let ifft_o = planner.plan_fft_inverse(MASK_FFT);

    let win_m = hann_window(MODEL_FFT);
    let win_o = hann_window(MASK_FFT);
    let mut buf_m = vec![Complex32::default(); MODEL_FFT];
    let mut scr_m = vec![Complex32::default(); fft_m.get_inplace_scratch_len()];
    let mut buf_o = vec![Complex32::default(); MASK_FFT];
    let mut scr_o = vec![Complex32::default(); fft_o.get_inplace_scratch_len()];
    let mut scr_i = vec![Complex32::default(); ifft_o.get_inplace_scratch_len()];

    let step = ((CHUNK as f32) * (1.0 - overlap_ratio.clamp(0.0, 0.75))).round() as usize;
    let step = step.max(HOP);
    let fade = CHUNK / 10;
    let mut ola_win = vec![1.0_f32; CHUNK];
    for i in 0..fade {
        let r = i as f32 / fade as f32;
        ola_win[i] = r;
        ola_win[CHUNK - 1 - i] = r;
    }

    let mut weights = vec![0.0_f32; length];
    let mut stem_l = vec![vec![0.0_f32; length]; NUM_STEMS];
    let mut stem_r = vec![vec![0.0_f32; length]; NUM_STEMS];
    let mut chunk_l = vec![0.0_f32; CHUNK];
    let mut chunk_r = vec![0.0_f32; CHUNK];
    let mut model_in = vec![0.0_f32; FRAMES * MODEL_BINS * 4];
    let mut masked_spec = vec![Complex32::default(); FRAMES * MASK_BINS];

    let mut start = 0usize;
    loop {
        let end = (start + CHUNK).min(length);
        let valid = end - start;
        chunk_l[..valid].copy_from_slice(&left[start..end]);
        chunk_l[valid..].fill(0.0);
        chunk_r[..valid].copy_from_slice(&right[start..end]);
        chunk_r[valid..].fill(0.0);

        let sp_ml = stft_channel(&chunk_l, MODEL_FFT, &win_m, fft_m.as_ref(), &mut buf_m, &mut scr_m);
        let sp_mr = stft_channel(&chunk_r, MODEL_FFT, &win_m, fft_m.as_ref(), &mut buf_m, &mut scr_m);

        // Pack [1, FRAMES, MODEL_BINS * 4]: matching permute(2, 1, 0, 3) -> (frame, bin, ch, re/im)
        for f in 0..FRAMES {
            let row_off = f * MODEL_BINS * 4;
            let sp_off = f * MODEL_BINS;
            for b in 0..MODEL_BINS {
                let cl = sp_ml[sp_off + b];
                let cr = sp_mr[sp_off + b];
                let o = row_off + b * 4;
                model_in[o] = cl.re;
                model_in[o + 1] = cl.im;
                model_in[o + 2] = cr.re;
                model_in[o + 3] = cr.im;
            }
        }

        let mask_data: Vec<f32> = {
            let mut session = session_arc.lock().unwrap();
            let input_tensor = Tensor::from_array(([1usize, FRAMES, MODEL_BINS * 4], model_in.clone()))
                .context("build NeuralMix input tensor")?;
            let outputs = session
                .run(ort::inputs!["stft" => input_tensor])
                .context("run NeuralMix ONNX")?;
            let (_, slice) = outputs["mask"]
                .try_extract_tensor::<f32>()
                .context("extract NeuralMix mask tensor")?;
            slice.to_vec()
        };

        let sp_ol = stft_channel(&chunk_l, MASK_FFT, &win_o, fft_o.as_ref(), &mut buf_o, &mut scr_o);
        let sp_or = stft_channel(&chunk_r, MASK_FFT, &win_o, fft_o.as_ref(), &mut buf_o, &mut scr_o);

        // mask layout: [1, 4, FRAMES, MASK_BINS, 2(ch), 2(re/im)]
        let stem_stride = FRAMES * MASK_BINS * 4;
        for s in 0..NUM_STEMS {
            let s_base = s * stem_stride;
            for (ch_idx, (src_sp, dst_buf)) in [(&sp_ol, &mut stem_l[s]), (&sp_or, &mut stem_r[s])]
                .into_iter()
                .enumerate()
            {
                for f in 0..FRAMES {
                    let sp_off = f * MASK_BINS;
                    let m_f = s_base + f * MASK_BINS * 4;
                    for b in 0..MASK_BINS {
                        let mo = m_f + b * 4 + ch_idx * 2;
                        let m = Complex32::new(mask_data[mo], mask_data[mo + 1]);
                        masked_spec[sp_off + b] = src_sp[sp_off + b] * m;
                    }
                }
                let wav = istft_channel(&masked_spec, MASK_FFT, &win_o, ifft_o.as_ref(), &mut buf_o, &mut scr_i);
                for i in 0..valid {
                    dst_buf[start + i] += wav[i] * ola_win[i];
                }
            }
        }
        for i in 0..valid {
            weights[start + i] += ola_win[i];
        }
        if end >= length {
            break;
        }
        start += step;
    }

    let finish = |l: Vec<f32>, r: Vec<f32>| -> Vec<[f32; 2]> {
        l.into_iter()
            .zip(r)
            .zip(&weights)
            .map(|((lv, rv), &w)| {
                let d = w.max(1e-8);
                [lv / d, rv / d]
            })
            .collect()
    };

    let mut it_l = stem_l.into_iter();
    let mut it_r = stem_r.into_iter();
    Ok(SeparatedStems {
        sample_rate: STEM_SR,
        bass: finish(it_l.next().unwrap(), it_r.next().unwrap()),
        drums: finish(it_l.next().unwrap(), it_r.next().unwrap()),
        harmonic: finish(it_l.next().unwrap(), it_r.next().unwrap()),
        vocals: finish(it_l.next().unwrap(), it_r.next().unwrap()),
    })
}

pub fn separate_file(path: &Path, models_dir: &Path, overlap_ratio: f32) -> Result<SeparatedStems> {
    let pcm = decode::decode(path).with_context(|| format!("decode {}", path.display()))?;
    separate_stereo_pcm(&pcm.stereo, pcm.rate, models_dir, overlap_ratio)
}
