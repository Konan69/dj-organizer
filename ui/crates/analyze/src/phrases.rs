use dj_backend::analysis::{AnalysisBeat, AnalysisPhrase};
use dj_backend::analysis_write::CurvePayload;

use crate::iron_grid::median;

pub(crate) fn segment(
    beats: &[AnalysisBeat],
    curves: &[CurvePayload],
    duration: f64,
) -> Vec<AnalysisPhrase> {
    let bands = [&curves[0].data, &curves[1].data, &curves[2].data];
    let mut boundaries = vec![0.0];
    boundaries.extend(
        beats
            .iter()
            .filter(|beat| beat.beat == 1)
            .step_by(4)
            .map(|beat| beat.time)
            .filter(|&time| time > 0.25 && time < duration - 0.25),
    );
    boundaries.push(duration);
    let features: Vec<_> = boundaries
        .windows(2)
        .map(|pair| {
            let start = (pair[0] * 25.0).round() as usize;
            let end = ((pair[1] * 25.0).round() as usize)
                .max(start + 1)
                .min(bands[0].len());
            let levels = bands.map(|band| {
                band.get(start..end)
                    .unwrap_or_default()
                    .iter()
                    .map(|&value| f64::from(value))
                    .sum::<f64>()
                    / end.saturating_sub(start).max(1) as f64
            });
            [
                levels.iter().sum::<f64>() / 3.0,
                levels[0] / (levels.iter().sum::<f64>() + 1.0),
            ]
        })
        .collect();
    let typical = median(features.iter().map(|feature| feature[0]).collect()).unwrap_or_default();
    let mut phrases = Vec::new();
    let mut start = 0;
    while start < features.len() {
        let [base_energy, base_bass] = features[start];
        let remaining = features.len() - start;
        let end = start
            + [4, 2, 1]
                .into_iter()
                .find(|&size| {
                    size <= remaining
                        && features[start + 1..start + size]
                            .iter()
                            .all(|&[energy, bass]| {
                                (energy - base_energy).abs() / (typical + 1.0)
                                    + (bass - base_bass).abs()
                                    <= 0.32
                            })
                })
                .unwrap();
        let [energy, bass] = features[start..end]
            .iter()
            .fold([0.0, 0.0], |[e, b], &[energy, bass]| [e + energy, b + bass])
            .map(|sum| sum / (end - start) as f64);
        let previous = start
            .checked_sub(1)
            .map(|i| features[i][0])
            .unwrap_or(energy);
        let following = features
            .get(end)
            .map(|feature| feature[0])
            .unwrap_or(energy);
        let (label, kind) = if start == 0 {
            ("Intro", 1)
        } else if end == features.len() {
            ("Outro", 2)
        } else if energy < typical * 0.7 && bass < 0.38 {
            ("Breakdown", 4)
        } else if energy > previous * 1.18 && bass > 0.35 {
            ("Drop", 5)
        } else if following > energy * 1.18 && energy >= previous {
            ("Build", 6)
        } else {
            ("Verse", 3)
        };
        phrases.push(AnalysisPhrase {
            start: boundaries[start],
            end: boundaries[end],
            label: label.into(),
            kind,
            mood: 1,
        });
        start = end;
    }
    phrases
}
