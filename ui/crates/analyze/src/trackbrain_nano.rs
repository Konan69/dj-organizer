//! Pure-Rust ONNX TrackBrain-Nano v3: Unified 8-task DJ Audio Analysis (~19 MiB FP16 ONNX).
//!
//! Runs ONE single ONNX forward pass (~25 ms GPU / ~200 ms CPU per 3-minute song) producing:
//!   1. 50 Hz Beats & Bar-1 Downbeats -> parabolic sub-frame Beatgrid v3 (straight-first + kick snap + phase DP)
//!   2. 6.25 Hz 14-Class Open-Format + EDM Phrases (`Intro..Trim`) + 8 Magic Cues
//!   3. Primary Key + Runner-Up Second Key + Regional Key Changes + Pure-DSP A4 Tuning + 1-Click Key Match
//!   4. 6.25 Hz (160 ms) Studio Vocal & Kick Activity Curves + Vocal-Safe Automix Mix-In / Mix-Out
//!   5. DaJent Calibrated 1-10 Dancefloor Energy + 7 Bipolar Vibe Axes + Vibe Chips
//!   6. Asymmetric 256-d Mix-Out (Outro) & Mix-In (Intro) Track Match Embeddings

use std::path::Path;

use anyhow::{Context, Result};
use backend::analysis::{
    AnalysisBeat, AnalysisPhrase, KeySegment, Loudness, MagicCue, TrackBrainMeta, VibeAxes,
};
use ort::value::Tensor;

use crate::iron_grid::{fit_ironed_grid, median};
use crate::nano_spec::{N_FREQ, NANO_FPS, NANO_FPS_6HZ, compute_nano_spec};
use crate::ort_env::load_cached_session;

pub const CLASSES_14: [&str; 14] = [
    "Intro",
    "Outro",
    "Buildup",
    "Drop",
    "Groove",
    "Breakdown",
    "Pre-Chorus",
    "Post-Chorus",
    "Chorus",
    "Verse",
    "Bridge",
    "Break",
    "Instrumental",
    "Trim",
];

/// Canonical 24 keys (`0..11 = C..B major`, `12..23 = C..B minor`) mapped to Camelot codes.
pub const CANON_KEYS_24: [(&str, &str); 24] = [
    ("C major", "8B"),
    ("C# major", "3B"),
    ("D major", "10B"),
    ("D# major", "5B"),
    ("E major", "12B"),
    ("F major", "7B"),
    ("F# major", "2B"),
    ("G major", "9B"),
    ("G# major", "4B"),
    ("A major", "11B"),
    ("A# major", "6B"),
    ("B major", "1B"),
    ("C minor", "5A"),
    ("C# minor", "12A"),
    ("D minor", "7A"),
    ("D# minor", "2A"),
    ("E minor", "9A"),
    ("F minor", "4A"),
    ("F# minor", "11A"),
    ("G minor", "6A"),
    ("G# minor", "1A"),
    ("A minor", "8A"),
    ("A# minor", "3A"),
    ("B minor", "10A"),
];

pub struct NanoAnalysisOutput {
    pub beats: Vec<AnalysisBeat>,
    pub bpm: Option<f64>,
    pub phrases: Vec<AnalysisPhrase>,
    pub keys: Vec<KeySegment>,
    pub meta: TrackBrainMeta,
}

#[inline]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

fn softmax(logits: &[f32]) -> Vec<f32> {
    let max = logits.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let mut exps: Vec<f32> = logits.iter().map(|&v| (v - max).exp()).collect();
    let sum: f32 = exps.iter().sum::<f32>().max(1e-12);
    for v in &mut exps {
        *v /= sum;
    }
    exps
}

