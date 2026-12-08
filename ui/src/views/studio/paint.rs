use std::sync::Arc;

use rune::{Color, El, LineCap, Shape, TextStyle, canvas_with, el, memo, oklch, row, text};
use rune_kit::Kit;

use crate::{ACCENT, CONTROL, INK, MUTED, SURFACE, State, kit};

use super::model::{Analysis, Clip, Timeline, Transition, clock};

pub(super) fn tinted(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

#[derive(Clone, Copy)]
pub(super) struct Viewport {
    pub from: f64,
    pub span: f64,
    pub width: f32,
}

impl Viewport {
    pub fn x(self, time: f64) -> f32 {
        ((time - self.from) / self.span) as f32 * self.width
    }
    pub fn time(self, x: f32) -> f64 {
        self.from + f64::from(x / self.width) * self.span
    }
    fn range(self, from: f64, to: f64) -> (f32, f32) {
        (
            self.x(from).clamp(0.0, self.width),
            self.x(to).clamp(0.0, self.width),
        )
    }
}

pub(super) fn minimap(
    timeline: Arc<Timeline>,
    viewport: Viewport,
    selected: Option<usize>,
    time: f64,
) -> El {
    canvas_with(move |[w, h], _| {
        let map = Viewport {
            from: 0.0,
            span: timeline.duration.max(1.0),
            width: w,
        };
        let mut shape = Shape::new().view_box(w, h);
        for clip in &timeline.clips {
            let (x0, x1) = map.range(clip.start, clip.end);
            let color = clip.key.map_or(MUTED, |key| key.color());
            shape = shape.rect(
                [x0, 6.0 + clip.lane as f32 * 10.0, (x1 - x0).max(1.0), 8.0],
                tinted(color, 0.55),
            );
        }
        if let Some(tr) = selected.and_then(|i| timeline.transitions.get(i)) {
            let (x0, x1) = map.range(tr.start, tr.end);
            shape = shape.rect([x0, 3.0, x1 - x0, h - 6.0], tinted(ACCENT, 0.3));
        }
        let (x0, x1) = map.range(viewport.from, viewport.from + viewport.span);
        shape
            .stroke(
                [
                    [x0 + 0.75, 2.0],
                    [x1 - 0.75, 2.0],
                    [x1 - 0.75, h - 2.0],
                    [x0 + 0.75, h - 2.0],
                    [x0 + 0.75, 2.0],
                ],
                1.5,
                ACCENT,
            )
            .line(
                [map.x(time), 0.0],
                [map.x(time), h],
                1.0,
                LineCap::Butt,
                INK,
            )
    })
    .fill(SURFACE)
}

pub(super) fn ruler(
    viewport: Viewport,
    duration: f64,
    loop_range: Option<(f64, f64)>,
    k: &Kit,
) -> El {
    let pps = f64::from(viewport.width) / viewport.span;
    let major = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0]
        .into_iter()
        .find(|s| s * pps >= 64.0)
        .unwrap_or(1200.0);
    let minor = major / 5.0;
    let last = (viewport.from + viewport.span).min(duration);
    let first_tick = (viewport.from / minor).ceil() as usize;
    let last_tick = (last / minor).floor() as usize;
    let mut ruler = el().h(30.0).clip_soft(0.0).child(
        canvas_with(move |[w, h], _| {
            let mut shape = Shape::new().view_box(w, h);
            if let Some((from, to)) = loop_range {
                let (x0, x1) = viewport.range(from, to);
                shape = shape.rect([x0, 0.0, x1 - x0, h], tinted(ACCENT, 0.17));
            }
            for i in first_tick..=last_tick {
                let x = viewport.x(i as f64 * minor);
                let height = if i % 5 == 0 { 9.0 } else { 4.0 };
                shape = shape.line([x, h - height], [x, h], 1.0, LineCap::Butt, CONTROL);
            }
            shape.rect([0.0, h - 1.0, w, 1.0], CONTROL)
        })
        .w_full()
        .h_full(),
    );
    if duration > 0.0 {
        for i in (first_tick..=last_tick).filter(|i| i % 5 == 0) {
            let time = i as f64 * minor;
            ruler = ruler.child(text(clock(time)).font(k.ty.mono).color(MUTED).pin(
                Some(viewport.x(time) + 4.0),
                Some(3.0),
                None,
                None,
            ));
        }
    }
    ruler
}

