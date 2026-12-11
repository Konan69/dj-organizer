use std::f32::consts::TAU;
use std::time::Duration;

use audio::{ClipPlan, MixPlan, StudioEngine};
use backend::{Id, loudness_gain::AutoGain};
use rune::{Color, El, ScrollSpec, Shape, TextStyle, Tx, canvas_with, col, el, row, text};

use super::{control, practise, rb_black, rb_sec, srgb_color};
use crate::{ACCENT, BG, INK, LINE, SECONDARY, State, Tab, clickable, kit};

#[derive(Default)]
pub(super) struct Challenge {
    pub study: bool,
    track: Option<Id>,
    times: Vec<f64>,
    analysis: Option<std::sync::Arc<backend::analysis::Analysis>>,
    error: Option<String>,
    hits: [Option<i32>; 8],
    best: std::collections::HashMap<Id, usize>,
    finished: bool,
}

const WINDOW: i32 = 110;

impl Challenge {
    fn score(&self) -> usize {
        self.hits.iter().flatten().filter(|ms| ms.abs() <= WINDOW).count()
    }

    fn strike(&mut self, position: f64) {
        if let Some((i, ms)) = self
            .times
            .iter()
            .skip(1)
            .enumerate()
            .map(|(i, t)| (i, ((position - t) * 1000.0).round() as i32))
            .min_by_key(|(_, ms)| ms.abs())
            && ms.abs() <= 300
            && self.hits[i].is_none()
        {
            self.hits[i] = Some(ms);
        }
    }
}

fn pick(s: &mut State, next: bool) {
    let Some(data) = &s.data else { return };
    let game = &mut s.learn.game;
    let playable = |id: &Id| s.facts.get(id).is_some_and(|f| f.beat_source.is_some());
    let mut pool = data.tracks.iter().map(|t| t.id).filter(playable);
    let first = pool.clone().next();
    let track = if next {
        pool.find(|&id| Some(id) == game.track);
        pool.next().or(first)
    } else {
        crate::views::set::draft(s)
            .and_then(|d| d.track_ids.iter().copied().find(playable))
            .or(first)
    };
    let Some(id) = track else { return };
    if s.learn.game.track == Some(id) {
        return;
    }
    s.learn.game = Challenge {
        track: Some(id),
        best: std::mem::take(&mut s.learn.game.best),
        ..Challenge::default()
    };
    s.request(
        move |b| b.analysis(id),
        move |s, result| {
            let g = &mut s.learn.game;
            if g.track != Some(id) {
                return;
            }
            match result {
                Ok(a) => {
                    let times: Vec<_> = a.beats.iter().filter(|b| b.beat == 1).map(|b| b.time).take(9).collect();
                    if times.len() == 9 {
                        g.times = times;
                        g.analysis = Some(std::sync::Arc::new(a));
                    } else {
                        g.error = Some("This grid is too short. Try another track.".into());
                    }
                }
                Err(e) => g.error = Some(e),
            }
        },
    );
}

fn start(s: &mut State) {
    if practise::decks_context(s).iter().flatten().any(|d| d.playing) || practise::recording_secs(s).is_some() {
        s.notice = Some("Stop recording and pause both decks before starting a round.".into());
        return;
    }
    let Some(id) = s.learn.game.track else { return };
    let Some(path) = s
        .backend
        .as_ref()
        .and_then(|b| b.audio_path(id))
        .filter(|p| p.is_file())
    else {
        s.notice = Some("Audio unavailable. Choose another track.".into());
        return;
    };
    practise::connect_controller(s);
    s.player.pause();
    let g = &mut s.learn.game;
    g.hits = [None; 8];
    g.finished = false;
    let mut clip = StudioEngine::new();
    clip.load(MixPlan {
        clips: vec![ClipPlan {
            track: id,
            path,
            start: 0.0,
            source_start: 0.0,
            rate: 1.0,
            bpm: None,
            end: g.times[8] + 0.45,
            gain: AutoGain::UNITY,
        }],
        ..MixPlan::default()
    });
    clip.play(g.times[0]);
    s.learn.playback = Some(clip);
}

pub(crate) fn tap(s: &mut State) -> bool {
    if s.tab == Tab::Learn
        && !s.learn.game.study
        && let Some(clip) = &s.learn.playback
        && clip.playing()
    {
        s.learn.game.strike(clip.position());
        return true;
    }
    false
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.tab != Tab::Learn {
        return false;
    }
    if !s.learn.game.study && s.learn.game.track.is_none() && !s.facts_loading {
        pick(s, false);
        return s.learn.game.track.is_some();
    }
    let Some(clip) = &s.learn.playback else { return false };
    if clip.playing() {
        tx.wake_after(Duration::from_millis(16));
        return true;
    }
    let g = &mut s.learn.game;
    if g.study {
        return false;
    }
    if g.times.len() != 9 {
        return false;
    }
    if let Some(issue) = clip.issue() {
        s.notice = Some(issue);
    } else if clip.position() >= g.times[8] {
        g.finished = true;
        let score = g.score();
        if let Some(id) = g.track {
            let best = g.best.entry(id).or_default();
            *best = (*best).max(score);
        }
    }
    s.learn.playback = None;
    true
}

