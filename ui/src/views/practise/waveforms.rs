use std::sync::Arc;

use audio::live::LiveEngineSnapshot;
use backend::Id;
use backend::analysis::{Analysis, AnalysisPhrase};
use midi::Deck;
use rune::{
    Color, Cursor, El, Phase, Shape, TextStyle, canvas_with, col, el, memo, row, text,
};

use crate::kit::icon;
use crate::{State, clickable};

use super::engine::{
    self, base_bpm, current_snapshot, ensure_engine, publish_live_state, save_prefs, section_at,
    toggle_popover, track_meta,
};
use super::layout::{
    BarNums, ChipMode, DeckDragTrack, JogStyle, JumpSize, PopoverKind, WaveColor, WaveOptions,
    WavePos,
};
use super::theme::{
    SectionTone, ctl, ctl_h, cue_amber, display_section_name, ink, line, line2, mut_fg,
    rb_black, rb_green, rb_ink, rb_red, sec, section_tone, srgb_alpha, srgb_color, well,
};

const LANE_WIDTH: f64 = 1440.0;
const DEFAULT_BARS: f64 = 32.0;
const VERTICAL_HEAD: f32 = 0.34;
const HEADER: f32 = 14.0;
const VOCAL_RATE: f64 = 6.25;
const HOT_CUES: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];

enum WaveBins {
    Fine(Arc<Vec<[f32; 3]>>),
    Bands(Arc<Analysis>),
    Overview(Arc<Vec<[u8; 3]>>),
}

struct WaveSource {
    bins: WaveBins,
    rate: f64,
    gain: f32,
}

impl WaveBins {
    fn len(&self) -> usize {
        match self {
            Self::Fine(bins) => bins.len(),
            Self::Bands(a) => a
                .bands
                .as_ref()
                .map_or(0, |b| b.low.len().min(b.mid.len()).min(b.high.len())),
            Self::Overview(bins) => bins.len(),
        }
    }

    fn get(&self, i: usize) -> [f32; 3] {
        match self {
            Self::Fine(bins) => bins[i],
            Self::Bands(a) => a
                .bands
                .as_ref()
                .map_or([0.0; 3], |b| [b.low[i], b.mid[i], b.high[i]].map(|v| v / 100.0)),
            Self::Overview(bins) => bins[i].map(|v| f32::from(v) / 255.0),
        }
    }

    fn address(&self) -> usize {
        match self {
            Self::Fine(bins) => Arc::as_ptr(bins) as usize,
            Self::Bands(a) => Arc::as_ptr(a) as usize,
            Self::Overview(bins) => Arc::as_ptr(bins) as usize,
        }
    }
}

fn loudest([low, mid, high]: [f32; 3]) -> f32 {
    (low * 1.9).max(mid).max(high * 2.6)
}

impl WaveSource {
    fn new(bins: WaveBins, rate: f64) -> Option<Self> {
        let n = bins.len();
        if n == 0 || rate <= 0.0 {
            return None;
        }
        let peak = (0..n)
            .step_by((n / 8192).max(1))
            .map(|i| loudest(bins.get(i)))
            .fold(0.0, f32::max);
        (peak > 0.0001).then(|| Self {
            bins,
            rate,
            gain: 1.0 / peak,
        })
    }

    fn levels(&self, from: f64, to: f64) -> Option<[f32; 3]> {
        let n = self.bins.len();
        let at = from * self.rate;
        if at < 0.0 || at >= n as f64 {
            return None;
        }
        let start = at as usize;
        let end = ((to * self.rate) as usize).min(n);
        if end <= start + 1 {
            let a = self.bins.get(start);
            let b = self.bins.get((start + 1).min(n - 1));
            let k = at.fract() as f32;
            return Some(std::array::from_fn(|j| a[j] + (b[j] - a[j]) * k));
        }
        let mut peak = [0.0f32; 3];
        let mut sum = [0.0f32; 3];
        for i in start..end {
            for (j, v) in self.bins.get(i).into_iter().enumerate() {
                peak[j] = peak[j].max(v);
                sum[j] += v;
            }
        }
        let count = (end - start) as f32;
        Some(std::array::from_fn(|j| 0.5 * (peak[j] + sum[j] / count)))
    }

    fn amplitude(&self, levels: [f32; 3]) -> f32 {
        (loudest(levels) * self.gain).clamp(0.0, 1.0)
    }
}

struct LoadedDeck {
    track: Id,
    analysis: Option<Arc<Analysis>>,
    duration: f64,
    bar_sec: f64,
}

