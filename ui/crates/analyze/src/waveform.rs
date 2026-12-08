use std::f64::consts::{SQRT_2, TAU};

use dj_backend::analysis_write::CurvePayload;

#[derive(Clone, Copy)]
struct Butterworth {
    b: [f64; 3],
    a: [f64; 2],
    delay: [f64; 2],
}

impl Butterworth {
    fn new(rate: u32, cutoff: f64, high_pass: bool) -> Self {
        let angle = TAU * cutoff / f64::from(rate);
        let cosine = angle.cos();
        let alpha = angle.sin() / SQRT_2;
        let sign = if high_pass { -1.0 } else { 1.0 };
        let edge = (1.0 - sign * cosine) / (2.0 * (1.0 + alpha));
        Self {
            b: [edge, sign * 2.0 * edge, edge],
            a: [-2.0 * cosine / (1.0 + alpha), (1.0 - alpha) / (1.0 + alpha)],
            delay: [0.0; 2],
        }
    }

    fn sample(&mut self, input: f64) -> f64 {
        let output = self.b[0] * input + self.delay[0];
        self.delay[0] = self.b[1] * input - self.a[0] * output + self.delay[1];
        self.delay[1] = self.b[2] * input - self.a[1] * output;
        output
    }
}

fn cascade(sections: &mut [Butterworth; 2], input: f64) -> f64 {
    let first = sections[0].sample(input);
    sections[1].sample(first)
}

pub(crate) fn curves(mono: &[f32], rate: u32) -> Vec<CurvePayload> {
    let mut bass = [Butterworth::new(rate, 250.0, false); 2];
    let mut upper = [Butterworth::new(rate, 250.0, true); 2];
    let mut mids = [Butterworth::new(rate, 2500.0, false); 2];
    let mut treble = [Butterworth::new(rate, 2500.0, true); 2];
    let rate = rate as usize;
    let mut bands = vec![[0.0f64; 3]; (mono.len() * 25).div_ceil(rate)];
    let mut energy = vec![0.0; mono.len().div_ceil(rate)];
    for (index, &sample) in mono.iter().enumerate() {
        let input = f64::from(sample);
        let low = cascade(&mut bass, input);
        let high_passed = cascade(&mut upper, input);
        let mid = cascade(&mut mids, high_passed);
        let high = cascade(&mut treble, high_passed);
        for (peak, value) in bands[index * 25 / rate].iter_mut().zip([low, mid, high]) {
            *peak = peak.max(value.abs());
        }
        energy[index / rate] += input * input;
    }
    let quantize = |value: f64| (value.clamp(0.0, 1.0) * 100.0).round() as u8;
    let mut curves: Vec<_> = ["low", "mid", "high"]
        .into_iter()
        .enumerate()
        .map(|(index, kind)| CurvePayload {
            kind,
            rate: Some(25.0),
            data: bands.iter().map(|peak| quantize(peak[index])).collect(),
        })
        .collect();
    curves.push(CurvePayload {
        kind: "waveform",
        rate: None,
        data: (0..400)
            .map(|bin| {
                let start = bin * mono.len() / 400;
                let end = ((bin + 1) * mono.len() / 400).max(start + 1);
                let peak = mono[start..end]
                    .iter()
                    .fold(0.0f32, |peak, sample| peak.max(sample.abs()));
                quantize(f64::from(peak))
            })
            .collect(),
    });
    curves.push(CurvePayload {
        kind: "energy",
        rate: Some(1.0),
        data: energy
            .into_iter()
            .enumerate()
            .map(|(index, squares)| {
                let count = (mono.len() - index * rate).min(rate);
                quantize((squares / count as f64).sqrt())
            })
            .collect(),
    });
    curves
}
