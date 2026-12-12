use super::{FFT, Frame, HZ, Motif, RATE, layers::Note};
use rustfft::num_complex::Complex32;

// Track one prominent pitched ridge in the mix. Keep sub-bin bends instead of
// snapping the movement to a pitch class or mistaking every overtone for a note.
pub(super) fn pitch(fft: &[Complex32], previous: &Frame) -> [f32; 4] {
    let hz = RATE as f32 / FFT as f32;
    let mut best = 0.;
    let mut pitch = previous.tone[0];
    let mut peak = 0.;
    let mut total = 0.;
    for i in (140. / hz).ceil() as usize..(1350. / hz) as usize {
        let a = fft[i].norm_sqr();
        total += a;
        if a < 0.3 || a <= fft[i - 1].norm_sqr() || a < fft[i + 1].norm_sqr() {
            continue;
        }
        let left = fft[i - 1].norm();
        let right = fft[i + 1].norm();
        let mag = a.sqrt();
        let offset = 2. * (right - left) / (left + 2. * mag + right);
        let bin = i as f32 + offset;
        let midi = 69. + 12. * (hz * bin / 440.).log2();
        let proximity = (1. - (midi - previous.tone[0]).abs() / 5.).max(0.);
        let support = [2., 3., 4.]
            .into_iter()
            .map(|n| fft[(bin * n).round() as usize].norm().min(mag * 2.) / n)
            .sum::<f32>();
        let weight = (mag + support) * (1. + 0.4 * proximity * previous.tone[1]);
        if weight > best {
            best = weight;
            peak = mag;
            pitch = midi;
        }
    }
    let clarity = peak / (total + 1.).sqrt();
    let loudness = (peak * 0.34).ln_1p() / 4.3;
    let strength = (clarity * 2.7).min(1.) * loudness.min(1.);
    if strength < 0.028 {
        pitch = previous.tone[0];
    }
    [pitch, strength, 0., 0.]
}

pub(super) fn conduct(frames: &mut [Frame], lead: &mut Vec<Note>, motifs: &[Motif]) {
    // The full-track attack threshold misses soft entrances in records with
    // a very loud climax. Reject short transients by testing pitch continuity.
    let mut additions = Vec::new();
    let mut i = 0;
    while i + 5 < frames.len() {
        let [pitch, level, ..] = frames[i].tone;
        let recent = &frames[i.saturating_sub(6)..i];
        let quiet = recent.iter().all(|x| x.tone[1] < 0.077);
        let changed = recent.len() == 6
            && level > 0.13
            && recent
                .iter()
                .take(4)
                .all(|x| (x.tone[0] - pitch).abs() > 1.6);
        if level < 0.079
            || !(quiet || changed)
            || frames[i..i + 5]
                .iter()
                .filter(|x| x.tone[1] > 0.074 && (x.tone[0] - pitch).abs() < 1.3)
                .count()
                < 4
        {
            i += 1;
            continue;
        }
        let start = if quiet {
            (i.saturating_sub(3)..i)
                .find(|&k| frames[k].tone[1] > 0.015 || frames[k].drums[3] > 0.035)
                .unwrap_or(i)
        } else {
            i
        };
        let time = start as f32 / HZ as f32;
        let index = lead.partition_point(|n| n.time < time - 0.11);
        if lead.get(index).is_some_and(|n| n.time <= time + 0.11) {
            i += 1;
            continue;
        }
        let mut end = i + 5;
        let mut weak = 0;
        let mut loud = level;
        while end < frames.len() && end < i + 4 * HZ as usize {
            let f = frames[end].tone;
            if f[1] < 0.052 || (f[0] - pitch).abs() > 1.65 {
                weak += 1;
            } else {
                weak = 0;
            }
            if weak >= 3 {
                end -= 2;
                break;
            }
            loud = loud.max(f[1]);
            end += 1;
        }
        additions.push(Note {
            time,
            strength: (0.28 + 0.6 * loud).min(0.61),
            register: ((pitch - 48.) / 35.).clamp(0., 1.),
            length: (end - start) as f32 / HZ as f32,
        });
        i = end;
    }
    if !additions.is_empty() {
        lead.extend(additions);
        lead.sort_by(|a, b| a.time.total_cmp(&b.time));
    }
    // Evaluate the forces once in song time. A seek, a slow frame and a
    // second visit to a chorus must put the object in the same place.
    let mut next = 0;
    let mut section = 0;
    let mut pitch = 64.;
    let mut drive = 0.;
    let mut stress = 0f32;
    let mut vocal = 0f32;
    let mut last_voice = 0.;
    let mut point = [0.; 3];
    let mut speed = [0.; 3];
    let mut energy = 0.;
    for (j, f) in frames.iter_mut().enumerate() {
        let t = j as f32 / HZ as f32;
        while section + 1 < motifs.len() && t >= motifs[section + 1].time as f32 {
            section += 1;
        }
        let shape = &motifs[section];
        let [tone, amount, ..] = f.tone;
        let delta = (tone - pitch).clamp(-9., 9.);
        pitch += delta * amount.min(0.72);
        let mut onset = 0f32;
        while next < lead.len() && lead[next].time <= t + 0.0001 {
            onset = onset.max(lead[next].strength);
            next += 1;
        }
        let rise = (f.voices[1] - last_voice).max(0.);
        last_voice = f.voices[1];
        vocal = (vocal * 0.76).max(f.tone[3]).max((rise * 2.4).min(1.));
        stress = (stress * 0.78).max(onset);
        f.tone = [pitch, amount, stress, vocal];
        let accent = (onset * 0.81 + vocal * 0.42).min(1.);
        let bend = ((pitch - 64.) / 14.).clamp(-1., 1.);
        let pressure = (f.power[0] * 1.3 + f.power[1] + f.power[2]).min(1.);
        let harmonic = f
            .pitch
            .iter()
            .enumerate()
            .map(|(n, v)| *v * ((n as f32 * 7. + 3.) % 12. - 5.5))
            .sum::<f32>()
            / 5.5;
        drive += accent * 0.31 + amount * delta.abs().min(2.) * 0.018;
        let target = [
            drive.sin() * (0.69 + 0.31 * amount) + 0.34 * harmonic,
            bend * (0.31 + 0.69 * amount) + 0.18 * vocal,
            pressure * 0.74 + 0.52 * stress - 0.27 * shape.shape[2],
        ];
        let dt = 1. / HZ as f32;
        for k in 0..3 {
            let rate = [8., 16., 11.][k];
            speed[k] += (rate * rate * (target[k] - point[k]) - 1.64 * rate * speed[k]) * dt;
            point[k] += speed[k] * dt;
        }
        energy += (stress * 0.41 + vocal * 0.31 + amount * 0.18 + pressure * 0.1) * dt;
        f.path = [point[0], point[1], point[2], energy];
    }
}