fn loaded_deck(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> Option<LoadedDeck> {
    let i = deck.index();
    let d = &snap.decks[i];
    let track = d.track_id.or(s.practise.deck_tracks[i])?;
    let analysis = s.practise.deck_analyses.get(&track).cloned();
    let duration = [
        d.duration_sec,
        analysis.as_ref().map_or(0.0, |a| a.duration),
        track_meta(s, Some(track)).4,
    ]
    .into_iter()
    .find(|v| *v > 0.0)
    .unwrap_or(0.0);
    let bpm = base_bpm(s, snap, i);
    Some(LoadedDeck {
        track,
        analysis,
        duration,
        bar_sec: if bpm > 0.0 { 240.0 / bpm } else { 2.0 },
    })
}

impl LoadedDeck {
    fn phrases(&self) -> &[AnalysisPhrase] {
        self.analysis.as_ref().map_or(&[], |a| &a.phrases)
    }

    fn bands(&self) -> Option<WaveSource> {
        let analysis = self.analysis.as_ref()?;
        let rate = analysis.bands.as_ref()?.rate;
        WaveSource::new(WaveBins::Bands(analysis.clone()), rate)
    }

    fn fine(&self, s: &State, deck: Deck) -> Option<WaveSource> {
        let bins = s.practise.spectra[deck.index()].clone()?;
        let block = audio::DEFAULT_SAMPLE_RATE / 1000;
        let rate = f64::from(audio::DEFAULT_SAMPLE_RATE) / f64::from(block);
        WaveSource::new(WaveBins::Fine(bins), rate)
    }

    fn overview(&self, s: &State) -> Option<WaveSource> {
        let bins = s.overviews.get(&self.track)?.clone();
        let rate = bins.len() as f64 / self.duration.max(0.001);
        WaveSource::new(WaveBins::Overview(bins), rate)
    }

    fn bars(&self, phrase: &AnalysisPhrase) -> u32 {
        ((phrase.end - phrase.start) / self.bar_sec).round().max(1.0) as u32
    }
}

fn phrase_index(phrases: &[AnalysisPhrase], t: f64) -> usize {
    phrases
        .partition_point(|p| p.end <= t)
        .min(phrases.len().saturating_sub(1))
}

fn cue_color(phrases: &[AnalysisPhrase], t: f64) -> Color {
    phrases
        .get(phrase_index(phrases, t))
        .map_or_else(cue_amber, |p| section_tone(&p.label).in_active)
}

fn downbeats(analysis: &Analysis) -> Vec<f64> {
    analysis
        .beats
        .iter()
        .filter(|b| b.beat == 1)
        .map(|b| b.time)
        .collect()
}

#[derive(Clone, Copy)]
struct Lane {
    len: f32,
    across: f32,
    vertical: bool,
}

impl Lane {
    fn rect(self, p: f32, a: f32, along: f32, across: f32) -> [f32; 4] {
        if self.vertical {
            [a, self.len - p - along, across, along]
        } else {
            [p, a, along, across]
        }
    }
}

#[derive(Clone, Copy)]
enum ColumnPaint {
    Section(SectionTone, bool),
    Bands,
    Spectrum,
}

fn column_paint(color: WaveColor, phrases: &[AnalysisPhrase], t: f64, current: Option<usize>) -> ColumnPaint {
    match color {
        WaveColor::Bands => ColumnPaint::Bands,
        WaveColor::Sections if !phrases.is_empty() => {
            let i = phrase_index(phrases, t);
            ColumnPaint::Section(
                section_tone(&phrases[i].label),
                current.is_none_or(|c| c == i),
            )
        }
        WaveColor::Sections | WaveColor::Spectrum => ColumnPaint::Spectrum,
    }
}

fn paint_column(
    shape: Shape,
    lane: Lane,
    p: f32,
    mid: f32,
    height: f32,
    levels: [f32; 3],
    punch: f32,
    paint: ColumnPaint,
) -> Shape {
    let bar = |shape: Shape, h: f32, color: Color| {
        shape.rect(lane.rect(p, mid - h, 1.0, h * 2.0), color)
    };
    match paint {
        ColumnPaint::Section(tone, active) => {
            let (outer, inner) = if active {
                (tone.out_active, tone.in_active)
            } else {
                (tone.out_inactive, tone.in_inactive)
            };
            let shape = bar(shape, height, outer);
            bar(shape, height * (0.16 + 0.62 * punch), inner)
        }
        ColumnPaint::Bands => {
            let [low, mids, high] = [levels[0] * 1.9, levels[1] * 1.15, levels[2] * 2.6];
            let top = low.max(mids).max(high).max(0.00001);
            let shape = bar(shape, height * (low / top).max(0.3), srgb_color(22, 96, 255));
            let shape = bar(
                shape,
                height * mids / top * (0.5 + 0.4 * punch),
                srgb_alpha(255, 150, 38, 0.92),
            );
            bar(
                shape,
                height * high / top * (0.3 + 0.5 * punch),
                srgb_alpha(246, 247, 250, 0.95),
            )
        }
        ColumnPaint::Spectrum => {
            let (color, brightness) = crate::kit::spectrum_color(levels);
            let shape = bar(shape, height, color.alpha(0.96));
            bar(
                shape,
                height * (0.24 + 0.5 * brightness),
                color.mix(ink(), 0.25 + 0.5 * brightness).alpha(0.96),
            )
        }
    }
}

struct LaneScene {
    deck: Deck,
    vertical: bool,
    options: WaveOptions,
    position: f64,
    loaded: Option<LoadedDeck>,
    source: Option<WaveSource>,
    cue: f64,
    hot_cues: [Option<f64>; 8],
    loop_range: Option<(f64, f64)>,
    loop_pending: Option<f64>,
}

#[derive(Clone, Copy)]
struct LaneScale {
    pps: f64,
    offset: f64,
    playhead: f32,
}

impl LaneScale {
    fn x(self, t: f64) -> f32 {
        (t * self.pps - self.offset) as f32
    }

    fn time(self, x: f32) -> f64 {
        (f64::from(x) + self.offset) / self.pps
    }
}

fn pixels_per_second(bars: f64, bar_sec: f64) -> f64 {
    LANE_WIDTH / (bars * bar_sec)
}

impl LaneScene {
    fn new(s: &State, deck: Deck, snap: &LiveEngineSnapshot, vertical: bool) -> Self {
        let d = &snap.decks[deck.index()];
        let loaded = loaded_deck(s, deck, snap);
        let source = loaded
            .as_ref()
            .and_then(|l| l.fine(s, deck).or_else(|| l.bands()));
        Self {
            deck,
            vertical,
            options: s.practise.prefs.wave.clone(),
            position: d.position_sec,
            loaded,
            source,
            cue: d.cue_sec,
            hot_cues: d.hot_cues,
            loop_range: d.loop_range.filter(|_| d.loop_active),
            loop_pending: d.loop_pending_in,
        }
    }

    fn scale(&self, len: f32) -> LaneScale {
        let bar_sec = self.loaded.as_ref().map_or(2.0, |l| l.bar_sec);
        let pps = pixels_per_second(self.options.bars, bar_sec);
        let head = if self.vertical { VERTICAL_HEAD } else { self.options.head };
        let playhead = (len * head).round();
        LaneScale {
            pps,
            offset: (self.position * pps).round() - f64::from(playhead),
            playhead,
        }
    }

    fn paint(&self, w: f32, h: f32) -> Shape {
        let mut shape = Shape::new().view_box(w, h).rect([0.0, 0.0, w, h], well());
        let lane = if self.vertical {
            Lane { len: h, across: w, vertical: true }
        } else {
            Lane { len: w, across: h, vertical: false }
        };
        if lane.len <= 2.0 || lane.across <= HEADER {
            return shape;
        }
        let scale = self.scale(lane.len);
        let head = scale.playhead;
        let Some(loaded) = &self.loaded else {
            return shape.rect(lane.rect(head - 1.0, 0.0, 2.0, lane.across), Color::WHITE.alpha(0.22));
        };
        let first_deck = self.deck == Deck::One;
        let body = lane.across - HEADER;
        let phrases = loaded.phrases();
        let current = loaded
            .analysis
            .as_ref()
            .and_then(|a| section_at(a, self.position))
            .map(|(i, _)| i);

        if let Some(analysis) = &loaded.analysis {
            let sub_beats = scale.pps * loaded.bar_sec >= 26.0;
            let from = analysis.beats.partition_point(|b| b.time < scale.time(0.0));
            let until = scale.time(lane.len);
            for beat in analysis.beats[from..].iter().take_while(|b| b.time < until) {
                let p = scale.x(beat.time).round();
                if beat.beat == 1 {
                    shape = shape.rect(
                        lane.rect(p, 0.0, 1.0, lane.across),
                        srgb_alpha(236, 204, 74, 0.62),
                    );
                } else if sub_beats {
                    shape = shape.rect(lane.rect(p, HEADER, 1.0, body), Color::WHITE.alpha(0.11));
                }
            }
        }

        if let Some(source) = &self.source {
            let mid = HEADER + body * 0.5;
            let half = body * 0.5 - 5.0;
            for p in 0..lane.len.ceil() as usize {
                let p = p as f32;
                let (from, to) = (scale.time(p), scale.time(p + 1.0));
                if from < 0.0 || from >= loaded.duration {
                    continue;
                }
                let Some(levels) = source.levels(from, to) else {
                    continue;
                };
                let amp = source.amplitude(levels);
                if amp < 0.012 {
                    continue;
                }
                let paint = column_paint(self.options.color, phrases, from, current);
                shape = paint_column(shape, lane, p, mid, amp * half, levels, amp, paint);
            }
        }

        if self.options.tags {
            let a = if first_deck { 0.0 } else { lane.across - 2.0 };
            for (i, phrase) in phrases.iter().enumerate() {
                let from = scale.x(phrase.start).max(0.0);
                let to = scale.x(phrase.end).min(lane.len);
                let tone = section_tone(&phrase.label);
                let color = if current == Some(i) { tone.out_active } else { tone.out_inactive };
                shape = shape.rect(lane.rect(from, a, to - from, 2.0), color);
            }
        }

        if self.options.vocals
            && let Some(brain) = loaded.analysis.as_ref().and_then(|a| a.track_brain.as_ref())
        {
            let color = srgb_alpha(0xd8, 0x45, 0xc8, 0.72);
            let first = (scale.time(0.0).max(0.0) * VOCAL_RATE) as usize;
            for (frame, level) in brain.vocal_curve_6hz.iter().enumerate().skip(first) {
                let from = scale.x(frame as f64 / VOCAL_RATE).max(0.0);
                if from >= lane.len {
                    break;
                }
                let to = scale.x((frame + 1) as f64 / VOCAL_RATE).min(lane.len);
                let height = f32::from(*level) / 255.0 * 3.0;
                if height < 0.6 {
                    continue;
                }
                let a = if first_deck { lane.across - height } else { 0.0 };
                shape = shape.rect(lane.rect(from, a, to - from, height), color);
            }
        }

        let marker = ink().alpha(0.9);
        if let Some((start, end)) = self.loop_range {
            let (from, to) = (scale.x(start), scale.x(end));
            shape = shape
                .rect(
                    lane.rect(from, HEADER, to - from, body),
                    srgb_alpha(244, 245, 249, 0.13),
                )
                .rect(lane.rect(from, HEADER, 1.5, body), marker)
                .rect(lane.rect(to - 1.5, HEADER, 1.5, body), marker);
        } else if let Some(start) = self.loop_pending {
            shape = shape.rect(lane.rect(scale.x(start), HEADER, 1.5, body), marker);
        }

        let cue = scale.x(self.cue);
        let across = lane.across;
        shape = shape.fill(
            if self.vertical {
                let y = lane.len - cue;
                [[across, y], [across - 8.0, y - 5.0], [across - 8.0, y + 5.0]]
            } else {
                [[cue, across - 9.0], [cue - 6.0, across - 1.0], [cue + 6.0, across - 1.0]]
            },
            ink(),
        );
        for t in self.hot_cues.into_iter().flatten() {
            shape = shape.rect(
                lane.rect(scale.x(t), HEADER, 1.5, body),
                cue_color(phrases, t),
            );
        }

        shape = shape
            .rect(lane.rect(head - 2.5, 0.0, 5.0, across), Color::BLACK.alpha(0.7))
            .rect(lane.rect(head - 1.0, 0.0, 2.0, across), Color::WHITE);
        if first_deck && !self.vertical {
            shape = shape.fill(
                [[head, 9.0], [head - 6.0, 0.0], [head + 6.0, 0.0]],
                Color::WHITE,
            );
        }
        shape
    }

    fn labels(&self, len: f32) -> Vec<El> {
        let mut labels = Vec::new();
        let Some(loaded) = &self.loaded else {
            return labels;
        };
        let scale = self.scale(len);
        let phrases = loaded.phrases();
        let place = |label: El, p: f32| {
            if self.vertical {
                label.absolute(3.0, len - p - 14.5)
            } else {
                label.absolute(p, 1.5)
            }
        };

        if let Some(analysis) = &loaded.analysis {
            let bars = downbeats(analysis);
            let starts: Vec<usize> = phrases
                .iter()
                .map(|p| bars.partition_point(|t| *t < p.start - loaded.bar_sec * 0.5))
                .collect();
            let origin = starts.first().copied().unwrap_or(0) as i64;
            let bar_px = scale.pps * loaded.bar_sec;
            let every = if bar_px < 13.0 {
                4
            } else if bar_px < 26.0 {
                2
            } else {
                1
            };
            let first = bars.partition_point(|t| scale.x(*t) < -40.0);
            let mut free = f32::MIN;
            for (b, time) in bars.iter().enumerate().skip(first) {
                let p = scale.x(*time) + 4.0;
                if p >= len {
                    break;
                }
                let section = starts.partition_point(|start| *start <= b).checked_sub(1);
                let in_section = section.map(|i| b - starts[i]);
                let tag = section.filter(|_| self.options.tags && in_section == Some(0));
                let number = match in_section {
                    Some(k) if self.options.nums == BarNums::Section => k as i64 + 1,
                    Some(_) => b as i64 - origin + 1,
                    None if starts.is_empty() => b as i64 + 1,
                    None => b as i64 - origin,
                };
                if p < free || (tag.is_none() && number.rem_euclid(every) != 1 % every) {
                    continue;
                }
                let number = number.to_string();
                let width = number.len() as f32 * 6.4;
                labels.push(place(
                    el().h(13.0).center().child(
                        text(number)
                            .font(TextStyle::new(10.0, 650.0).lh(13.0).features("'tnum' 1"))
                            .color(srgb_alpha(214, 217, 226, 0.82)),
                    ),
                    p,
                ));
                free = p + if self.vertical { 14.0 } else { width + 4.0 };
                if let Some(i) = tag {
                    let tone = section_tone(&phrases[i].label);
                    let name = display_section_name(&phrases[i].label);
                    let extent = if self.vertical { 15.0 } else { name.chars().count() as f32 * 5.0 + 8.0 };
                    let at = if self.vertical { p + 15.0 } else { p + width + 4.0 };
                    labels.push(place(pill(name, tone.tag_fg, tone.tag_bg), at));
                    free = at + extent;
                }
            }
        }

        for (name, t) in HOT_CUES.into_iter().zip(self.hot_cues) {
            let Some(t) = t else { continue };
            let p = scale.x(t);
            if p < 0.0 || p > len {
                continue;
            }
            let label = pill(name.into(), srgb_color(0x0b, 0x0b, 0x0d), cue_color(phrases, t));
            labels.push(if self.vertical {
                label.pin(None, Some(len - p - 15.0), Some(3.0), None)
            } else {
                label.pin(Some(p + 3.0), None, None, Some(3.0))
            });
        }
        labels
    }
}

fn pill(label: String, fg: Color, bg: Color) -> El {
    row().h(13.0).px(3.0).radius(3.0).fill(bg).center().child(
        text(label)
            .font(TextStyle::new(10.0, 700.0).lh(13.0))
            .color(fg),
    )
}

fn seek_to(s: &mut State, deck: Deck, t: f64) {
    ensure_engine(s).seek(deck, t);
    publish_live_state(s);
}

fn wave_lane(s: &State, deck: Deck, snap: &LiveEngineSnapshot, vertical: bool) -> El {
    let scene = LaneScene::new(s, deck, snap, vertical);
    let key = format!("wave-lane-{}", deck.number());
    let size = memo::layout_size(&key);
    let labels = size.map_or_else(Vec::new, |[w, h]| scene.labels(if vertical { h } else { w }));
    let track = scene.loaded.as_ref().map(|l| (l.duration, l.bar_sec));
    let mut lane = el()
        .key(key)
        .label(format!("Deck {} waveform", deck.number()))
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .clip_rounded(0.0)
        .child(
            canvas_with(move |[w, h], _| scene.paint(w, h))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full(),
        )
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .inert()
                .children(labels),
        )
        .on_wheel(|s: &mut State, e, _| {
            let wave = &mut s.practise.prefs.wave;
            wave.bars = (wave.bars * (f64::from(e.dy) * 0.002).exp()).clamp(1.0, 64.0);
            save_prefs(s);
            true
        })
        .on_double_press(|s: &mut State| {
            s.practise.prefs.wave.bars = DEFAULT_BARS;
            save_prefs(s);
        })
        .on_payload_drop_as(move |s: &mut State, dragged: &DeckDragTrack, _, _| {
            engine::load_deck(s, deck, dragged.0, None);
        });
    if let Some((duration, bar_sec)) = track {
        lane = lane
            .cursor(if vertical { Cursor::ResizeNs } else { Cursor::ResizeEw })
            .on_drag(move |s: &mut State, drag, _| match drag.phase {
                Phase::Down => {
                    drag.data = current_snapshot(s).decks[deck.index()].position_sec as f32;
                }
                Phase::Move => {
                    let travel = if vertical { -drag.dy } else { drag.dx };
                    let pps = pixels_per_second(s.practise.prefs.wave.bars, bar_sec);
                    let t = f64::from(drag.data) - f64::from(travel) / pps;
                    seek_to(s, deck, t.clamp(0.0, duration));
                }
                Phase::Up if drag.cancelled() => seek_to(s, deck, f64::from(drag.data)),
                Phase::Up => {}
            });
    }
    lane
}