pub(super) fn lane(
    s: &State,
    viewport: Viewport,
    lane: usize,
    selected: Option<usize>,
    kit: &Kit,
) -> El {
    let timeline = &s.studio.timeline;
    let analyses = &s.studio.analyses;
    let tr = selected.and_then(|i| timeline.transitions.get(i));
    let mut lane_el = el().grow(1.0).min_h(0.0).clip_soft(0.0);
    let marks = (
        s.studio.drawing,
        viewport.from.to_bits(),
        viewport.span.to_bits(),
        viewport.width.to_bits(),
        selected,
    );
    lane_el = lane_el.child(memo(format!("studio-lane-paint-{lane}"), marks, || {
        let draw_timeline = timeline.clone();
        let draw_analyses = analyses.clone();
        canvas_with(move |[w, h], _| {
            let mut shape = Shape::new().view_box(w, h);
            for clip in draw_timeline.clips.iter().filter(|c| c.lane == lane) {
                let (x0, x1) = viewport.range(clip.start, clip.end);
                if x1 <= x0 {
                    continue;
                }
                shape = shape
                    .rect([x0, 6.0, x1 - x0, (h - 12.0).max(0.0)], SURFACE)
                    .rect(
                        [x0, 6.0, x1 - x0, 2.0],
                        tinted(clip.key.map_or(MUTED, |key| key.color()), 0.6),
                    );
                if let Some(a) = draw_analyses.get(&clip.id) {
                    shape = waveform(shape, a, clip, viewport, x0, x1, h);
                    for phrase in &a.phrases {
                        let (left, right) = viewport.range(
                            clip.time_of(phrase.start).max(clip.start),
                            clip.time_of(phrase.end).min(clip.end),
                        );
                        if right > left {
                            let tone = phrase_color(&phrase.label);
                            let w = right - left - 1.0_f32.min(right - left);
                            shape = shape
                                .rect([left, h - 22.0, w, 16.0], tinted(tone, 0.4))
                                .rect([left, h - 22.0, w, 2.0], tone);
                        }
                    }
                    for cue in &a.cues {
                        let time = clip.time_of(cue.time);
                        let x = viewport.x(time);
                        if time >= clip.start && time < clip.end && x >= x0 && x <= x1 {
                            shape = shape
                                .line(
                                    [x, 31.0],
                                    [x, h - 22.0],
                                    1.0,
                                    LineCap::Butt,
                                    tinted(ACCENT, 0.7),
                                )
                                .fill([[x, 30.0], [x + 7.0, 30.0], [x, 37.0]], ACCENT);
                        }
                    }
                }
            }
            for (i, tr) in draw_timeline.transitions.iter().enumerate() {
                let (x0, x1) = viewport.range(tr.start, tr.end);
                if x1 > x0 {
                    let active = selected == Some(i);
                    let color = if active { ACCENT } else { MUTED };
                    shape = shape.rect(
                        [x0, 6.0, x1 - x0, (h - 12.0).max(0.0)],
                        tinted(color, if active { 0.18 } else { 0.07 }),
                    );
                    if active {
                        shape = curves(shape, tr, viewport, lane != i % 2, h);
                    }
                }
            }
            shape.rect([0.0, h - 1.0, w, 1.0], CONTROL)
        })
        .w_full()
        .h_full()
    }));

    for clip in timeline.clips.iter().filter(|c| c.lane == lane) {
        let (x0, x1) = viewport.range(clip.start, clip.end);
        let width = x1 - x0;
        if width > 0.0 {
            let key = clip.key.map(|key| key.label());
            let mut head = row()
                .w(width)
                .h(24.0)
                .px(2.0)
                .gap(4.0)
                .center_y()
                .fill(CONTROL)
                .clip_rounded(3.0)
                .pin(Some(x0), Some(6.0), None, None);
            if width >= 92.0 {
                head = head.child(kit::cover(s, clip.id, 20.0));
            }
            head = head.child(kit::key_badge(key.as_deref(), true)).child(
                text(&clip.name)
                    .font(TextStyle::new(13.0, 550.0))
                    .color(INK)
                    .truncate()
                    .shrink(),
            );
            if let Some(bpm) = clip.bpm {
                let bpm = if (bpm - bpm.round()).abs() < 0.05 {
                    format!("{bpm:.0}")
                } else {
                    format!("{bpm:.1}")
                };
                head = head.child(text(bpm).font(kit.ty.text_small).color(MUTED));
            }
            lane_el = lane_el.child(head);
        }
        if let Some(a) = analyses.get(&clip.id) {
            for phrase in &a.phrases {
                let (left, right) = viewport.range(
                    clip.time_of(phrase.start).max(clip.start),
                    clip.time_of(phrase.end).min(clip.end),
                );
                if right - left > 38.0 {
                    lane_el = lane_el.child(
                        text(&phrase.label)
                            .font(kit.ty.text_small)
                            .color(INK)
                            .truncate()
                            .w(right - left - 5.0)
                            .pin(Some(left + 3.0), None, None, Some(6.0)),
                    );
                }
            }
        }
    }
    if let Some(tr) = tr {
        let x = viewport.x(tr.start);
        if x >= 0.0 && x + 82.0 < viewport.width {
            let incoming = lane != selected.unwrap_or(0) % 2;
            let label = if incoming { &tr.mix_in } else { &tr.mix_out };
            lane_el = lane_el.child(
                text(label)
                    .font(kit.ty.text_small)
                    .color(ACCENT)
                    .truncate()
                    .w((viewport.width - x - 5.0).min(180.0))
                    .pin(Some(x + 4.0), Some(32.0), None, None),
            );
        }
    }
    lane_el
}

