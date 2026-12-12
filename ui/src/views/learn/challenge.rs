use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{control, practise, video};
use crate::{State, Tab};
use audio::{ClipPlan, MixPlan, StudioEngine, TransitionPlan, live::LiveEngineSnapshot};
use backend::{
    Id,
    analysis::Analysis,
    lessons::{Exercise, Lesson, Signal},
    loudness_gain::AutoGain,
    prep::Preset,
};
use midi::{Deck, Flx4Event};
use rune::{El, Tx};

mod screen;
pub(crate) use screen::guide;
pub(super) use screen::view;

#[derive(Default)]
pub(super) struct Challenge {
    pub study: bool,
    lesson: Option<Lesson>,
    pair: Option<[Id; 2]>,
    cues: Option<[f64; 2]>,
    error: Option<String>,
    alternate: bool,
    change: f64,
    last_lead: Option<(f64, Instant)>,
    cut_played: bool,
    bass_ready: bool,
    analyses: Option<[Arc<Analysis>; 2]>,
    short: Option<f64>,
    step: Option<Step>,
    drill: bool,
    round: u8,
    revealed: bool,
    take: Option<i64>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Step {
    Guided(usize),
    Listen,
    Rewind,
    Launch,
    Lead,
    LoopIn,
    LoopOut,
    ExitLoop,
    Match,
    Enter,
    Raise,
    Exchange,
    Switch,
    Finish,
    Effect,
    Tail,
    Dry,
    RetryCut,
    ListenBack,
}

impl Challenge {
    fn exercise(&self) -> Exercise {
        self.lesson.as_ref().map_or(Exercise::Cue, |l| l.exercise)
    }

    fn stars(&self) -> u8 {
        self.lesson.as_ref().map_or(0, |l| l.stars.max(u8::from(l.completed)).min(3))
    }