pub(super) fn waves_container(s: &State, snap: &LiveEngineSnapshot, vertical: bool) -> El {
    let lay = &s.practise.prefs.layout;
    let first = wave_lane(s, Deck::One, snap, vertical);
    let second = wave_lane(s, Deck::Two, snap, vertical);
    let lanes = if vertical {
        row()
            .w(208.0)
            .h_full()
            .child(first)
            .child(el().w(1.0).h_full().fill(line2()))
            .child(second)
    } else {
        let lanes = col()
            .child(first)
            .child(el().h(1.0).w_full().fill(line2()))
            .child(second);
        if lay.effective_pos() == WavePos::Middle {
            let narrow = lay.pads_visible(s.practise.show_controls) && lay.jog != JogStyle::None;
            lanes
                .w(if narrow { 252.0 } else { 520.0 })
                .h_full()
                .px(1.0)
                .border_sides([0.0, 1.0, 0.0, 1.0], line())
        } else {
            lanes.w_full().h(170.0)
        }
    };
    let open = s.practise.popover == Some(PopoverKind::WaveOptions);
    lanes.key("deck-waves").fill(well()).child(
        clickable(
            el().size(32.0, 32.0)
                .pin(None, None, Some(8.0), Some(8.0))
                .center()
                .radius(6.0)
                .fill(if open { ctl_h() } else { srgb_alpha(30, 31, 36, 0.86) })
                .hover_fill(ctl_h())
                .focus_ring(2.0, 1.0, ink())
                .help("Waveform options")
                .child(icon("more", 16.0, if open { ink() } else { sec() })),
            "Waveform options",
            "open-wave-options",
            |s| toggle_popover(s, PopoverKind::WaveOptions),
        ),
    )
}