fn sleeve(s: &State, id: Id, phase: f32) -> El {
    let disc = canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        let point = |angle: f32, radius: f32| [w * 0.5 + radius * angle.cos(), h * 0.5 + radius * angle.sin()];
        let arc = |r: f32, a: f32, b: f32| {
            (0..=96)
                .map(|i| point(a + (b - a) * i as f32 / 96.0, r))
                .collect::<Vec<_>>()
        };
        shape = shape.fill(arc(111.0, 0.0, TAU), rb_black());
        for i in 0..26 {
            let r = 44.0 + i as f32 * 2.5;
            shape = shape
                .stroke(
                    arc(r, 0.0, TAU),
                    1.0,
                    Color::WHITE.alpha(if i % 6 == 0 { 0.24 } else { 0.10 }),
                )
                .stroke(arc(r, -1.12, -0.58), 1.0, Color::WHITE.alpha(0.20));
        }
        shape
            .fill(arc(41.0, 0.0, TAU), ACCENT)
            .fill(arc(6.0, 0.0, TAU), rb_black())
            .stroke([point(phase, 83.0), point(phase, 108.0)], 4.0, INK)
    })
    .size(224.0, 224.0);
    el().size(354.0, 228.0)
        .child(el().absolute(130.0, 2.0).child(disc))
        .child(
            el().absolute(0.0, 0.0)
                .size(228.0, 228.0)
                .clip_rounded(10.0)
                .child(kit::cover(s, id, 228.0)),
        )
}