    fn start(&self) -> Step {
        if self.lesson.as_ref().is_some_and(|l| !l.guide.is_empty()) {
            return Step::Guided(0);
        }
        match self.exercise() {
            Exercise::Cue => Step::Listen,
            Exercise::Cut if !self.drill => Step::Listen,
            _ => Step::Lead,
        }
    }
}

pub(super) fn resume(s: &mut State) {
    if s.learn.game.lesson.is_some() {
        return;
    }
    let skill = Exercise::PATH
        .into_iter()
        .find(|e| !s.learn.lessons.iter().any(|l| l.key == e.key() && l.completed))
        .unwrap_or(Exercise::Cue);
    if !s.learn.game.study {
        choose(s, Lesson::course(skill));
    }
}

pub(super) fn removed(s: &mut State, id: &str) {
    if s.learn.game.lesson.as_ref().and_then(|l| l.video_id.as_deref()) == Some(id) {
        s.learn.game.lesson = None;
    }
}

pub(super) fn choose(s: &mut State, lesson: Lesson) {
    video::cancel(s);
    let lesson = s.learn.lessons.iter().find(|saved| saved.key == lesson.key).cloned().unwrap_or(lesson);
    let alternate = lesson.leave_gap.unwrap_or(lesson.break_at.is_some()) && lesson.exercise == Exercise::Cut;
    s.learn.game = Challenge { lesson: Some(lesson), alternate, ..Challenge::default() };
    pick(s);
}

pub(super) fn generate(s: &mut State, skill: Option<Exercise>) {
    if let Some(player) = &mut s.learn.playback {
        player.pause();
    }
    let prompt = match skill {
        Some(skill) => format!("Make me a {} lesson from this part that I can play on my FLX4.", skill.key()),
        None => "Teach me this part. Make me a lesson I can play on my FLX4.".into(),
    };
    crate::agent::open_with_prompt(s, &prompt);
    crate::agent::submit(s);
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

fn position_pair(a: &Analysis, b: &Analysis, out: Option<f64>, incoming: Option<f64>) -> ([f64; 2], f64, Option<f64>) {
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
    let cue = incoming.or_else(|| entry(b)).or_else(|| b.beats.iter().find(|beat| beat.beat == 1).map(|b| b.time));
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

pub(crate) fn refresh_grid(s: &mut State) {
    let g = &s.learn.game;
    if s.tab == Tab::Learn
        && !g.study
        && s.learn.playback.is_none()
        && let (Some(pair), Some(analysis)) = (g.pair, g.analyses.as_ref())
        && pair
            .iter()
            .enumerate()
            .any(|(i, id)| analysis[i].beats.is_empty() && s.facts.get(id).is_some_and(|t| t.beat_source.is_some()))
    {
        pick(s);
    }
}

fn pick(s: &mut State) {
    let Some(data) = &s.data else { return };
    let g = &s.learn.game;
    let Some(lesson) = g.lesson.as_ref() else { return };
    let key = lesson.key.clone();
    let exercise = lesson.exercise;
    let decks = practise::decks_context(s).map(|d| d.map(|d| d.track_id));
    let draft = crate::views::set::draft(s);
    let available = |id: &Id| data.tracks.iter().any(|t| t.id == *id);
    let mut analyzed = data.tracks.iter().filter(|t| s.facts.get(&t.id).is_some_and(|f| f.beat_source.is_some()));
    let pair = lesson
        .pair
        .filter(|pair| pair.iter().all(available))
        .or_else(|| decks[0].zip(decks[1]).map(|(a, b)| [a, b]))
        .or_else(|| draft?.track_ids.first_chunk::<2>().copied())
        .or_else(|| {
            let a = analyzed.next().or_else(|| data.tracks.first())?.id;
            let b = analyzed.next().or_else(|| data.tracks.iter().find(|t| t.id != a));
            Some([a, b.map_or(a, |b| b.id)])
        });
    let Some(mut tracks) = pair else {
        s.learn.game.pair = None;
        s.learn.game.analyses = None;
        s.learn.game.cues = None;
        return;
    };
    if matches!(exercise, Exercise::Bass | Exercise::Blend)
        && lesson.video_id.is_none()
        && let Some(tempo) = s.facts.get(&tracks[0]).and_then(|f| f.bpm)
        && s.facts.get(&tracks[1]).and_then(|f| f.bpm).is_none_or(|b| (b - tempo).abs() > 5.0)
    {
        tracks[1] = s
            .facts
            .values()
            .filter(|f| {
                f.track_id != tracks[0] && f.beat_source.is_some() && f.bpm.is_some_and(|b| (b - tempo).abs() <= 5.0)
            })
            .min_by_key(|f| ((f.bpm.unwrap() - tempo).abs() * 100.0) as i32)
            .map_or(tracks[0], |f| f.track_id);
    }
    let mix = draft.and_then(|d| d.transitions.get(&format!("{}:{}", tracks[0], tracks[1])));
    let out = lesson.cue_points.filter(|_| lesson.pair == Some(tracks)).map(|p| p[0]).or(lesson.offsets[0]
        .filter(|_| lesson.matches[0] == Some(tracks[0])))
        .or_else(|| mix?.mix_out.as_ref().map(|p| p.time));
    let incoming = lesson.cue_points.filter(|_| lesson.pair == Some(tracks)).map(|p| p[1]).or(lesson.offsets[1]
        .filter(|_| lesson.matches[1] == Some(tracks[1])))
        .or_else(|| mix?.mix_in.as_ref().map(|p| p.time));
    let ungridded: Vec<_> =
        tracks.iter().copied().filter(|id| s.facts.get(id).is_some_and(|f| f.beat_source.is_none())).collect();
    s.learn.game.pair = Some(tracks);
    s.learn.game.cues = None;
    s.learn.game.analyses = None;
    s.learn.game.error = None;
    if !ungridded.is_empty() {
        s.enqueue_analysis(&ungridded);
    }
    s.request(
        move |b| Ok([Arc::new(b.analysis(tracks[0])?), Arc::new(b.analysis(tracks[1])?)]),
        move |s, result| {
            let g = &mut s.learn.game;
            if g.pair != Some(tracks) || g.lesson.as_ref().is_none_or(|l| l.key != key) {
                return;
            }
            match result {
                Ok(analyses) => {
                    let (cues, change, short) = position_pair(&analyses[0], &analyses[1], out, incoming);
                    g.analyses = Some(analyses);
                    g.cues = Some(cues);
                    g.change = change;
                    g.short = short;
                }
                Err(e) => g.error = Some(e),
            }
        },
    );
}

fn ready(s: &mut State) -> bool {
    if practise::decks_context(s).iter().flatten().any(|d| d.playing) || practise::recording_secs(s).is_some() {
        s.notice = Some("Pause the decks and finish the recording first.".into());
        return false;
    }
    true
}

fn prepare(s: &mut State, drill: bool) {
    let (Some([a, b]), Some(cues)) = (s.learn.game.pair, s.learn.game.cues) else { return };
    if !ready(s) {
        return;
    }
    if ![a, b].iter().all(|&id| s.backend.as_ref().and_then(|b| b.audio_path(id)).is_some()) {
        s.notice = Some("Audio unavailable. Choose two local tracks on Decks.".into());
        return;
    }
    let mut points = cues.map(Some);
    if drill {
        points[0] = s.learn.game.short.or(points[0]);
    }
    if practise::open_pair_on_flx4(s, a, Some(b), None, if drill { 2 } else { 8 }, points) {
        let g = &mut s.learn.game;
        g.drill = drill;
        g.round = if drill { 0 } else { g.stars().min(2) };
        g.revealed = false;
        g.take = None;
        g.last_lead = None;
        g.cut_played = false;
        g.bass_ready = false;
        g.step = Some(g.start());
    }
}

fn preview(s: &mut State) {
    if s.learn.playback.take().is_some() || !ready(s) {
        return;
    }
    let g = &s.learn.game;
    let (Some(pair), Some(cues)) = (g.pair, g.cues) else { return };
    let skill = g.exercise();
    let cut = (g.change - cues[0]).max(0.1);
    let Some(analyses) = &g.analyses else { return };
    let bpm = std::array::from_fn::<_, 2, _>(|i| {
        s.facts.get(&pair[i]).and_then(|f| f.bpm)
            .or_else(|| analyses[i].beats.first().map(|b| b.bpm)).unwrap_or_default()
    });
    if bpm.iter().any(|b| *b <= 0.0) {
        s.notice = Some("Analyze both tracks in Library to hear the timed example.".into());
        return;
    }
    let beat = 60.0 / bpm[0];
    let mut plan = MixPlan::default();
    let mut add = |i: usize, start: f64, end: f64, source_start: f64, rate: f64| {
        let path = s.backend.as_ref()?.audio_path(pair[i])?;
        plan.clips.push(ClipPlan {
            track: pair[i],
            path,
            start,
            end,
            source_start,
            rate,
            bpm: Some(bpm[i]),
            gain: AutoGain::UNITY,
        });
        Some(())
    };
    let start = match skill {
        Exercise::Cue => {
            for i in 0..2 {
                let _ = add(1, i as f64 * 3.0, i as f64 * 3.0 + 2.5, cues[1], 1.0);
            }
            0.0
        }
        Exercise::Loop => {
            let bar = beat * 4.0;
            let loop_in = g.lesson.as_ref().filter(|l| l.pair == Some(pair))
                .and_then(|l| l.cue_points).map_or(cues[0], |points| points[0]);
            for i in 0..3 {
                let _ = add(0, i as f64 * bar, (i + 1) as f64 * bar, loop_in, 1.0);
            }
            0.0
        }
        Exercise::Cut => {
            let enter = cut + if g.alternate { beat } else { 0.0 };
            let _ = add(0, 0.0, cut, cues[0], 1.0);
            let _ = add(1, enter, enter + 5.0, cues[1], 1.0);
            (cut - 6.0).max(0.0)
        }
        Exercise::Echo => {
            let _ = add(0, 0.0, cut, cues[0], 1.0);
            let _ = add(1, cut + beat, cut + beat + 5.0, cues[1], 1.0);
            let (_, eq, fx) = Preset::EchoOut.spec();
            plan.transitions.push(TransitionPlan {
                outgoing: 0,
                incoming: 1,
                start: (cut - 2.0 * beat).max(0.0),
                end: cut,
                beat_sec: beat,
                eq,
                fx,
            });
            (cut - 5.0).max(0.0)
        }
        Exercise::Bass | Exercise::Blend => {
            let enter = (cut - 8.0 * beat).max(0.0);
            let _ = add(0, 0.0, cut, cues[0], 1.0);
            let _ = add(1, enter, cut + 4.0, cues[1], bpm[0] / bpm[1]);
            let preset = if skill == Exercise::Bass { Preset::BassSwap } else { Preset::Crossfade };
            let (_, eq, fx) = preset.spec();
            plan.transitions.push(TransitionPlan {
                outgoing: 0,
                incoming: 1,
                start: enter,
                end: cut,
                beat_sec: beat,
                eq,
                fx,
            });
            (enter - 3.0).max(0.0)
        }
    };
    if plan.clips.len() != if skill == Exercise::Loop { 3 } else { 2 } {
        s.notice = Some("Choose two local tracks on Decks to hear the example.".into());
        return;
    }
    s.player.pause();
    let mut engine = StudioEngine::new();
    engine.load(plan);
    engine.play(start);
    s.learn.playback = Some(engine);
}

pub(crate) fn end(s: &mut State) {
    s.learn.game.step = None;
}

pub(crate) fn guided(s: &State) -> bool {
    s.tab == Tab::Practise && s.learn.game.step.is_some()
}

pub(crate) fn saved_take(s: &mut State, take: &backend::practice::Attempt) {
    if guided(s) && take.wav_path.is_some() {
        s.learn.game.take = Some(take.id);
    }
}

pub(crate) fn restart(s: &mut State) {
    if guided(s) {
        let g = &mut s.learn.game;
        if g.step == Some(Step::ListenBack) && !g.drill {
            g.round = g.stars().min(2);
        }
        g.revealed = false;
        g.take = None;
        g.last_lead = None;
        g.cut_played = false;
        g.bass_ready = false;
        g.step = Some(g.start());
    }
}

pub(crate) fn on_control(s: &mut State, event: Flx4Event, snap: &LiveEngineSnapshot) {
    if !guided(s) {
        return;
    }
    if let Flx4Event::LoopIn { deck: Deck::One, pressed: true } = event
        && s.learn.game.step == Some(Step::LoopIn)
    {
        s.learn.game.step = Some(Step::LoopOut);
    }
    advance(s, snap, Some(event));
}

pub(crate) fn observe(s: &mut State, snap: &LiveEngineSnapshot) -> bool {
    advance(s, snap, None)
}

fn met(signal: Signal, snap: &LiveEngineSnapshot, fx: Option<f32>, event: Option<Flx4Event>) -> bool {
    let [a, b] = &snap.decks;
    match signal {
        Signal::Hear1 => a.playing && a.fader > 0.05 && snap.crossfader < 0.95 && a.peak_level * snap.master_level > 0.00001,
        Signal::Hear2 => b.playing && b.fader > 0.05 && snap.crossfader > 0.05 && b.peak_level * snap.master_level > 0.00001,
        Signal::Play1 => a.playing,
        Signal::Play2 => b.playing,
        Signal::Cue1 => matches!(event, Some(Flx4Event::Cue { deck: Deck::One, pressed: true })),
        Signal::Cue2 => matches!(event, Some(Flx4Event::Cue { deck: Deck::Two, pressed: true })),
        Signal::CrossLeft => snap.crossfader < 0.05,
        Signal::CrossCenter => (snap.crossfader - 0.5).abs() < 0.08,
        Signal::CrossRight => snap.crossfader > 0.95,
        Signal::Fader1Up => a.fader >= 0.8,
        Signal::Fader2Up => b.fader >= 0.8,
        Signal::Fader1Down => a.fader <= 0.05,
        Signal::Fader2Down => b.fader <= 0.05,
        Signal::Low1Cut => a.eq_kills[0] || a.eq[0] < 0.15,
        Signal::Low2Cut => b.eq_kills[0] || b.eq[0] < 0.15,
        Signal::Low1Center => !a.eq_kills[0] && (a.eq[0] - 0.5).abs() < 0.1,
        Signal::Low2Center => !b.eq_kills[0] && (b.eq[0] - 0.5).abs() < 0.1,
        Signal::TemposMatched => a.bpm > 0.0 && b.bpm > 0.0 && (a.bpm * a.rate - b.bpm * b.rate).abs() < 0.5,
        Signal::Loop1In => matches!(event, Some(Flx4Event::LoopIn { deck: Deck::One, pressed: true })),
        Signal::Loop1Repeating => a.loop_repeated,
        Signal::Loop1Off => !a.loop_active,
        Signal::EchoOn => a.echo_send || fx.is_some_and(|v| v > 0.05),
        Signal::EchoOff => !a.echo_send && fx.is_none(),
    }
}

pub(super) fn context(s: &State) -> Option<String> {
    let g = &s.learn.game;
    let lesson = g.lesson.as_ref()?;
    let current = g.step.map(|step| screen::instruction(s, &practise::current_snapshot(s), step).2);
    Some(serde_json::json!({
        "lesson": lesson.title.as_deref().unwrap_or(lesson.exercise.key()), "key":lesson.key,
        "source_video":lesson.video_id, "second":lesson.moment, "goal":lesson.try_it,
        "round":g.round+1, "stars":g.stars(), "current_instruction":current, "tracks":g.pair, "cues":g.cues, "change":g.change,
    }).to_string())
}

fn advance(s: &mut State, snap: &LiveEngineSnapshot, event: Option<Flx4Event>) -> bool {
    if !guided(s) {
        return false;
    }
    let [a, b] = &snap.decks;
    let fx = practise::beat_fx(s);
    let g = &mut s.learn.game;
    let skill = g.exercise();
    let left = a.playing && a.fader > 0.05 && snap.crossfader < 0.95;
    let right = b.playing && b.fader > 0.05 && snap.crossfader > 0.05;
    let heard = |signal| met(signal, snap, fx, event);
    if skill == Exercise::Bass && !g.bass_ready {
        if !heard(Signal::Low1Center) {
            return false;
        }
        g.bass_ready = heard(Signal::Hear1) && heard(Signal::Low2Cut);
    }
    if skill == Exercise::Cut && !g.cut_played && !matches!(g.step, Some(Step::RetryCut | Step::ListenBack)) {
        if left && (g.last_lead.is_some() || heard(Signal::Hear1)) {
            g.last_lead = Some((a.position_sec, Instant::now()));
        } else if !left && let Some((last, at)) = g.last_lead && heard(Signal::Hear2) {
            let beat = 60.0 / a.bpm;
            let handoff = if a.playing { a.position_sec } else { last + at.elapsed().as_secs_f64() * a.rate };
            let target = g.change + if g.alternate { beat } else { 0.0 };
            let aligned = (handoff - target).abs() < beat * 0.5
                && (last - g.change).abs() < beat * 0.5
                && (b.position_sec - b.cue_sec).abs() / b.rate < beat * 0.5 / a.rate;
            if a.bpm <= 0.0 || !aligned {
                g.step = Some(Step::RetryCut);
                return true;
            }
            g.cut_played = g.lesson.as_ref().is_some_and(|lesson| {
                lesson.guide.iter().flat_map(|step| &step.until)
                    .filter(|signal| matches!(signal, Signal::CrossRight | Signal::Fader1Down))
                    .all(|signal| heard(*signal))
            });
        }
    }
    let next = match g.step {
        Some(Step::Guided(i)) => {
            let Some(lesson) = &g.lesson else { return false };
            let step = &lesson.guide[i];
            if !step.until.iter().all(|signal| met(*signal, snap, fx, event)) { return false; }
            if i + 1 < lesson.guide.len() { Step::Guided(i + 1) } else { Step::ListenBack }
        }
        Some(Step::Listen) if heard(Signal::Hear2) => Step::Rewind,
        Some(Step::Rewind) if matches!(event, Some(Flx4Event::Cue { deck: Deck::Two, pressed: true })) => {
            if skill == Exercise::Cue {
                Step::Launch
            } else {
                Step::Lead
            }
        }
        Some(Step::Launch) if heard(Signal::Hear2) => Step::ListenBack,
        Some(Step::Lead) if heard(Signal::Hear1) => match skill {
            Exercise::Loop => Step::LoopIn,
            Exercise::Echo => Step::Effect,
            Exercise::Blend | Exercise::Bass => Step::Match,
            _ => Step::Switch,
        },
        Some(Step::LoopIn | Step::LoopOut) if a.playing && a.loop_repeated => Step::ExitLoop,
        Some(Step::ExitLoop) if a.playing && !a.loop_active => Step::ListenBack,
        Some(Step::Match)
            if left
                && b.fader <= 0.08
                && heard(Signal::TemposMatched)
                && (skill != Exercise::Bass || (g.bass_ready && heard(Signal::Low2Cut))) =>
        {
            Step::Enter
        }
        Some(Step::Enter) if left && b.playing => Step::Raise,
        Some(Step::Raise) if left && right && b.fader >= 0.65 => {
            if skill == Exercise::Bass {
                Step::Exchange
            } else {
                Step::Finish
            }
        }
        Some(Step::Exchange) if left && right && heard(Signal::Low2Center) && heard(Signal::Low1Cut) => Step::Finish,
        Some(Step::Effect) if left && (a.echo_send || fx.is_some_and(|v| v > 0.05)) => Step::Tail,
        Some(Step::Tail) if !left => Step::Dry,
        Some(Step::Dry) if !a.echo_send && fx.is_none() => Step::Switch,
        Some(Step::Switch | Step::Finish) if heard(Signal::Hear2) && !left => Step::ListenBack,
        Some(Step::Switch) if b.playing => Step::Finish,
        _ => return false,
    };
    if next == Step::ListenBack && skill == Exercise::Cut && !g.cut_played {
        return false;
    }
    if next == Step::ListenBack && skill == Exercise::Bass
        && !(g.bass_ready && heard(Signal::Low1Cut) && heard(Signal::Low2Center)) {
        return false;
    }
    g.step = Some(next);
    if next == Step::ListenBack
        && !g.drill && !g.revealed && g.stars() <= g.round
        && let Some(lesson) = g.lesson.as_mut()
    {
        lesson.completed = true;
        lesson.stars = g.round + 1;
        let saved = lesson.clone();
        s.learn.lessons.retain(|l| l.key != saved.key);
        s.learn.lessons.insert(0, saved.clone());
        if s.backend.is_some() {
            s.request(
                move |b| b.save_lesson(&saved),
                |s, result| {
                    if let Err(e) = result {
                        s.notice = Some(format!("Could not save lesson progress. {e}"));
                    }
                },
            );
        }
    }
    true
}

#[test]
fn recall_needs_the_outgoing_bass_back_before_a_second_swap() {
    let mut s = State::default();
    s.tab = Tab::Practise;
    let mut lesson = Lesson::course(Exercise::Bass);
    lesson.stars = 1;
    lesson.completed = true;
    s.learn.game.lesson = Some(lesson);
    s.learn.game.step = Some(Step::ListenBack);
    restart(&mut s);
    let mut mix = LiveEngineSnapshot::default();
    for deck in &mut mix.decks {
        deck.bpm = 125.0;
        deck.peak_level = 0.4;
    }
    mix.decks[0].playing = true;
    mix.decks[0].eq[0] = 0.;
    mix.decks[1].eq[0] = 0.;
    mix.decks[1].fader = 0.;
    assert!(!observe(&mut s, &mix));
    assert_eq!(s.learn.game.stars(), 1);
    mix.decks[0].eq[0] = 0.5;
    assert!(observe(&mut s, &mix));
    assert!(observe(&mut s, &mix));
    mix.decks[1].playing = true;
    assert!(observe(&mut s, &mix));
    mix.decks[1].fader = 1.;
    assert!(observe(&mut s, &mix));
    mix.decks[0].eq[0] = 0.;
    mix.decks[1].eq[0] = 0.5;
    assert!(observe(&mut s, &mix));
    mix.decks[0].fader = 0.;
    assert!(observe(&mut s, &mix));
    assert_eq!(s.learn.game.stars(), 2);
}

#[test]
fn cut_requires_the_incoming_cue_at_the_change() {
    use backend::lessons::GuideStep;
    let mut s = State::default();
    s.tab = Tab::Practise;
    let mut lesson = Lesson::course(Exercise::Cut);
    lesson.guide = [vec![Signal::Hear1], vec![Signal::Hear2, Signal::CrossRight]].map(|until| {
        GuideStep { title: String::new(), instruction: String::new(), until }
    }).into();
    s.learn.game.lesson = Some(lesson);
    s.learn.game.change = 16.0;
    s.learn.game.step = Some(s.learn.game.start());
    for (out, incoming, delayed, expected) in [
        (8.0, 4.0, false, false), (16.0, 7.0, false, false),
        (16.0, 4.0, true, false), (16.0, 4.0, false, true),
    ] {
        restart(&mut s);
        let mut mix = LiveEngineSnapshot::default();
        mix.decks[0].playing = true;
        mix.decks[0].bpm = 120.0;
        mix.decks[0].position_sec = out;
        mix.decks[0].peak_level = 0.5;
        assert!(observe(&mut s, &mix));
        mix.decks[1].playing = true;
        mix.decks[1].cue_sec = 4.0;
        mix.decks[1].position_sec = incoming;
        mix.decks[1].peak_level = 0.5;
        if delayed {
            mix.decks[0].fader = 0.0;
            observe(&mut s, &mix);
            for deck in &mut mix.decks { deck.position_sec += 2.0; }
        }
        mix.crossfader = 1.0;
        observe(&mut s, &mix);
        assert_eq!(s.learn.game.lesson.as_ref().unwrap().completed, expected);
    }
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = video::poll(s, tx);
    if s.tab != Tab::Learn {
        return changed;
    }
    if !s.learn.game.study && s.learn.game.pair.is_none() && !s.facts_loading {
        pick(s);
        changed |= s.learn.game.pair.is_some();
    }
    if !s.learn.game.study && s.learn.playback.as_ref().is_some_and(|c| !c.playing() || c.issue().is_some()) {
        if let Some(issue) = s.learn.playback.take().and_then(|c| c.issue()) {
            s.notice = Some(issue);
        }
        return true;
    }
    if s.learn.playback.as_ref().is_some_and(StudioEngine::playing) {
        tx.wake_after(Duration::from_millis(40));
        return true;
    }
    changed
}

pub(super) fn open(s: &mut State) {
    practise::connect_controller(s);
    if !s.learn.game.study && s.learn.game.lesson.is_some() {
        pick(s);
    }
}

fn back(s: &mut State) {
    end(s);
    crate::switch_tab(s, Tab::Learn);
    s.learn.game.study = false;
}

fn next_lesson(s: &mut State) {
    let skill = s.learn.game.exercise();
    let next = Exercise::PATH.iter().position(|e| *e == skill).unwrap_or(0) + 1;
    back(s);
    choose(s, Lesson::course(Exercise::PATH[next % Exercise::PATH.len()]));
}

fn watch_reference(s: &mut State, id: &str, at: u64) {
    video::cancel(s);
    s.learn.game.study = true;
    super::select_video(s, id);
    s.learn.video_position = rune::TextEdit::new(super::clock(at));
    video::play(s, id, at);
}