fn paint_overview(
    source: Option<&WaveSource>,
    phrases: &[AnalysisPhrase],
    color: WaveColor,
    duration: f64,
    w: f32,
    h: f32,
) -> Shape {
    let mut shape = Shape::new().view_box(w, h).rect([0.0, 0.0, w, h], well());
    if w <= 2.0 || duration <= 0.0 {
        return shape;
    }
    let lane = Lane { len: w, across: h, vertical: false };
    let mid = h * 0.5;
    if let Some(source) = source {
        let step = duration / f64::from(w);
        for x in 0..w.ceil() as usize {
            let from = x as f64 * step;
            let Some(levels) = source.levels(from, from + step) else {
                break;
            };
            let amp = source.amplitude(levels).powf(1.25) * 1.3;
            if amp < 0.01 {
                continue;
            }
            let paint = column_paint(color, phrases, from, None);
            shape = paint_column(
                shape,
                lane,
                x as f32,
                mid,
                amp.min(1.0) * (mid - 2.0),
                levels,
                0.42,
                paint,
            );
        }
    }
    for minute in 1..=(duration / 60.0) as u32 {
        let x = (f64::from(minute) * 60.0 / duration) as f32 * w;
        shape = shape.rect([x, 0.0, 1.0, 3.0], ink().alpha(0.5));
    }
    shape
}

