use std::f32::consts::TAU;
use std::sync::Arc;
use std::time::Duration;

use audio::{ClipPlan, MixPlan, StudioEngine, live::LiveEngineSnapshot};
use backend::analysis::Analysis;
use backend::{Id, loudness_gain::AutoGain};
use rune::{Color, El, ScrollSpec, Shape, TextStyle, Tx, canvas_with, col, el, row, text};

use super::{control, practise, rb_black, srgb_color};
use crate::{ACCENT, BG, INK, SECONDARY, State, Tab, kit};

#[derive(Default)]
pub(super) struct Challenge {
    pub study: bool,
    pair: Option<[Id; 2]>,
    cues: Option<[f64; 2]>,
    error: Option<String>,
    alternate: bool,
    change: f64,
    analyses: Option<[Arc<Analysis>; 2]>,
    short: Option<f64>,
    step: Option<Step>,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Listen,
    Rewind,
    Lead,
    Switch,
    Finish,
    ListenBack,
}

fn entry(a: &Analysis) -> Option<f64> {
    a.phrases
        .iter()
        .find(|p| {
            let label = p.label.to_lowercase();
            p.start > 0.0 && (label.contains("drop") || label.contains("chorus"))
        })
        .map(|p| p.start)
        .or_else(|| a.cues.first().map(|c| c.time))
}

fn position_pair(
    a: &Analysis,
    b: &Analysis,
    out: Option<f64>,
    incoming: Option<f64>,
) -> ([f64; 2], f64, Option<f64>) {
    let change = out
        .or_else(|| entry(a))
        .filter(|t| *t > 0.0)
        .or_else(|| a.beats.iter().filter(|b| b.beat == 1).nth(8).map(|b| b.time))
        .unwrap_or(a.duration);
    let lead = a
        .beats
        .iter()
        .rev()
        .filter(|beat| beat.beat == 1 && beat.time < change - 0.05)
        .take(8)
        .last()
        .map_or((change - 8.0).max(0.0), |beat| beat.time);
    let cue = incoming
        .or_else(|| entry(b))
        .or_else(|| b.beats.iter().find(|beat| beat.beat == 1).map(|b| b.time));
    let short = a
        .beats
        .iter()
        .rev()
        .filter(|beat| beat.beat == 1 && beat.time < change - 0.05)
        .nth(1)
        .filter(|beat| beat.time > lead)
        .map(|beat| beat.time);
    ([lead, cue.unwrap_or(0.0)], change, short)
}

fn pick(s: &mut State) {
    let Some(data) = &s.data else { return };
    let decks = practise::decks_context(s);
    let loaded = decks[0]
        .as_ref()
        .zip(decks[1].as_ref())
        .map(|(a, b)| [a.track_id, b.track_id]);
    let draft = crate::views::set::draft(s);
    let mut tracks = data
        .tracks
        .iter()
        .filter(|t| s.facts.get(&t.id).is_some_and(|f| f.beat_source.is_some()));
    let Some(pair) = loaded
        .or_else(|| draft?.track_ids.first_chunk::<2>().copied())
        .or_else(|| Some([tracks.next()?.id, tracks.next()?.id]))
    else {
        return;
    };
    let mix = draft.and_then(|d| d.transitions.get(&format!("{}:{}", pair[0], pair[1])));
    let out = mix.and_then(|m| m.mix_out.as_ref().map(|p| p.time));
    let entry = mix.and_then(|m| m.mix_in.as_ref().map(|p| p.time));
    if s.learn.game.pair != Some(pair) {
        s.learn.game.alternate = false;
    }
    s.learn.game.pair = Some(pair);
    s.learn.game.analyses = None;
    s.learn.game.cues = None;
    s.learn.game.short = None;
    s.learn.game.error = None;
    s.request(
        move |b| Ok([Arc::new(b.analysis(pair[0])?), Arc::new(b.analysis(pair[1])?)]),
        move |s, result| {
            if s.learn.game.pair != Some(pair) {
                return;
            }
            match result {
                Ok(analyses) => {
                    let (cues, change, short) = position_pair(&analyses[0], &analyses[1], out, entry);
                    s.learn.game.analyses = Some(analyses);
                    s.learn.game.cues = Some(cues);
                    s.learn.game.change = change;
                    s.learn.game.short = short;
                }
                Err(error) => s.learn.game.error = Some(error),
            }
        },
    );
}

