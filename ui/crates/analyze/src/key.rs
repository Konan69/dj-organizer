use dj_backend::analysis::KeySegment;

use crate::iron_grid::Spectrum;

const PROFILES: [[f64; 12]; 2] = [
    [
        1.00, 0.29, 0.50, 0.40, 0.60, 0.56, 0.32, 0.80, 0.31, 0.45, 0.42, 0.39,
    ],
    [
        1.00, 0.31, 0.44, 0.58, 0.33, 0.49, 0.29, 0.78, 0.43, 0.29, 0.53, 0.32,
    ],
];

pub(crate) fn estimate(mono: &[f32], duration: f64) -> Vec<KeySegment> {
    const FFT: usize = 8192;
    const RATE: f64 = 22_050.0;
    let mut spectrum = Spectrum::new(FFT);
    let mut magnitudes = vec![0.0; FFT / 2 + 1];
    let mut chroma = [[0.0; 12]; 10];
    let first_bin = (45.0 * FFT as f64 / RATE).ceil() as usize;
    let last_bin = (3500.0 * FFT as f64 / RATE).floor() as usize;
    let last_start = mono.len().saturating_sub(FFT);
    for start in (0..=last_start)
        .step_by(FFT / 2)
        .chain((last_start % (FFT / 2) != 0).then_some(last_start))
    {
        let frame = spectrum.frame(&mono[start..]);
        for index in first_bin - 1..=last_bin + 1 {
            magnitudes[index] = f64::from(frame[index].norm());
        }
        let max = magnitudes[first_bin..=last_bin]
            .iter()
            .copied()
            .fold(0.0, f64::max);
        if max < 0.001 {
            continue;
        }
        for index in first_bin..=last_bin {
            let [left, middle, right] = [
                magnitudes[index - 1],
                magnitudes[index],
                magnitudes[index + 1],
            ];
            if middle < max * 0.04 || middle <= left || middle <= right {
                continue;
            }
            let offset = 0.5 * (left - right) / (left - 2.0 * middle + right);
            let frequency = (index as f64 + offset) * RATE / FFT as f64;
            for (tuning, bins) in chroma.iter_mut().enumerate() {
                let a4 = 427.5 + tuning as f64 * (450.3 - 427.5) / 9.0;
                let note = 69.0 + 12.0 * (frequency / a4).log2();
                let pitch = note.round();
                let weight = (std::f64::consts::PI * (note - pitch)).cos().powi(2);
                bins[(pitch as i32).rem_euclid(12) as usize] += weight * middle;
            }
        }
    }

    let chroma = chroma
        .iter()
        .max_by(|a, b| a.iter().sum::<f64>().total_cmp(&b.iter().sum()))
        .unwrap();
    let mean = chroma.iter().sum::<f64>() / 12.0;
    if mean <= 0.0 {
        return Vec::new();
    }
    let mut best = (f64::NEG_INFINITY, 0, 0);
    for (mode, profile) in PROFILES.iter().enumerate() {
        let profile_mean = profile.iter().sum::<f64>() / 12.0;
        let norm = profile
            .iter()
            .map(|weight| (weight - profile_mean).powi(2))
            .sum::<f64>()
            .sqrt();
        for root in 0..12 {
            let score = profile
                .iter()
                .enumerate()
                .map(|(interval, weight)| {
                    (weight - profile_mean) * (chroma[(root + interval) % 12] - mean)
                })
                .sum::<f64>()
                / norm;
            if score > best.0 {
                best = (score, mode, root);
            }
        }
    }
    let (_, mode, root) = best;
    let relative_major = (root + 3 * mode) % 12;
    let number = (relative_major * 7 + 7) % 12 + 1;
    let letter = if mode == 0 { 'B' } else { 'A' };
    vec![KeySegment {
        start: 0.0,
        end: Some(duration),
        key: format!("{number}{letter}"),
    }]
}