pub(super) fn deck_overview(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let key = format!("deck-{}-overview", deck.number());
    let base = el().key(key.clone()).h(26.0).w_full().clip_rounded(2.0).fill(well());
    let Some(loaded) = loaded_deck(s, deck, snap).filter(|l| l.duration > 0.0) else {
        return base;
    };
    let d = snap.decks[deck.index()];
    let duration = loaded.duration;
    let color = s.practise.prefs.wave.color;
    let source = loaded
        .bands()
        .or_else(|| loaded.overview(s))
        .or_else(|| loaded.fine(s, deck));
    let version = (
        loaded.track,
        duration.to_bits(),
        color as u8,
        loaded.analysis.as_ref().map(|a| Arc::as_ptr(a) as usize),
        source.as_ref().map(|s| s.bins.address()),
    );
    let analysis = loaded.analysis.clone();
    let wave = memo(format!("{key}-wave"), version, move || {
        canvas_with(move |[w, h], _| {
            let phrases = analysis.as_ref().map_or(&[][..], |a| &a.phrases);
            paint_overview(source.as_ref(), phrases, color, duration, w, h)
        })
        .w_full()
        .h_full()
    });
    let marks = canvas_with(move |[w, h], _| {
        let x = |t: f64| (t / duration) as f32 * w;
        let playhead = x(d.position_sec).clamp(1.0, (w - 1.0).max(1.0));
        let mut shape = Shape::new()
            .view_box(w, h)
            .rect([0.0, 0.0, playhead, h], srgb_alpha(8, 8, 10, 0.5));
        if let Some((start, end)) = d.loop_range.filter(|_| d.loop_active) {
            shape = shape.rect(
                [x(start), 0.0, (x(end) - x(start)).max(2.0), h],
                srgb_alpha(244, 245, 249, 0.25),
            );
        }
        if let Some(brain) = loaded.analysis.as_ref().and_then(|a| a.track_brain.as_ref()) {
            for (t, color) in [
                (brain.automix_in_sec, rb_green()),
                (brain.automix_out_sec, rb_red()),
            ] {
                if t > 0.0 && t < duration {
                    shape = shape.rect([x(t), 0.0, 1.0, h], color.alpha(0.55));
                }
            }
        }
        let triangle = |shape: Shape, t: f64, color: Color| {
            let x = x(t);
            shape.fill([[x, h - 6.0], [x - 4.0, h], [x + 4.0, h]], color)
        };
        shape = triangle(shape, d.cue_sec, ink());
        for t in d.hot_cues.into_iter().flatten() {
            shape = triangle(shape, t, cue_color(loaded.phrases(), t));
        }
        shape
            .rect([playhead - 2.0, 0.0, 4.0, h], Color::BLACK.alpha(0.65))
            .rect([playhead - 1.0, 0.0, 2.0, h], Color::WHITE)
    });
    base.label(format!("Deck {} position", deck.number()))
        .cursor(Cursor::Pointer)
        .child(wave)
        .child(marks.absolute(0.0, 0.0).w_full().h_full())
        .on_drag(move |s: &mut State, drag, _| {
            if drag.phase != Phase::Up && drag.w > 0.0 {
                let t = f64::from((drag.x / drag.w).clamp(0.0, 1.0)) * duration;
                seek_to(s, deck, t);
            }
        })
}