/// Parabolic sub-frame peak picker on 50 Hz probabilities (eliminates 20 ms BPM quantization!).
fn pick_subframe_peaks(probs: &[f32], fps: f64, min_dist: usize, thresh: f32) -> Vec<f64> {
    let n = probs.len();
    if n < 3 {
        return Vec::new();
    }
    let mut cands: Vec<(f32, usize)> = Vec::new();
    for i in 1..(n - 1) {
        let v = probs[i];
        if v >= thresh && v >= probs[i - 1] && v >= probs[i + 1] {
            cands.push((v, i));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut kept: Vec<usize> = Vec::new();
    for &(_, idx) in &cands {
        if kept.iter().all(|&k| k.abs_diff(idx) >= min_dist) {
            kept.push(idx);
        }
    }
    kept.sort_unstable();
    kept.into_iter()
        .map(|i| {
            let y0 = f64::from(probs[i - 1]);
            let y1 = f64::from(probs[i]);
            let y2 = f64::from(probs[i + 1]);
            let denom = y0 - 2.0 * y1 + y2;
            let delta = if denom.abs() > 1e-9 {
                (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            (i as f64 + delta) / fps
        })
        .collect()
}

fn decode_phrases_14(
    bnd_probs: &[f32],
    sec_logits: &[f32], // flat [t6 * 14]
    t6: usize,
    duration: f64,
) -> Vec<AnalysisPhrase> {
    if t6 < 4 {
        return Vec::new();
    }
    let min_dist = (3.8 * NANO_FPS_6HZ).round() as usize;
    let mut cands: Vec<(f32, usize)> = Vec::new();
    for i in (min_dist / 2)..t6.saturating_sub(min_dist / 2) {
        let lo = i.saturating_sub(4);
        let hi = (i + 5).min(t6);
        let v = bnd_probs[i];
        let is_max = bnd_probs[lo..hi].iter().all(|&x| v >= x);
        if v >= 0.25 && is_max {
            cands.push((v, i));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut peaks: Vec<usize> = Vec::new();
    for &(_, idx) in &cands {
        if peaks.iter().all(|&k| k.abs_diff(idx) >= min_dist) {
            peaks.push(idx);
        }
    }
    peaks.sort_unstable();

    let mut cuts = Vec::with_capacity(peaks.len() + 2);
    cuts.push(0usize);
    cuts.extend(peaks);
    cuts.push(t6);

    let mut phrases = Vec::new();
    for pair in cuts.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b <= a {
            continue;
        }
        let mut avg = [0.0_f32; 14];
        for f in a..b {
            let p = softmax(&sec_logits[f * 14..(f + 1) * 14]);
            for c in 0..14 {
                avg[c] += p[c];
            }
        }
        let best_c = (0..14)
            .max_by(|&x, &y| avg[x].total_cmp(&avg[y]))
            .unwrap_or(0);
        let start = if a == 0 { 0.0 } else { a as f64 / NANO_FPS_6HZ };
        let end = if b == t6 {
            duration
        } else {
            (b as f64 / NANO_FPS_6HZ).min(duration)
        };
        if end > start + 0.2 {
            // Map 14-class index to phrase kind/mood for Headroom UI color rendering
            let mood = match best_c {
                3 | 8 => 2,      // Drop / Chorus = High
                2 | 4 | 6 | 7 => 1, // Buildup / Groove / Pre-Post Chorus = Mid
                _ => 0,          // Intro / Outro / Breakdown / Verse / Bridge = Low
            };
            phrases.push(AnalysisPhrase {
                start,
                end,
                label: CLASSES_14[best_c].to_owned(),
                kind: best_c as u16,
                mood,
            });
        }
    }
    phrases
}

fn build_magic_cues(phrases: &[AnalysisPhrase], beats: &[AnalysisBeat]) -> Vec<MagicCue> {
    let snap = |t: f64| -> f64 {
        beats
            .iter()
            .filter(|b| b.beat == 1)
            .min_by(|a, b| (a.time - t).abs().total_cmp(&(b.time - t).abs()))
            .filter(|b| (b.time - t).abs() <= 1.2)
            .map_or(t, |b| b.time)
    };
    let mut cues = Vec::new();
    let mut drop_n = 0u8;
    for ph in phrases {
        if cues.len() >= 8 {
            break;
        }
        let (take, color, lbl) = match ph.label.as_str() {
            "Intro" if cues.is_empty() => (true, 2, "Intro".to_owned()),
            "Buildup" => (true, 4, "Buildup".to_owned()),
            "Drop" => {
                drop_n += 1;
                (true, 1, format!("Drop {drop_n}"))
            }
            "Chorus" => (true, 1, "Chorus".to_owned()),
            "Breakdown" => (true, 5, "Breakdown".to_owned()),
            "Verse" if cues.len() < 4 => (true, 3, "Verse".to_owned()),
            "Outro" => (true, 6, "Outro".to_owned()),
            _ => (false, 0, String::new()),
        };
        if take {
            let t = snap(ph.start);
            if cues
                .iter()
                .all(|c: &MagicCue| (c.time_sec - t).abs() >= 6.0)
            {
                cues.push(MagicCue {
                    slot: cues.len() as u8,
                    time_sec: t,
                    label: lbl,
                    color,
                });
            }
        }
    }
    cues
}

fn find_vocal_safe_automix(vocal_6hz: &[f32], phrases: &[AnalysisPhrase], duration: f64) -> (f64, f64) {
    let t6 = vocal_6hz.len();
    if t6 < 40 || duration < 30.0 {
        return (0.0, (duration - 16.0).max(0.0));
    }
    // 8-second sliding window (~50 frames @ 6.25 Hz)
    let win = 50usize.min(t6 / 4).max(8);
    let end_in = ((t6 as f64 * 0.30) as usize).min(t6.saturating_sub(win));
    let mut best_in = 0usize;
    let mut best_in_v = f32::INFINITY;
    for i in (0..=end_in).step_by(4) {
        let v = vocal_6hz[i..i + win].iter().sum::<f32>() / win as f32;
        if v < best_in_v {
            best_in_v = v;
            best_in = i;
        }
    }
    let start_out = ((t6 as f64 * 0.65) as usize).min(t6.saturating_sub(win));
    let end_out = t6.saturating_sub(win);
    let mut best_out = start_out;
    let mut best_out_v = f32::INFINITY;
    for i in (start_out..=end_out).step_by(4) {
        let v = vocal_6hz[i..i + win].iter().sum::<f32>() / win as f32;
        if v < best_out_v {
            best_out_v = v;
            best_out = i;
        }
    }
    let mut mix_in = best_in as f64 / NANO_FPS_6HZ;
    let mut mix_out = best_out as f64 / NANO_FPS_6HZ;
    // Prefer snapping mix_out to an Outro start if vocal clearance is close
    if let Some(outro) = phrases.iter().rev().find(|p| p.label == "Outro")
        && outro.start >= duration * 0.60
    {
        mix_out = outro.start;
    }
    if mix_in > duration * 0.35 {
        mix_in = 0.0;
    }
    (mix_in, mix_out)
}

/// Compute 1-click semitone Key Match shift (`-2..=+2`) to bring `deck_b_cam` harmonically into `deck_a_cam`.
pub fn key_match_shift(deck_a_cam: &str, deck_b_cam: &str) -> Option<(i8, String)> {
    let parse = |cam: &str| -> Option<(i32, char)> {
        let cam = cam.trim();
        let mode = cam.chars().last()?;
        let num: i32 = cam[..cam.len() - 1].parse().ok()?;
        Some((num, mode))
    };
    let (na, ma) = parse(deck_a_cam)?;
    let (nb, mb) = parse(deck_b_cam)?;
    let cam_dist = |x: i32, y: i32| -> i32 {
        let d = (x - y).abs();
        d.min(12 - d)
    };
    let mut best: Option<(i32, i8, String)> = None;
    for shift in [0i8, 1, -1, 2, -2] {
        // +1 semitone = +7 steps around the Camelot circle of fifths (mod 12)
        let shifted_n = ((nb - 1 + i32::from(shift) * 7).rem_euclid(12)) + 1;
        let d = cam_dist(na, shifted_n);
        let compat = (ma == mb && d <= 1) || (ma != mb && d == 0);
        if compat {
            let cost = i32::from(shift.abs()) * 10 + d * 2 + i32::from(ma != mb);
            let target = format!("{shifted_n}{mb}");
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, shift, target));
            }
        }
    }
    best.map(|(_, s, t)| (s, t))
}

/// Optional 340 KB `skey.onnx` ensemble key probabilities (mapped to canonical 0..23 order, temperature sharpened).
fn run_skey_optional(mono_22k: &[f32], models_dir: &Path) -> Option<[f32; 24]> {
    // Exact skey.onnx keyMap -> CANON_KEYS_24 indices (verified against musetric/skey-onnx config.json)
    const SKEY_TO_CANON: [usize; 24] = [
        9, 10, 11, 0, 1, 2, 3, 4, 5, 6, 7, 8, // A..G# Major -> C..B Major
        23, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, // B..Bb minor -> C..B minor
    ];
    let skey_path = models_dir.join("skey.onnx");
    let sess_arc = load_cached_session(&skey_path)?;
    if mono_22k.len() < 22_050 * 4 {
        return None;
    }
    let cap = 22_050 * 180;
    let slice = if mono_22k.len() > cap {
        let start = (mono_22k.len() - cap) / 2;
        &mono_22k[start..start + cap]
    } else {
        mono_22k
    };
    let peak = slice.iter().fold(0.0_f32, |m, &x| m.max(x.abs()));
    let norm: Vec<f32> = if peak > 1e-6 {
        slice.iter().map(|&x| x / peak).collect()
    } else {
        return None;
    };
    let mut sess = sess_arc.lock().unwrap();
    let tensor = Tensor::from_array(([1usize, norm.len()], norm)).ok()?;
    let outputs = sess.run(ort::inputs!["audio" => tensor]).ok()?;
    let (_, raw) = outputs["probs"].try_extract_tensor::<f32>().ok()?;
    if raw.len() != 24 {
        return None;
    }
    // Fix skey.onnx double-softmax flattening (T=14.0 sharpening!)
    let logits: Vec<f32> = raw.iter().map(|&p| p.clamp(1e-7, 1.0).ln() * 14.0).collect();
    let sharp = softmax(&logits);
    let mut canon = [0.0_f32; 24];
    for (src_i, &dst_i) in SKEY_TO_CANON.iter().enumerate() {
        canon[dst_i] = sharp[src_i];
    }
    Some(canon)
}

/// Run full TrackBrain-Nano v3 analysis in ONE ONNX pass (returns None if model file absent).
pub(crate) fn analyze_nano(
    mono_24k: &[f32],
    mono_22k: &[f32],
    mono_44k: &[f32],
    loudness: Option<Loudness>,
    models_dir: &Path,
    duration: f64,
) -> Result<Option<NanoAnalysisOutput>> {
    let model_path = [
        models_dir.join("trackbrain_nano_fp16.onnx"),
        models_dir.join("trackbrain_nano_int8.onnx"),
        models_dir.join("trackbrain_nano.onnx"),
    ]
    .into_iter()
    .find(|p| p.is_file());
    let Some(model_path) = model_path else {
        return Ok(None);
    };
    let Some(sess_arc) = load_cached_session(&model_path) else {
        return Ok(None);
    };

    let spec = compute_nano_spec(mono_24k);
    let (t50, t6) = (spec.t50, spec.t6);

    let (beat_lg, sec_lg, bnd_lg, aux_6hz, key_g_lg, key_f_lg, vibes_lg, match_out, match_in) = {
        let mut sess = sess_arc.lock().unwrap();
        let inp = Tensor::from_array(([1usize, 2, N_FREQ, t50], spec.data))
            .context("build TrackBrain-Nano spec tensor")?;
        let out = sess
            .run(ort::inputs!["spec" => inp])
            .context("run TrackBrain-Nano ONNX")?;
        let ex = |name: &str| -> Result<Vec<f32>> {
            let (_, s) = out[name]
                .try_extract_tensor::<f32>()
                .with_context(|| format!("extract output {name}"))?;
            Ok(s.to_vec())
        };
        (
            ex("beat_logits")?,
            ex("sec_logits")?,
            ex("bnd_logits")?,
            ex("aux_6hz")?,
            ex("key_global")?,
            ex("key_frames")?,
            ex("vibes_energy")?,
            ex("match_out")?,
            ex("match_in")?,
        )
    };

    // 1. 50 Hz Beats & Bar-1 Downbeats -> parabolic sub-frame Beatgrid v3!
    let mut b_probs = Vec::with_capacity(t50);
    let mut db_probs = Vec::with_capacity(t50);
    for i in 0..t50 {
        b_probs.push(sigmoid(beat_lg[i * 2]));
        db_probs.push(sigmoid(beat_lg[i * 2 + 1]));
    }
    let raw_beats = pick_subframe_peaks(&b_probs, NANO_FPS, 10, 0.28);
    let raw_downbeats = pick_subframe_peaks(&db_probs, NANO_FPS, 28, 0.22);
    let accents: Vec<f64> = b_probs.iter().map(|&p| f64::from(p)).collect();
    let est_period = if raw_beats.len() >= 10 {
        let spans: Vec<f64> = raw_beats
            .windows(9)
            .map(|w| (w[8] - w[0]) / 8.0)
            .filter(|&p| (0.25..=1.2).contains(&p))
            .collect();
        median(spans).unwrap_or(0.5)
    } else {
        0.5
    };
    let (times, beat_nums, grid_bpm) = fit_ironed_grid(
        raw_beats,
        &raw_downbeats,
        &accents,
        NANO_FPS,
        mono_44k,
        duration,
        est_period,
    );
    let local_bpms: Vec<f64> = times.windows(2).map(|p| 60.0 / (p[1] - p[0])).collect();
    // 8-beat span median prevents 20 ms quantization BPM spikes on dynamic tracks!
    let bpm = if times.len() >= 10 {
        let spans: Vec<f64> = times
            .windows(9)
            .map(|w| 480.0 / (w[8] - w[0]))
            .filter(|&b| (55.0..=210.0).contains(&b))
            .collect();
        median(spans).unwrap_or(grid_bpm)
    } else {
        grid_bpm
    };
    let beats: Vec<AnalysisBeat> = times
        .into_iter()
        .zip(beat_nums)
        .enumerate()
        .map(|(i, (time, beat))| AnalysisBeat {
            time,
            beat,
            bpm: local_bpms.get(i).or_else(|| local_bpms.last()).copied().unwrap_or(bpm),
        })
        .collect();

    // 2. 14-Class Phrases + 8 Magic Cues
    let bnd_soft: Vec<f32> = (0..t6).map(|i| sigmoid(bnd_lg[i * 2])).collect();
    let phrases = decode_phrases_14(&bnd_soft, &sec_lg, t6, duration);
    let magic_cues = build_magic_cues(&phrases, &beats);

    // 3. Primary Key + Runner-Up Second Key + Regional Key Changes (optionally ensembled with 340 KB S-KEY!)
    let mut key_probs = softmax(&key_g_lg[..24]);
    if let Some(skey_p) = run_skey_optional(mono_22k, models_dir) {
        for i in 0..24 {
            key_probs[i] = 0.65 * key_probs[i] + 0.35 * skey_p[i];
        }
    }
    let mut key_order: Vec<usize> = (0..24).collect();
    key_order.sort_by(|&a, &b| key_probs[b].total_cmp(&key_probs[a]));
    let k1 = key_order[0];
    let k2 = key_order[1];
    let primary_cam = CANON_KEYS_24[k1].1.to_owned();
    let (second_key, second_cam, second_conf) = if key_probs[k2] >= 0.12 {
        (
            Some(CANON_KEYS_24[k2].0.to_owned()),
            Some(CANON_KEYS_24[k2].1.to_owned()),
            key_probs[k2],
        )
    } else {
        (None, None, key_probs[k2])
    };
    // Regional key segments (30s blocks merged when consecutive keys match)
    let mut keys: Vec<KeySegment> = Vec::new();
    let block = (30.0 * NANO_FPS_6HZ).round() as usize;
    let mut cur_start = 0.0_f64;
    let mut cur_k = k1;
    let mut pos = 0usize;
    while pos < t6 && key_f_lg.len() >= t6 * 24 {
        let end = (pos + block).min(t6);
        let mut avg = [0.0_f32; 24];
        for f in pos..end {
            let pf = softmax(&key_f_lg[f * 24..(f + 1) * 24]);
            for c in 0..24 {
                avg[c] += pf[c];
            }
        }
        let bk = (0..24).max_by(|&a, &b| avg[a].total_cmp(&avg[b])).unwrap_or(k1);
        let bk_conf = avg[bk] / (end - pos).max(1) as f32;
        let chosen = if bk_conf >= 0.55 { bk } else { k1 };
        if pos == 0 {
            cur_k = chosen;
        } else if chosen != cur_k {
            let t_split = pos as f64 / NANO_FPS_6HZ;
            keys.push(KeySegment {
                start: cur_start,
                end: Some(t_split),
                key: CANON_KEYS_24[cur_k].1.to_owned(),
            });
            cur_start = t_split;
            cur_k = chosen;
        }
        pos = end;
    }
    keys.push(KeySegment {
        start: cur_start,
        end: Some(duration),
        key: CANON_KEYS_24[cur_k].1.to_owned(),
    });
    // Ensure primary key is always first if single-segment
    if keys.len() == 1 {
        keys[0].key = primary_cam.clone();
    }

    // 4. 160 ms Vocal & Kick Activity Curves + Vocal-Safe Automix
    let mut vocal_f = Vec::with_capacity(t6);
    let mut kick_f = Vec::with_capacity(t6);
    for i in 0..t6 {
        vocal_f.push(sigmoid(aux_6hz[i * 3]));
        kick_f.push(sigmoid(aux_6hz[i * 3 + 1]));
    }
    let vocal_u8: Vec<u8> = vocal_f.iter().map(|&v| (v * 255.0).round().clamp(0.0, 255.0) as u8).collect();
    let kick_u8: Vec<u8> = kick_f.iter().map(|&v| (v * 255.0).round().clamp(0.0, 255.0) as u8).collect();
    let vocal_pct = (vocal_f.iter().filter(|&&v| v >= 0.25).count() as f32 / t6.max(1) as f32) * 100.0;
    let kick_pct = (kick_f.iter().filter(|&&v| v >= 0.30).count() as f32 / t6.max(1) as f32) * 100.0;
    let (automix_in_sec, automix_out_sec) = find_vocal_safe_automix(&vocal_f, &phrases, duration);

    // 5. DaJent 7 Bipolar Vibes + Calibrated 1-10 Energy (blending model energy + acoustic LUFS/BPM/Kick!)
    let v_p: Vec<f32> = vibes_lg.iter().take(8).map(|&x| sigmoid(x)).collect();
    let vibes = VibeAxes {
        bright: v_p.first().copied().unwrap_or(0.5),
        driving: v_p.get(1).copied().unwrap_or(0.5),
        hard: v_p.get(2).copied().unwrap_or(0.5),
        vocal: v_p.get(3).copied().unwrap_or(vocal_pct / 100.0),
        electronic: v_p.get(4).copied().unwrap_or(0.5),
        hypnotic: v_p.get(5).copied().unwrap_or(0.5),
        percussive: v_p.get(6).copied().unwrap_or(0.5),
    };
    let model_e_1_10 = 1.0 + 9.0 * v_p.get(7).copied().unwrap_or(0.5);
    let lufs = loudness
        .and_then(|l| l.integrated_lufs)
        .unwrap_or(f64::from(spec.raw_rms_db) - 3.0) as f32;
    let lufs_01 = ((lufs + 16.0) / 12.0).clamp(0.0, 1.0);
    let eff_bpm = if bpm < 95.0 { bpm * 2.0 } else { bpm } as f32;
    let bpm_01 = ((eff_bpm - 95.0) / 85.0).clamp(0.0, 1.0);
    let kick_01 = (kick_pct / 80.0).clamp(0.0, 1.0);
    let dsp_e_1_10 = 1.0 + 9.0 * (0.45 * lufs_01 + 0.30 * bpm_01 + 0.25 * kick_01);
    let energy_1_10 = ((0.55 * model_e_1_10 + 0.45 * dsp_e_1_10) * 10.0).round() / 10.0;

    Ok(Some(NanoAnalysisOutput {
        beats,
        bpm: Some(bpm),
        phrases,
        keys,
        meta: TrackBrainMeta {
            energy_1_10: energy_1_10.clamp(1.0, 10.0),
            vibes,
            primary_camelot: primary_cam,
            second_key,
            second_camelot: second_cam,
            second_key_conf: second_conf,
            a4_tuning_hz: spec.a4_hz,
            cents_offset: spec.cents_offset,
            automix_in_sec,
            automix_out_sec,
            vocal_pct,
            kick_pct,
            magic_cues,
            vocal_curve_6hz: vocal_u8,
            kick_curve_6hz: kick_u8,
            match_out,
            match_in,
        },
    }))
}