fn prepare(s: &mut State, short: bool) {
    let (Some([a, b]), Some(cues)) = (s.learn.game.pair, s.learn.game.cues) else {
        return;
    };
    if practise::decks_context(s).iter().flatten().any(|d| d.playing) || practise::recording_secs(s).is_some() {
        s.notice = Some("Pause the decks and finish recording before loading this pair.".into());
        return;
    }
    if ![a, b].iter().all(|&id| {
        s.backend
            .as_ref()
            .and_then(|b| b.audio_path(id))
            .is_some_and(|p| p.is_file())
    }) {
        s.notice = Some("A track is unavailable. Choose another pair in Decks.".into());
        return;
    }
    let mut points = cues.map(Some);
    if short {
        points[0] = s.learn.game.short;
    }
    practise::open_pair_on_flx4(s, a, Some(b), None, 8, points);
    if practise::decks_context(s).map(|d| d.map(|v| v.track_id)) == [Some(a), Some(b)] {
        s.learn.game.step = Some(if short { Step::Lead } else { Step::Listen });
    }
}

fn preview(s: &mut State) {
    if s.learn.playback.take().is_some() {
        return;
    }
    let g = &s.learn.game;
    let (Some(pair), Some(cues)) = (g.pair, g.cues) else {
        return;
    };
    if practise::decks_context(s).iter().flatten().any(|d| d.playing) || practise::recording_secs(s).is_some() {
        s.notice = Some("Pause the decks before listening to the example.".into());
        return;
    }
    let cut = g.change - cues[0];
    let start = if g.alternate { cut + 0.65 } else { cut };
    let mut plan = MixPlan::default();
    for (i, track) in pair.into_iter().enumerate() {
        let Some(path) = s
            .backend
            .as_ref()
            .and_then(|b| b.audio_path(track))
            .filter(|p| p.is_file())
        else {
            s.notice = Some("Choose two local tracks in Decks to hear this mix.".into());
            return;
        };
        plan.clips.push(ClipPlan {
            track,
            path,
            start: if i == 0 { 0.0 } else { start },
            end: if i == 0 { cut } else { start + 5.0 },
            source_start: cues[i],
            rate: 1.0,
            bpm: None,
            gain: AutoGain::UNITY,
        });
    }
    s.player.pause();
    let mut engine = StudioEngine::new();
    engine.load(plan);
    engine.play((cut - 6.0).max(0.0));
    s.learn.playback = Some(engine);
}

pub(crate) fn end(s: &mut State) {
    s.learn.game.step = None;
}

pub(crate) fn guided(s: &State) -> bool {
    s.tab == Tab::Practise && s.learn.game.step.is_some()
}

pub(crate) fn observe(s: &mut State, snap: &LiveEngineSnapshot) -> bool {
    if !guided(s) {
        return false;
    }
    let [a, b] = &snap.decks;
    let g = &mut s.learn.game;
    let next = match g.step {
        Some(Step::Listen) if a.playing => Step::Switch,
        Some(Step::Listen) if b.playing => Step::Rewind,
        Some(Step::Rewind) if !b.playing && (b.position_sec - b.cue_sec).abs() < 0.1 => Step::Lead,
        Some(Step::Lead) if a.playing => Step::Switch,
        Some(Step::Switch | Step::Finish)
            if b.playing
                && b.fader > 0.05
                && snap.crossfader > 0.05
                && (!a.playing || a.fader <= 0.05 || snap.crossfader > 0.95) =>
        {
            Step::ListenBack
        }
        Some(Step::Switch) if b.playing => Step::Finish,
        _ => return false,
    };
    g.step = Some(next);
    true
}

pub(crate) fn restart(s: &mut State) {
    if guided(s) {
        s.learn.game.step = Some(Step::Lead);
    }
}