fn chip_label(mode: ChipMode, name: &str, bars: &str, width: f32) -> String {
    let fits = |label: &str| width > label.chars().count() as f32 * 6.2 + 8.0;
    let both = format!("{name} {bars}");
    match mode {
        ChipMode::Both if fits(&both) => both,
        ChipMode::Name | ChipMode::Both if fits(name) => name.into(),
        _ if fits(bars) => bars.into(),
        _ => String::new(),
    }
}

pub(super) fn section_chips(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let key = format!("deck-{}-sections", deck.number());
    let width = memo::layout_size(&key).map_or(680.0, |[w, _]| w);
    let strip = row().key(key.clone()).h(20.0).w_full().gap(2.0).mt(3.0);
    let Some(loaded) = loaded_deck(s, deck, snap) else {
        return strip;
    };
    let track = loaded.track;
    let phrases = loaded.phrases();
    let font = TextStyle::new(10.5, 650.0).lh(14.0);
    if phrases.is_empty() {
        if s.practise.loading_analyses.contains(&track) {
            return strip;
        }
        let analyzing = s.analysis_status.active == Some(track);
        let bar = row().grow(1.0).h(20.0).center().radius(3.0).fill(ctl());
        return strip.child(if analyzing {
            bar.child(text("Analyzing…").font(font).color(mut_fg()))
        } else {
            clickable(
                bar.hover_fill(ctl_h())
                    .focus_ring(2.0, 1.0, ink())
                    .child(text("Analyze").font(font).color(sec())),
                "Analyze",
                format!("deck-{}-analyze", deck.number()),
                move |s| s.enqueue_analysis(&[track]),
            )
        });
    }
    let current = loaded
        .analysis
        .as_ref()
        .and_then(|a| section_at(a, snap.decks[deck.index()].position_sec))
        .map(|(i, _)| i);
    let total: f64 = phrases.iter().map(|p| (p.end - p.start).max(0.0)).sum();
    let room = width - 2.0 * phrases.len().saturating_sub(1) as f32;
    strip.children(phrases.iter().enumerate().map(|(i, phrase)| {
        let weight = (phrase.end - phrase.start).max(0.01) as f32;
        let tone = section_tone(&phrase.label);
        let name = display_section_name(&phrase.label);
        let bars = loaded.bars(phrase).to_string();
        let active = current == Some(i);
        let (fill, hover, fg) = if active {
            (tone.base, tone.base, srgb_color(0x0b, 0x0b, 0x0d))
        } else {
            (
                tone.base.mix(well(), 0.78),
                tone.base.mix(well(), 0.62),
                tone.base.mix(ink(), 0.28),
            )
        };
        let label = chip_label(
            s.practise.prefs.wave.chips,
            &name,
            &bars,
            weight / total.max(0.01) as f32 * room,
        );
        let tooltip = format!("{name}, {bars} bars");
        let start = phrase.start;
        row()
            .key(format!("{key}-{i}"))
            .label(tooltip.clone())
            .role("button")
            .grow(weight)
            .min_w(0.0)
            .h(20.0)
            .center()
            .radius(3.0)
            .clip_rounded(3.0)
            .fill(fill)
            .hover_fill(hover)
            .cursor(Cursor::Pointer)
            .help(tooltip)
            .child(
                text(label)
                    .font(TextStyle::new(10.5, if active { 750.0 } else { 650.0 }).lh(14.0))
                    .color(fg),
            )
            .on_press(move |s: &mut State| seek_to(s, deck, start))
    }))
}

