use std::sync::Arc;

use audio::live::LiveEngineSnapshot;
use backend::analysis::Analysis;
use midi::Deck;
use rune::{Color, El, Shape, canvas_with, el, row};

use crate::State;
use super::theme::{rb_black, rb_green, rb_ink, rb_red};

pub(super) fn waves_container(_s: &State, _snap: &LiveEngineSnapshot, _vertical: bool) -> El {
    el().h(170.0)
}

pub(super) fn deck_overview(_s: &State, _deck: Deck, _snap: &LiveEngineSnapshot) -> El {
    el().h(26.0)
}

pub(super) fn section_chips(_s: &State, _deck: Deck, _snap: &LiveEngineSnapshot) -> El {
    row().h(20.0)
}

pub(super) fn phase_compare_panel(_s: &State, _snap: &LiveEngineSnapshot) -> El {
    el().w(336.0)
}

/// Public overview waveform kept for `learn/challenge/screen.rs`.
pub(crate) fn overview_wave(
    analysis: Option<Arc<Analysis>>,
    overview: Option<Arc<Vec<[u8; 3]>>>,
    played_frac: f32,
    height: f32,
) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], rb_black());
        if w <= 2.0 || h <= 2.0 {
            return shape;
        }
        let mid = h * 0.5;
        let bands = analysis.as_ref().and_then(|a| a.bands.as_ref());
        let n = bands.map_or(0, |b| b.low.len().min(b.mid.len()).min(b.high.len()));
        for x in 0..w.ceil() as usize {
            let (low, midrange, high) = if let Some(b) = bands.filter(|_| n > 0) {
                let start = (x * n / w.ceil() as usize).min(n - 1);
                let end = ((x + 1) * n / w.ceil() as usize).max(start + 1).min(n);
                let level = |v: &[f32]| {
                    (v[start..end].iter().map(|v| v * v).sum::<f32>() / (end - start) as f32).sqrt()
                        / 100.0
                };
                (level(&b.low), level(&b.mid), level(&b.high))
            } else if let Some(rgb) = overview.as_deref().filter(|r| !r.is_empty()) {
                let [r, g, b] = rgb[x * rgb.len() / w.ceil() as usize];
                (f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0)
            } else {
                break;
            };
            let amp = low.max(midrange).max(high).min(1.0);
            shape = crate::kit::wave_column(
                shape,
                x as f32,
                1.0,
                mid,
                amp * (mid - 3.0).max(0.0),
                [low, midrange, high],
                0.96,
            );
        }
        if let Some(a) = analysis.as_ref().filter(|a| a.duration > 0.0) {
            for cue in &a.cues {
                let x = (cue.time / a.duration) as f32 * w;
                shape = shape
                    .fill([[x, 0.0], [x + 6.0, 0.0], [x, 6.0]], rb_ink())
                    .rect([x, 0.0, 1.0, h], rb_ink().alpha(0.65));
            }
            if let Some(tb) = &a.track_brain {
                if tb.automix_in_sec > 0.0 && tb.automix_in_sec < a.duration {
                    let x = (tb.automix_in_sec / a.duration) as f32 * w;
                    shape = shape.rect([x, 0.0, 1.5, h], rb_green().alpha(0.75));
                }
                if tb.automix_out_sec > tb.automix_in_sec && tb.automix_out_sec < a.duration {
                    let x = (tb.automix_out_sec / a.duration) as f32 * w;
                    shape = shape.rect([x, 0.0, 1.5, h], rb_red().alpha(0.75));
                }
            }
        }
        let px = (w * played_frac.clamp(0.0, 1.0)).clamp(1.0, w - 1.0);
        shape
            .rect([0.0, 0.0, px, h], Color::BLACK.alpha(0.32))
            .rect([px - 0.8, 0.0, 1.6, h], Color::WHITE)
    })
    .w_full()
    .h(height)
}