fn waveform(
    mut shape: Shape,
    a: &Analysis,
    clip: &Clip,
    view: Viewport,
    x0: f32,
    x1: f32,
    h: f32,
) -> Shape {
    let top = 32.0;
    let bottom = h - 23.0;
    let mid = (top + bottom) * 0.5;
    let half = ((bottom - top) * 0.5).max(0.0);
    let draw = |mut shape: Shape, samples: &[f32], rate: f64, max: f32, color: Color| {
        if rate <= 0.0 {
            return shape;
        }
        for px in (x0.floor() as u32)..(x1.ceil() as u32) {
            let x = (px as f32).max(x0);
            let next = ((px + 1) as f32).min(x1);
            let from = (clip.source_at(view.time(x)) * rate).floor() as usize;
            let to = ((clip.source_at(view.time(next)) * rate).ceil() as usize).max(from + 1);
            let peak = samples
                .get(from..to.min(samples.len()))
                .unwrap_or_default()
                .iter()
                .copied()
                .fold(0.0, f32::max);
            let y = (peak / max).min(1.0) * half;
            if y > 0.25 {
                shape = shape.rect([x, mid - y, next - x, 2.0 * y], color);
            }
        }
        shape
    };
    if let Some(b) = a
        .bands
        .as_ref()
        .filter(|b| !b.low.is_empty() && b.rate > 0.0)
    {
        let len = b.low.len().min(b.mid.len()).min(b.high.len());
        if len > 0 {
            let step = 2u32;
            let mut px = x0.floor() as u32;
            let end_px = x1.ceil() as u32;
            while px < end_px {
                let x = (px as f32).max(x0);
                let next = ((px + step) as f32).min(x1);
                let from = (clip.source_at(view.time(x)) * b.rate).floor() as usize;
                let to = ((clip.source_at(view.time(next)) * b.rate).ceil() as usize)
                    .max(from + 1)
                    .min(len);
                if from < to {
                    let peak = |samples: &[f32]| {
                        (samples[from..to]
                            .iter()
                            .copied()
                            .fold(0.0_f32, f32::max)
                            / 100.0)
                            .min(1.0)
                    };
                    let lo = peak(&b.low);
                    let md = peak(&b.mid);
                    let hi = peak(&b.high);
                    let amp = lo.max(md).max(hi);
                    let y = amp * half * 0.94;
                    if y > 0.3 {
                        let w = (next - x - 0.35).max(0.8);
                        shape = shape.rect(
                            [x, mid - y, w, 2.0 * y],
                            kit::rgb_wave_color(lo, md, hi, 0.92),
                        );
                        if y > 3.0 {
                            let core = y * 0.42;
                            shape = shape.rect(
                                [x, mid - core, w, 2.0 * core],
                                kit::rgb_wave_core(lo, md, hi, 0.8),
                            );
                        }
                    }
                }
                px += step;
            }
        }
    } else if let Some(w) = &a.waveform {
        let max = w.samples.iter().copied().fold(1.0, f32::max);
        shape = draw(
            shape,
            &w.samples,
            w.samples.len() as f64 / clip.duration,
            max,
            oklch(0.6, 0.02, 250.0),
        );
    }
    let from = clip.source_at(view.time(x0));
    let to = clip.source_at(view.time(x1));
    let beats = a
        .beats
        .iter()
        .skip(a.beats.partition_point(|b| b.time < from))
        .take_while(|b| b.time <= to);
    let pps = f64::from(view.width) / view.span;
    for beat in beats {
        if pps < 5.0 || (pps < 22.0 && beat.beat != 1) {
            continue;
        }
        let x = view.x(clip.time_of(beat.time));
        let color = if beat.beat == 1 {
            tinted(MUTED, 0.35)
        } else {
            tinted(MUTED, 0.15)
        };
        shape = shape.line([x, top], [x, bottom], 1.0, LineCap::Butt, color);
    }
    shape
}

fn curves(mut shape: Shape, tr: &Transition, view: Viewport, incoming: bool, h: f32) -> Shape {
    let (x0, x1) = view.range(tr.start, tr.end);
    let colors = [
        INK,
        ACCENT,
        oklch(0.75, 0.14, 75.0),
        oklch(0.78, 0.10, 230.0),
    ];
    for (band, color) in tr.prep.eq().bands().into_iter().zip(colors) {
        let points = (0..=48)
            .map(|i| {
                let x = x0 + (x1 - x0) * i as f32 / 48.0;
                let p = ((view.time(x) - tr.start) / (tr.end - tr.start)).clamp(0.0, 1.0);
                [x, h - 24.0 - band.gain(p, incoming) * (h - 64.0).max(0.0)]
            })
            .collect::<Vec<_>>();
        shape = shape.stroke(points, 1.3, tinted(color, 0.85));
    }
    shape
}

fn phrase_color(label: &str) -> Color {
    let first = label
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match first.as_str() {
        "intro" => oklch(0.680, 0.120, 240.0),
        "verse" => oklch(0.690, 0.100, 205.0),
        "up" => oklch(0.640, 0.170, 300.0),
        "down" => oklch(0.620, 0.100, 60.0),
        "chorus" => oklch(0.720, 0.160, 145.0),
        "bridge" => oklch(0.740, 0.110, 95.0),
        "outro" => oklch(0.600, 0.090, 255.0),
        _ => MUTED,
    }
}