pub(crate) fn guide(s: &State, snap: &LiveEngineSnapshot) -> El {
    let g = &s.learn.game;
    let Some(step) = g.step else { return el() };
    let before = snap.decks[0].position_sec < g.change;
    let (title, hint) = match step {
        Step::Listen | Step::Lead if snap.crossfader <= 0.05 || snap.crossfader >= 0.95 => {
            ("Set up the mix", "Center the crossfader so you can hear both channels.")
        }
        Step::Listen => (
            "Hear the entrance",
            "Bring up channel 2 and press PLAY on the right deck. Listen for the first sound.",
        ),
        Step::Rewind => (
            "Find it again",
            "Press CUE on the right deck to bring that sound back to the start.",
        ),
        Step::Lead => (
            "Play the lead-in",
            "With both channel faders up, press PLAY on the left deck. Listen for the change.",
        ),
        Step::Switch if g.alternate => (
            "Make space",
            "Pull channel 1 down at the change. Let it breathe, then start deck 2.",
        ),
        Step::Switch if before => (
            "Make the switch",
            "At the change, start deck 2 and pull down channel 1 together.",
        ),
        Step::Switch => (
            "Your move",
            "Bring in deck 2 when it feels right, or try the lead-in again.",
        ),
        Step::Finish if !snap.decks[1].playing => ("Bring it back", "Press PLAY on the right deck to hear the new track."),
        Step::Finish if snap.decks[1].fader <= 0.05 || snap.crossfader <= 0.05 => (
            "Bring in the new track", "Center the crossfader and raise channel 2 so you can hear it.",
        ),
        Step::Finish => ("Finish the switch", "Lower channel 1 until only the new track is playing."),
        Step::ListenBack => (
            "How did that feel?",
            "Try the same move again, or let the new track play.",
        ),
    };
    let mut strip = row().px(18.0).py(12.0).gap(14.0).center_y().fill(crate::RAISED).child(
        col()
            .grow(1.0)
            .min_w(0.0)
            .gap(4.0)
            .child(text(title).font(TextStyle::new(17.0, 700.0)).color(INK))
            .child(text(hint).font(TextStyle::new(14.0, 500.0)).color(SECONDARY).wrap()),
    );
    if practise::flx4_connected(s) {
        strip = strip.child(
            text("Press BROWSE to retry")
                .font(TextStyle::new(12.0, 550.0))
                .color(SECONDARY),
        );
    }
    strip.child(control("Free play", "x", false, "end-guide", end))
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.tab != Tab::Learn {
        return false;
    }
    if !s.learn.game.study && s.learn.game.pair.is_none() && !s.facts_loading {
        pick(s);
        return s.learn.game.pair.is_some();
    }
    if !s.learn.game.study
        && s.learn
            .playback
            .as_ref()
            .is_some_and(|clip| !clip.playing() || clip.issue().is_some())
    {
        if let Some(issue) = s.learn.playback.take().and_then(|clip| clip.issue()) {
            s.notice = Some(issue);
        }
        return true;
    }
    if s.learn.playback.as_ref().is_some_and(audio::StudioEngine::playing) {
        tx.wake_after(Duration::from_millis(40));
        return true;
    }
    false
}