fn jump_stepper(s: &State, deck: Deck) -> El {
    let i = deck.index();
    let step = |glyph: &str, name: &str, id: &str, change: fn(JumpSize) -> JumpSize| {
        clickable(
            el().size(20.0, 24.0)
                .center()
                .radius(6.0)
                .hover_fill(ctl())
                .focus_ring(2.0, 1.0, ink())
                .help(name)
                .child(icon(glyph, 12.0, mut_fg())),
            format!("{name}, deck {}", deck.number()),
            format!("deck-{}-phase-{id}", deck.number()),
            move |s| {
                let ui = &mut s.practise.deck_ui[i];
                ui.jump = change(ui.jump);
            },
        )
    };
    row()
        .center_y()
        .child(step("chevronLeft", "Smaller jump", "smaller", JumpSize::smaller))
        .child(
            row().w(48.0).center().child(
                text(s.practise.deck_ui[i].jump.caption())
                    .font(TextStyle::new(10.0, 700.0).tracking(0.4))
                    .color(sec()),
            ),
        )
        .child(step("chevronRight", "Bigger jump", "bigger", JumpSize::bigger))
}

fn section_countdown(loaded: Option<&LoadedDeck>, position: f64) -> El {
    let cell = col().w(56.0).items_center().gap(4.0);
    let Some((loaded, phrase)) = loaded.and_then(|l| {
        let (_, phrase) = section_at(l.analysis.as_ref()?, position)?;
        Some((l, phrase))
    }) else {
        return cell;
    };
    let left = ((phrase.end - position) / loaded.bar_sec - 0.02).ceil().max(1.0) as u32;
    cell.child(
        text(format!("-{left}"))
            .font(TextStyle::new(14.0, 600.0).features("'tnum' 1"))
            .color(ink()),
    )
    .child(
        text(display_section_name(&phrase.label))
            .font(TextStyle::new(12.5, 650.0))
            .color(section_tone(&phrase.label).text)
            .max_w(56.0)
            .truncate(),
    )
}