pub(super) fn view(s: &State) -> El {
    let g = &s.learn.game;
    let Some(id) = g.track else {
        return col()
            .grow(1.0)
            .center()
            .gap(12.0)
            .child(text("Catch the one").font(TextStyle::new(36.0, 700.0)).color(INK))
            .child(text("Analyze a track in Library to play an eight-bar round.").color(SECONDARY))
            .child(control("Library", "library", true, "learn-library", |s| {
                crate::switch_tab(s, Tab::Library)
            }));
    };
    let track = s.data.as_ref().and_then(|data| data.tracks.iter().find(|t| t.id == id));
    let title = track.map_or("Unknown track", |t| t.name());
    let artist = track.and_then(|t| t.artist.as_deref()).unwrap_or("");
    let tempo = s.facts.get(&id).and_then(|f| f.bpm);
    let bpm = crate::keys::bpm(tempo);
    let running = s.learn.playback.is_some();
    let pos = s.learn.playback.as_ref().map_or(0.0, StudioEngine::position);
    let beat = g
        .times
        .windows(2)
        .find(|w| pos >= w[0] && pos < w[1])
        .map(|w| ((pos - w[0]) / (w[1] - w[0])) as f32)
        .unwrap_or(0.0);
    let success = srgb_color(118, 222, 169);

    let beat_index = g.analysis.as_ref().and_then(|a| {
        let i = a.beats.partition_point(|b| b.time <= pos).checked_sub(1)?;
        Some(a.beats[i].beat)
    });
    let mut rack = row().gap(8.0).h(74.0);
    for (i, hit) in g.hits.iter().enumerate() {
        let time = g.times.get(i + 1).copied().unwrap_or_default();
        let current = running && pos >= g.times[i] && pos < time;
        let (label, color) = match hit {
            Some(ms) if ms.abs() <= 35 => ("Perfect".into(), success),
            Some(ms) => (
                format!("{} ms {}", ms.abs(), if *ms < 0 { "early" } else { "late" }),
                if ms.abs() <= WINDOW { success } else { ACCENT },
            ),
            None if g.finished || running && pos > time + 0.30 => ("Miss".into(), ACCENT),
            _ => (String::new(), if current { INK } else { SECONDARY }),
        };
        rack = rack.child(
            col()
                .center()
                .grow(1.0)
                .min_w(0.0)
                .radius(9.0)
                .gap(2.0)
                .border(1.0, if current { INK } else { LINE })
                .fill(if label.is_empty() && !current {
                    crate::CONTROL
                } else {
                    color.alpha(0.16)
                })
                .child(
                    text((i + 1).to_string())
                        .font(TextStyle::new(24.0, 700.0).features("'tnum' 1"))
                        .color(color),
                )
                .child(text(label).font(TextStyle::new(12.0, 650.0)).color(color)),
        );
    }
    let hits = g.score();
    let mut actions = row().center_y().gap(12.0);
    if running {
        actions = actions.child(control("Stop", "pause", false, "stop-round", |s| {
            s.learn.playback = None;
            s.learn.game.hits = [None; 8];
        }));
    } else {
        if g.times.len() == 9 {
            actions = actions.child(control(
                if g.finished { "Play again" } else { "Start round" },
                "play",
                true,
                "start-round",
                start,
            ));
        }
        actions = actions.child(control("Next track", "skipFwd", false, "next-round", |s| pick(s, true)));
    }
    let instruction = if let Some(error) = &g.error {
        error.clone()
    } else if g.finished {
        let offsets: Vec<_> = g.hits.iter().flatten().copied().collect();
        if offsets.is_empty() {
            "Listen for the kick that starts each bar. Try again.".into()
        } else {
            let avg = offsets.iter().map(|v| v.abs()).sum::<i32>() / offsets.len() as i32;
            format!("{} on time. Your taps were off by {} ms on average.", hits, avg)
        }
    } else if running {
        if pos < g.times[1] {
            "Listen for the next one.".into()
        } else {
            format!("{hits} on time    /    Tap the first beat of each bar.")
        }
    } else {
        "Listen for one bar. Then tap Space on the first beat of the next eight.".into()
    };
    let mut pulse = row().gap(8.0).h(38.0);
    for i in 0..4 {
        let on = running && beat_index == Some(i + 1);
        let tint = if i == 0 { success } else { INK };
        pulse = pulse.child(
            row()
                .center()
                .grow(1.0)
                .radius(5.0)
                .fill(if on { tint } else { tint.alpha(0.1) })
                .child(
                    text(if i == 0 { "ONE".into() } else { (i + 1).to_string() })
                        .font(TextStyle::new(14.0, 700.0))
                        .color(if on { BG } else { tint }),
                ),
        );
    }
    let mut panel = col()
        .gap(12.0)
        .px(40.0)
        .py(20.0)
        .child(
            row()
                .center_y()
                .gap(18.0)
                .child(
                    text(title)
                        .font(TextStyle::new(18.0, 700.0))
                        .color(INK)
                        .truncate()
                        .shrink(),
                )
                .child(text(artist).color(SECONDARY).truncate().shrink())
                .child(el().grow(1.0))
                .child(
                    text(format!("{bpm} BPM"))
                        .font(TextStyle::new(16.0, 650.0))
                        .color(INK),
                ),
        )
        .children(g.analysis.as_ref().map(|a| {
            let time = if running { pos } else { g.times[2] };
            practise::zoomed_wave_lane(
                Some(a.clone()),
                s.overviews.get(&id).cloned(),
                time,
                a.duration,
                tempo.unwrap_or(a.beats[0].bpm),
                80.0,
                0.0,
                4.0,
            )
        }))
        .children(running.then_some(pulse))
        .children((running || g.finished).then_some(rack));
    if running {
        panel = panel.child(clickable(
            row().h(54.0).center().radius(8.0).fill(success).child(
                text(if practise::flx4_connected(s) {
                    "Tap   /   Space or hot cue 1"
                } else {
                    "Tap   /   Space"
                })
                .font(TextStyle::new(16.0, 700.0))
                .color(rb_black()),
            ),
            "Tap the downbeat",
            "tap-downbeat",
            |s| {
                tap(s);
            },
        ));
    } else if g.finished {
        panel = panel.child(
            row()
                .gap(20.0)
                .center_y()
                .child(text("Within 35 ms is perfect. Within 110 ms counts.").color(rb_sec()))
                .child(el().grow(1.0))
                .child(
                    text(format!(
                        "Best this session    {} / 8",
                        g.best.get(&id).map_or("—".into(), |v| v.to_string())
                    ))
                    .font(TextStyle::new(14.0, 650.0))
                    .color(success),
                ),
        );
    }
    let headline = if g.finished {
        format!("{hits} / 8")
    } else if running && pos < g.times[1] {
        "Count in".into()
    } else if running {
        format!(
            "Bar {} of 8",
            g.times.iter().skip(1).filter(|&&t| t <= pos).count().max(1)
        )
    } else {
        "Catch the one".into()
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .fill(BG)
        .child(
            row()
                .px(40.0)
                .py(24.0)
                .center_y()
                .gap(36.0)
                .radial_gradient(
                    [0.81, 0.22],
                    [560.0, 460.0],
                    [(0.0, s.covers.accent(id).unwrap_or(BG).alpha(0.25)), (1.0, Color::TRANSPARENT)],
                )
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(18.0)
                        .child(
                            text(headline)
                                .font(TextStyle::new(38.0, 700.0).tracking(-0.8))
                                .color(INK),
                        )
                        .child(
                            text(instruction)
                                .font(TextStyle::new(17.0, 550.0))
                                .color(SECONDARY).wrap(),
                        )
                        .child(actions),
                )
                .child(sleeve(s, id, beat * TAU - 0.85)),
        )
        .child(panel)
}