pub(super) fn open(s: &mut State) {
    practise::connect_controller(s);
    if !s.learn.game.study {
        pick(s);
    }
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
    let Some(pair) = g.pair else {
        return col()
            .grow(1.0)
            .center()
            .gap(12.0)
            .child(
                text("Pick two songs you like")
                    .font(TextStyle::new(27.0, 700.0))
                    .color(INK),
            )
            .child(control("Choose on decks", "practise", true, "learn-library", |s| {
                crate::switch_tab(s, Tab::Practise)
            }));
    };
    let mut actions = row().gap(12.0).center_y().flex_wrap();
    if g.cues.is_some() {
        let listening = s.learn.playback.is_some();
        actions = actions
            .child(control(
                if listening { "Stop example" } else { "Hear it" },
                if listening { "pause" } else { "play" },
                false,
                "lesson-example-audio",
                preview,
            ))
            .child(control("Guide me on the FLX4", "practise", true, "load-lesson", |s| {
                prepare(s, false)
            }));
    }
    let tempo = pair.map(|id| s.facts.get(&id).and_then(|f| f.bpm));
    let wide = tempo[0].zip(tempo[1]).is_some_and(|(a, b)| (a - b).abs() > 4.0);
    if let Some(v) = s
        .learn
        .videos()
        .iter()
        .find(|v| v.video_id == if wide { "RnewIvHC45o" } else { "FxGgM5BqTKg" })
    {
        let video = v.video_id.clone();
        actions = actions.child(
            row()
                .center_y()
                .h(32.0)
                .gap(8.0)
                .px(10.0)
                .radius(5.0)
                .hover_fill(crate::CONTROL)
                .role("button")
                .focusable(true)
                .label("Watch a related lesson on YouTube")
                .key("lesson-example")
                .on_press_tx(move |s, tx| super::open_youtube(s, tx, &video, if wide { 201 } else { 72 }))
                .child(kit::icon("play", 15.0, SECONDARY))
                .child(
                    text("Related lesson")
                        .font(TextStyle::new(13.0, 600.0))
                        .color(SECONDARY),
                ),
        );
    }
    let idea = if g.alternate {
        "Let the first track fall silent for a breath. How does the next entrance feel?"
    } else if wide {
        "Let the first phrase finish, then let the next track set a new pace."
    } else {
        "Let the first track build. When you expect the drop, bring in the second track instead."
    };
    let status = if let Some(e) = &g.error {
        e.as_str()
    } else if practise::flx4_connected(s) {
        "FLX4 connected"
    } else {
        "Connect your FLX4 to mix by hand."
    };
    let hero = row()
        .px(40.0)
        .py(28.0)
        .center_y()
        .gap(36.0)
        .radial_gradient(
            [0.81, 0.22],
            [600.0, 460.0],
            [
                (0.0, s.covers.accent(pair[0]).unwrap_or(ACCENT).alpha(0.32)),
                (1.0, Color::TRANSPARENT),
            ],
        )
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(16.0)
                .child(
                    text(if g.alternate {
                        "Leave a little space"
                    } else if wide {
                        "Switch the tempo"
                    } else {
                        "Swap the drop"
                    })
                    .font(TextStyle::new(40.0, 700.0).tracking(-1.0))
                    .color(INK),
                )
                .child(text(idea).font(TextStyle::new(17.0, 500.0)).color(SECONDARY).wrap())
                .child(actions)
                .child(text(status).font(TextStyle::new(12.0, 550.0)).color(SECONDARY)),
        )
        .child(sleeve(s, pair[0], -0.85));
    let mut decks = row().gap(32.0);
    let now = s.learn.playback.as_ref().map(StudioEngine::position);
    for (i, id) in pair.into_iter().enumerate() {
        let tint = if i == 0 {
            srgb_color(93, 190, 255)
        } else {
            srgb_color(255, 133, 98)
        };
        let track = s.data.as_ref().and_then(|d| d.tracks.iter().find(|t| t.id == id));
        let time = g.cues.map(|c| super::clock(c[i] as u64)).unwrap_or_default();
        let bpm = crate::keys::bpm(s.facts.get(&id).and_then(|f| f.bpm));
        let mut deck = col().grow(1.0).min_w(0.0).gap(12.0).child(
            row()
                .center_y()
                .gap(12.0)
                .child(kit::cover(s, id, 54.0))
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(4.0)
                        .child(
                            text(super::track_title(s, Some(id)))
                                .font(TextStyle::new(16.0, 650.0))
                                .color(INK)
                                .truncate(),
                        )
                        .child(
                            text(track.and_then(|t| t.artist.as_deref()).unwrap_or(""))
                                .font(TextStyle::new(13.0, 500.0))
                                .color(SECONDARY)
                                .truncate(),
                        ),
                )
                .child(text(format!("{bpm} BPM")).font(TextStyle::new(14.0, 650.0)).color(tint)),
        );
        if let Some(analyses) = &g.analyses {
            let frac = g.cues.zip(track.and_then(|t| t.duration)).map(|(c, d)| {
                let cut = g.change - c[0];
                let pos = now.map_or(c[i], |sec| {
                    if i == 0 {
                        c[0] + sec.min(cut)
                    } else {
                        c[1] + (sec - cut - if g.alternate { 0.65 } else { 0.0 }).max(0.0)
                    }
                });
                (pos / d.max(1.0)) as f32
            });
            deck = deck.child(practise::overview_wave(
                Some(analyses[i].clone()),
                s.overviews.get(&id).cloned(),
                frac.unwrap_or_default(),
                56.0,
            ));
        }
        decks = decks.child(
            deck.child(
                text(format!("Deck {}    /    Cue  {time}", i + 1))
                    .font(TextStyle::new(13.0, 600.0).features("'tnum' 1"))
                    .color(tint),
            ),
        );
    }
    let mut bottom = row()
        .center_y()
        .gap(14.0)
        .flex_wrap()
        .children(g.short.map(|_| {
            control("Drill the last two bars", "loop", false, "lesson-short", |s| {
                prepare(s, true)
            })
        }))
        .child(control(
            if g.alternate {
                "Try a direct cut"
            } else {
                "Try leaving a gap"
            },
            "transition",
            false,
            "variation",
            |s| {
                s.learn.playback = None;
                s.learn.game.alternate = !s.learn.game.alternate;
            },
        ))
        .child(el().grow(1.0));
    for take in s
        .learn
        .attempts
        .iter()
        .filter(|a| [a.from_track_id, a.to_track_id] == pair.map(Some))
        .take(3)
    {
        let id = take.id;
        let label = if take.rating == backend::practice::AttemptRating::Landed {
            "Kept take"
        } else {
            "Take"
        };
        bottom = bottom.child(control(
            &format!("{label} {id}"),
            "history",
            false,
            &format!("review-{id}"),
            move |s| super::open_take(s, id),
        ));
    }
    col()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .fill(BG)
        .child(hero)
        .child(col().px(40.0).py(24.0).gap(28.0).child(decks).child(bottom))
}