pub(super) fn phase_compare_panel(s: &State, snap: &LiveEngineSnapshot) -> El {
    let decks = [Deck::One, Deck::Two].map(|deck| loaded_deck(s, deck, snap));
    let positions = [0, 1].map(|i| snap.decks[i].position_sec);
    let counts = [0, 1].map(|i| section_countdown(decks[i].as_ref(), positions[i]));
    let strip = canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        let mid = w * 0.5;
        let bar_width = f64::from(w) / 16.0;
        let tall = h * 0.5 - 6.0;
        for (i, (loaded, position)) in decks.iter().zip(positions).enumerate() {
            let Some((loaded, analysis)) = loaded
                .as_ref()
                .and_then(|l| Some((l, l.analysis.as_ref()?)))
            else {
                continue;
            };
            let phrases = loaded.phrases();
            for beat in analysis.beats.iter().filter(|b| b.beat == 1) {
                let x = mid + ((beat.time - position) / loaded.bar_sec * bar_width) as f32;
                if x < 0.0 {
                    continue;
                }
                if x > w {
                    break;
                }
                let Some(phrase) = phrases.get(phrase_index(phrases, beat.time + 0.05)) else {
                    shape = shape.rect(
                        [x.round(), if i == 0 { 4.0 + tall * 0.55 } else { h * 0.5 + 2.0 }, 1.0, tall * 0.45],
                        mut_fg(),
                    );
                    continue;
                };
                let starts = (beat.time - phrase.start).abs() < loaded.bar_sec / 8.0;
                let tone = section_tone(&phrase.label);
                let (width, height, color) = if starts {
                    (2.0, tall, tone.in_active)
                } else {
                    (1.0, tall * 0.45, tone.out_inactive)
                };
                let y = if i == 0 { 4.0 + tall - height } else { h * 0.5 + 2.0 };
                shape = shape.rect([x.round(), y, width, height], color);
            }
        }
        shape.rect([mid - 1.0, 0.0, 2.0, h], Color::WHITE)
    });
    let [first, second] = counts;
    col()
        .key("phase-compare")
        .w(336.0)
        .px(1.0)
        .border_sides([0.0, 1.0, 0.0, 1.0], line())
        .child(strip.w_full().h(40.0))
        .child(
            row()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .gap(4.0)
                .child(jump_stepper(s, Deck::One))
                .child(first)
                .child(second)
                .child(jump_stepper(s, Deck::Two)),
        )
}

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
