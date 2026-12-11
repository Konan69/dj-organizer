use super::super::{clock, track_title};
use super::*;
use crate::{ACCENT, BG, CONTROL, INK, LINE, MUTED, RAISED, SECONDARY, SURFACE, clickable, kit};
use rune::{Color, ScrollSpec, Shape, TextStyle, canvas_with, col, el, row, text};
use std::f32::consts::TAU;

fn name(skill: Exercise) -> &'static str {
    match skill {
        Exercise::Cue => "Find your cue",
        Exercise::Loop => "Hold a groove",
        Exercise::Cut => "Swap the drop",
        Exercise::Blend => "Blend two phrases",
        Exercise::Bass => "Trade the bass",
        Exercise::Echo => "Echo into a new tempo",
    }
}

fn explanation(skill: Exercise) -> (&'static str, &'static str, &'static str) {
    match skill {
        Exercise::Cue => (
            "Start the same sound twice. Listen for the first kick so you know exactly what will come in when you press PLAY.",
            "Right deck",
            "Cue and launch",
        ),
        Exercise::Loop => (
            "Catch a bar you like and keep it turning. Release it where the next phrase starts.",
            "Left deck",
            "Loop in and out",
        ),
        Exercise::Cut => (
            "Let one track build, then give the drop to the other track. Try it again with a beat of silence.",
            "Both decks",
            "A clean handoff",
        ),
        Exercise::Blend => (
            "Bring the second groove up underneath the first. Listen for one steady kick as the two tracks play together.",
            "Channel faders",
            "Mix in phrase",
        ),
        Exercise::Bass => (
            "Let both tracks play but give the low end to just one. Listen for the moment the new bass takes over.",
            "Low EQ",
            "Control the low end",
        ),
        Exercise::Echo => (
            "Catch the end of a phrase in the echo. Use the space it leaves to bring in a track at a different speed.",
            "Beat FX",
            "Open format",
        ),
    }
}

fn rail(s: &State) -> El {
    let active = s.learn.game.lesson.as_ref();
    let count =
        Exercise::PATH.iter().filter(|e| s.learn.lessons.iter().any(|l| l.key == e.key() && l.completed)).count();
    let mut list = col().padding(14.0).gap(4.0).child(
        row()
            .px(10.0)
            .center_y()
            .justify_between()
            .py(8.0)
            .child(text("On the FLX4").font(TextStyle::new(16.0, 700.0)).color(INK))
            .child(text(format!("{count} of 6")).font(TextStyle::new(12.0, 600.0)).color(SECONDARY)),
    );
    for (i, skill) in Exercise::PATH.into_iter().enumerate() {
        let selected = active.is_some_and(|l| l.key == skill.key());
        let done = s.learn.lessons.iter().any(|l| l.key == skill.key() && l.completed);
        let tint = if done {
            practise::rb_green()
        } else if selected {
            ACCENT
        } else {
            MUTED
        };
        list = list.child(clickable(
            row()
                .h(58.0)
                .px(10.0)
                .gap(12.0)
                .center_y()
                .radius(7.0)
                .fill(if selected { CONTROL } else { Color::TRANSPARENT })
                .hover_fill(CONTROL)
                .child(el().size(26.0, 26.0).radius(13.0).border(1.0, tint.alpha(0.65)).center().child(if done {
                    kit::icon("check", 15.0, tint)
                } else {
                    text((i + 1).to_string()).font(TextStyle::new(12.0, 700.0)).color(tint)
                }))
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(3.0)
                        .child(
                            text(name(skill))
                                .font(TextStyle::new(14.0, 650.0))
                                .color(if selected { ACCENT } else { INK })
                                .truncate(),
                        )
                        .child(text(explanation(skill).2).font(TextStyle::new(12.0, 500.0)).color(SECONDARY)),
                ),
            name(skill),
            format!("lesson-{}", skill.key()),
            move |s| choose(s, Lesson::course(skill)),
        ));
    }
    list = list.child(
        row()
            .mt(14.0)
            .pt(18.0)
            .px(10.0)
            .mb(6.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], LINE)
            .child(text("From your videos").font(TextStyle::new(15.0, 700.0)).color(INK)),
    );
    for lesson in s.learn.lessons.iter().filter(|l| l.video_id.is_some()) {
        let selected = active.is_some_and(|l| l.key == lesson.key);
        let item = lesson.clone();
        let id = lesson.video_id.as_deref().unwrap();
        list = list.child(clickable(
            row()
                .gap(10.0)
                .px(8.0)
                .h(60.0)
                .center_y()
                .radius(6.0)
                .fill(if selected { CONTROL } else { Color::TRANSPARENT })
                .hover_fill(CONTROL)
                .child(video::poster(s, id, 64.0, 36.0))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(text(lesson.title.as_ref().unwrap_or(&lesson.source)).font(TextStyle::new(13.0, 650.0)).color(INK).truncate())
                        .child(
                            text(format!("{}   {}", clock(lesson.moment), name(lesson.exercise)))
                                .font(TextStyle::new(11.5, 550.0))
                                .color(SECONDARY)
                                .truncate(),
                        ),
                )
                .children(lesson.completed.then(|| kit::icon("check", 14.0, practise::rb_green()))),
            &lesson.source,
            format!("saved-lesson-{}", lesson.key),
            move |s| choose(s, item.clone()),
        ));
    }
    list = list.child(control("Choose a video", "plus", false, "lessons-videos", |s| {
        video::cancel(s);
        s.learn.game.study = true;
        s.learn.takes = false;
        if !matches!(s.learn.selected, Some(super::super::SelectedItem::Video(_))) {
            s.learn.selected = None;
            super::super::ensure_selection(s);
        }
    }));
    col().w(292.0).fill(SURFACE).min_h(0.0).scroll(ScrollSpec::default()).child(list)
}

fn reference(s: &State, lesson: &Lesson) -> Option<(String, u64)> {
    if let Some(id) = lesson.video_id.clone() {
        return Some((id, lesson.moment));
    }
    let mut videos = s.learn.videos().iter().filter(|v| v.kind == backend::LearnKind::Tutorial);
    let selected = videos
        .clone()
        .find(|v| v.chapters.iter().any(|c| Exercise::for_text(&c.title) == Some(lesson.exercise)))
        .or_else(|| videos.find(|v| Exercise::for_text(&v.title) == Some(lesson.exercise)))?;
    let at = selected
        .chapters
        .iter()
        .find(|c| Exercise::for_text(&c.title) == Some(lesson.exercise))
        .map_or(selected.position, |c| c.start);
    Some((selected.video_id.clone(), at))
}

fn demonstration(lesson: &Lesson, engine: &StudioEngine) -> (LiveEngineSnapshot, Target, &'static str) {
    let skill = lesson.exercise;
    let mut snap = LiveEngineSnapshot::default();
    let time = engine.position();
    let plan = engine.plan();
    for (index, clip) in plan.clips.iter().enumerate() {
        let side = match skill {
            Exercise::Cue => 1,
            Exercise::Loop => 0,
            _ => index,
        };
        let deck = &mut snap.decks[side];
        if time >= clip.start || (index == side && skill != Exercise::Cue) {
            deck.position_sec = clip.source_at(time.clamp(clip.start, clip.end));
            deck.playing = (clip.start..clip.end).contains(&time);
            deck.fader = if deck.playing { 1.0 } else { 0.0 };
        }
    }
    if let Some(tr) = plan.transitions.first().filter(|tr| (tr.start..tr.end).contains(&time)) {
        let progress = (time - tr.start) / (tr.end - tr.start);
        for (i, deck) in snap.decks.iter_mut().enumerate() {
            deck.fader = tr.eq.volume.gain(progress, i == 1);
            deck.eq[0] = tr.eq.bass.gain(progress, i == 1) * 0.5;
        }
    }
    if skill == Exercise::Cut && lesson.guide.iter().flat_map(|s| &s.until)
        .any(|signal| matches!(signal, Signal::CrossRight))
    {
        snap.crossfader = if snap.decks[1].playing { 1.0 } else { 0.0 };
        for deck in &mut snap.decks {
            deck.fader = 1.0;
        }
    }
    let [a, b] = snap.decks;
    let (target, description) = match skill {
        Exercise::Cue if !b.playing => (Target::Cue2, "Back to the cue"),
        Exercise::Cue if time >= 3.0 => (Target::Play2, "The same entrance, one more time"),
        Exercise::Cue => (Target::Play2, "Listen to the first sound"),
        Exercise::Loop => (Target::Loop, "Hear the same bar come around three times"),
        Exercise::Echo if plan.transitions.first().is_some_and(|t| time >= t.start) && !b.playing => {
            (Target::Effect, "The echo fills the gap")
        }
        Exercise::Bass if a.playing && b.playing => {
            (Target::Low, if a.eq[0] > 0.0 { "The first track carries the bass" } else { "The bass changes hands" })
        }
        _ if a.playing && b.playing => (Target::Fader2, "Two grooves overlap"),
        _ if b.playing => (Target::Play2, "The second track takes over"),
        _ if !a.playing => (Target::Listen, "A beat of space"),
        _ => (Target::Play1, "Listen for the end of the phrase"),
    };
    (snap, target, description)
}

pub(crate) fn view(s: &State) -> El {
    let g = &s.learn.game;
    let page = row().grow(1.0).min_h(0.0).fill(BG).child(rail(s));
    let Some(lesson) = &g.lesson else {
        return page;
    };
    let skill = lesson.exercise;
    let (intro, zone, _) = explanation(skill);
    let mut body = col().grow(1.0).min_w(0.0).min_h(0.0).scroll(ScrollSpec::default());
    let mut copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(14.0)
        .child(text(lesson.title.as_deref().unwrap_or(name(skill))).font(TextStyle::new(32.0, 730.0).tracking(-0.8)).color(INK).wrap())
        .child(
            text(lesson.listen_for.as_deref().unwrap_or(intro))
                .font(TextStyle::new(15.0, 500.0))
                .color(SECONDARY)
                .wrap(),
        );
    if let Some(error) = &g.error {
        copy = copy.child(text(error).color(practise::rb_amber()).wrap());
    }
    let mut actions = row().center_y().gap(8.0).flex_wrap();
    if g.cues.is_some() {
        let playing = s.learn.playback.is_some();
        actions = actions
            .child(control(
                if playing { "Stop demo" } else { "Hear the demo" },
                if playing { "pause" } else { "play" },
                false,
                "lesson-example-audio",
                preview,
            ))
            .child(control("Try on decks", "practise", true, "load-lesson", |s| prepare(s, false)));
    } else if g.pair.is_none() {
        actions = actions.child(control("Choose tracks", "practise", true, "choose-on-decks", |s| {
            crate::switch_tab(s, Tab::Practise)
        }));
    } else if g.error.is_none() {
        actions = actions.child(text("Finding cue points…").color(MUTED));
    }
    copy = copy.child(actions.child(control("Ask agent", "sparkle", false, "lesson-ask", |s| {
        crate::agent::open_with_prompt(s, "Can you walk me through this move?");
    })));
    if lesson.video_id.is_some() {
        copy = copy.child(
            text(format!("{}    ·    {}", lesson.evidence, lesson.source))
                .font(TextStyle::new(13.0, 600.0))
                .color(INK)
                .wrap(),
        );
    }
    let tint =
        g.pair.and_then(|pair| s.covers.accent(pair[if skill == Exercise::Cue { 1 } else { 0 }])).unwrap_or(ACCENT);
    let mut top = row()
        .px(26.0)
        .py(24.0)
        .gap(24.0)
        .center_y()
        .fill(SURFACE)
        .radial_gradient([0.86, 0.3], [570.0, 320.0], [(0.0, tint.alpha(0.28)), (1.0, Color::TRANSPARENT)])
        .child(copy);
    if let Some((id, at)) = reference(s, lesson) {
        let title = s.learn.videos().iter().find(|v| v.video_id == id).map(|v| v.title.clone()).unwrap_or_default();
        top = top.child(clickable(
            col()
                .w(304.0)
                .gap(8.0)
                .child(
                    el().size(304.0, 171.0).child(video::poster(s, &id, 304.0, 171.0)).child(
                        row()
                            .absolute(10.0, 128.0)
                            .h(32.0)
                            .px(10.0)
                            .center_y()
                            .gap(8.0)
                            .radius(5.0)
                            .fill(Color::BLACK.alpha(0.84))
                            .child(kit::icon("play", 16.0, INK))
                            .child(
                                text(format!("Watch at {}", clock(at))).font(TextStyle::new(13.0, 650.0)).color(INK),
                            ),
                    ),
                )
                .child(text(title).font(TextStyle::new(12.0, 550.0)).color(SECONDARY).truncate()),
            "Watch the source video",
            "lesson-video",
            move |s| watch_reference(s, &id, at),
        ));
    }
    body = body.child(top);
    if let (Some(pair), Some(cues), Some(analyses)) = (g.pair, g.cues, &g.analyses) {
        let mut stage = col().px(26.0).py(18.0).gap(14.0);
        let from_video = lesson.video_id.is_some();
        let actual = lesson.matches.iter().zip(pair).filter(|(m, id)| **m == Some(*id)).count();
        let caption = if pair[0] == pair[1] && matches!(skill, Exercise::Bass | Exercise::Blend) {
            "One track on both decks"
        } else if !from_video {
            if matches!(skill, Exercise::Loop | Exercise::Cue) { "Your practice track" } else { "Your practice tracks" }
        } else {
            match actual {
                2 => "Both titles matched in your library",
                1 => "One title matched. The other track is a substitute.",
                _ => "Practice with your own tracks",
            }
        };
        stage = stage.child(text(caption).font(TextStyle::new(16.0, 650.0)).color(INK));
        let mut tracks = row().gap(20.0);
        let demo = s.learn.playback.as_ref().map(|engine| demonstration(lesson, engine));
        for (i, id) in pair.into_iter().enumerate() {
            if (skill == Exercise::Cue && i == 0) || (skill == Exercise::Loop && i == 1) {
                continue;
            }
            let tint = deck_color(i);
            let track = s.data.as_ref().and_then(|d| d.tracks.iter().find(|t| t.id == id));
            let bpm = s.facts.get(&id).and_then(|f| f.bpm);
            let duration = track.and_then(|t| t.duration).unwrap_or(analyses[i].duration).max(1.0);
            let pos = demo.as_ref().map_or(cues[i], |(snap, _, _)| snap.decks[i].position_sec);
            let mut card = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .child(
                    row()
                        .center_y()
                        .gap(10.0)
                        .child(kit::cover(s, id, 46.0))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(3.0)
                                .child(
                                    text(track_title(s, Some(id)))
                                        .font(TextStyle::new(15.0, 650.0))
                                        .color(INK)
                                        .truncate(),
                                )
                                .child(
                                    text(track.and_then(|t| t.artist.as_deref()).unwrap_or(""))
                                        .font(TextStyle::new(12.0, 500.0))
                                        .color(SECONDARY)
                                        .truncate(),
                                ),
                        )
                        .child(
                            text(format!("{} BPM", crate::keys::bpm(bpm)))
                                .font(TextStyle::new(13.0, 650.0))
                                .color(tint),
                        ),
                )
                .child(practise::overview_wave(
                    Some(analyses[i].clone()),
                    s.overviews.get(&id).cloned(),
                    (pos / duration) as f32,
                    52.0,
                ));
            let label = if from_video && lesson.matches[i] != Some(id) { "   ·   Practice substitute" } else { "" };
            card = card.child(
                text(format!("Deck {}     {}{}", i + 1, clock(pos as u64), label))
                    .font(TextStyle::new(12.0, 600.0))
                    .color(tint),
            );
            tracks = tracks.child(card);
        }
        stage = stage.child(tracks);
        let showing_demo = demo.is_some();
        let (snap, target, description) = demo.unwrap_or_else(|| {
            let snap = practise::current_snapshot(s);
            let step = g.start();
            let (target, _, hint) = instruction(s, &snap, step);
            (snap, target, hint)
        });
        let description = if showing_demo { description } else { lesson.try_it.as_deref().unwrap_or(description) };
        let focus = if showing_demo { "Demo playback".to_string() } else { format!("Start here   /   {zone}") };
        stage = stage.child(
            row()
                .center_y()
                .gap(20.0)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(8.0)
                        .child(text(focus).font(TextStyle::new(13.0, 600.0)).color(SECONDARY))
                        .child(text(description).font(TextStyle::new(16.0, 600.0)).color(INK).wrap()),
                )
                .child(controller(&snap, target, None)),
        );
        let mut practice = row().gap(8.0).center_y().flex_wrap();
        if lesson.guide.is_empty() && g.short.is_some() && skill != Exercise::Cue {
            practice = practice.child(control("Two-bar drill", "loop", false, "lesson-short", |s| prepare(s, true)));
        }
        if lesson.guide.is_empty() && skill == Exercise::Cut {
            practice = practice.child(control(
                if g.alternate { "Use a direct cut" } else { "Try a beat of silence" },
                "transition",
                g.alternate,
                "variation",
                |s| {
                    s.learn.playback = None;
                    s.learn.game.alternate = !s.learn.game.alternate;
                },
            ));
        }
        if lesson.completed || s.learn.lessons.iter().any(|l| l.key == lesson.key && l.completed) {
            practice = practice.child(control("Next lesson", "skipFwd", false, "lesson-next", next_lesson));
        }
        body = body.child(stage.child(practice));
    }
    page.child(body)
}

fn deck_color(i: usize) -> Color {
    if i == 0 { practise::srgb_color(93, 190, 255) } else { practise::srgb_color(255, 133, 98) }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Target {
    Play1,
    Play2,
    Cue1,
    Cue2,
    Low,
    Fader1,
    Fader2,
    Sync,
    Loop,
    Effect,
    Cross,
    Listen,
}

pub(super) fn instruction<'a>(s: &'a State, snap: &LiveEngineSnapshot, step: Step) -> (Target, &'a str, &'a str) {
    use Target::*;
    let g = &s.learn.game;
    let [a, b] = &snap.decks;
    if matches!(step, Step::Listen | Step::Lead | Step::Launch) && !(0.05..0.95).contains(&snap.crossfader) {
        return (Cross, "Center the crossfader", "Keep both sides open so you can hear either track.");
    }
    if snap.master_level <= 0.001 && step != Step::ListenBack {
        return (Listen, "Bring up the master", "Start low and raise MASTER LEVEL until you can hear the music.");
    }
    match step {
        Step::Guided(i) => {
            let stage = &g.lesson.as_ref().unwrap().guide[i];
            let pending = stage.until.iter().copied()
                .find(|signal| !met(*signal, snap, practise::beat_fx(s), None));
            let target = match pending.unwrap_or(stage.until[0]) {
                Signal::Hear1 | Signal::Play1 => Play1,
                Signal::Hear2 | Signal::Play2 => Play2,
                Signal::Cue1 => Cue1,
                Signal::Cue2 => Cue2,
                Signal::CrossLeft | Signal::CrossCenter | Signal::CrossRight => Cross,
                Signal::Fader1Up | Signal::Fader1Down => Fader1,
                Signal::Fader2Up | Signal::Fader2Down => Fader2,
                Signal::Low1Cut | Signal::Low2Cut | Signal::Low1Center | Signal::Low2Center => Low,
                Signal::TemposMatched => Sync,
                Signal::Loop1In | Signal::Loop1Repeating | Signal::Loop1Off => Loop,
                Signal::EchoOn | Signal::EchoOff => Effect,
            };
            (target, &stage.title, &stage.instruction)
        }
        Step::Listen | Step::Launch if b.fader <= 0.05 => {
            (Fader2, "Bring up channel 2", "Raise the right channel fader so the track will be audible.")
        }
        Step::Listen => {
            (Play2, "Hear the entrance", "Press PLAY on the right deck. Listen for the first sound you recognize.")
        }
        Step::Rewind => (
            Cue2,
            "Catch that sound again",
            "Press CUE on the right deck. The track will stop at the same starting point.",
        ),
        Step::Launch => (Play2, "Play it from the cue", "Press PLAY again. Listen for the same opening sound."),
        Step::Lead if a.fader <= 0.05 => {
            (Fader1, "Bring up channel 1", "Raise the left channel fader before starting the track.")
        }
        Step::Lead => (Play1, "Start the lead-in", "Press PLAY on the left deck. Find the pulse in the kick."),
        Step::LoopIn => (Loop, "Catch the start", "Press IN on the first beat of a bar. Count one, two, three, four."),
        Step::LoopOut if a.loop_active => (Loop, "Hear it come around", "Listen to the start of the bar as it repeats."),
        Step::LoopOut => (Loop, "Close the loop", "Press OUT on the next one. Listen to the seam as the bar repeats."),
        Step::ExitLoop => {
            (Loop, "Let the track move on", "Press 4 BEAT / EXIT on the one. Listen for the music that follows.")
        }
        Step::Match if b.fader > 0.08 => {
            (Fader2, "Keep the new track quiet", "Lower channel 2 before bringing in the next groove.")
        }
        Step::Match if g.exercise() == Exercise::Bass && b.eq[0] >= 0.15 => {
            (Low, "Leave room for the kick", "Turn the right LOW knob down. The first track will carry the bass.")
        }
        Step::Match => (Sync, "Match the tempo", "Use BEAT SYNC on the right deck, or match its tempo by ear."),
        Step::Enter => (
            Play2,
            "Start them together",
            "On the next phrase, press PLAY on the right. Use the jog wheel if the kicks drift.",
        ),
        Step::Raise => {
            (Fader2, "Bring the second groove in", "Ease up channel 2. Listen for a steady pulse as the parts overlap.")
        }
        Step::Exchange => {
            (Low, "Hand over the bass", "On a phrase change, turn down LOW 1 and bring LOW 2 back to noon.")
        }
        Step::Effect => (
            Effect,
            "Catch the last sound",
            "Set BEAT FX to CH1 with LEVEL/DEPTH near noon. Switch it on over the last word or kick.",
        ),
        Step::Tail => (Fader1, "Let the echo ring", "Pull channel 1 down. Listen as the repeats fade out."),
        Step::Dry => (Effect, "Clear the effect", "Turn BEAT FX off before you start the next track."),
        Step::Switch if b.fader <= 0.05 => {
            (Fader2, "Ready the next track", "Bring up channel 2 so the track will play at full level.")
        }
        Step::Switch if g.exercise() == Exercise::Echo => {
            (Play2, "Start the new tempo", "Start deck 2 in the space after the echo.")
        }
        Step::Switch if g.alternate => (
            Fader1,
            "Leave a little air",
            "Drop channel 1 at the change. Leave a beat of silence before starting deck 2.",
        ),
        Step::Switch if a.position_sec < g.change => {
            (Play2, "Trade the downbeat", "As the build ends, start deck 2 and lower channel 1 in one motion.")
        }
        Step::Switch => (Play2, "Find your opening", "Bring in deck 2 when it feels right, or retry the lead-in."),
        Step::Finish if !b.playing => (Play2, "Bring it back", "Press PLAY on the right deck to hear the new track."),
        Step::Finish if snap.crossfader <= 0.05 => (Cross, "Open the right side", "Move the crossfader to the middle."),
        Step::Finish if b.fader <= 0.05 => {
            (Fader2, "Bring up the new track", "Raise the right channel fader so you can hear the new groove.")
        }
        Step::Finish => (Fader1, "Finish the switch", "Lower channel 1 until only the new track is playing."),
        Step::RetryCut => (
            Listen,
            "Catch the next downbeat",
            "The switch landed outside the change. Retry the lead-in and count the last four beats aloud.",
        ),
        Step::ListenBack => (
            Listen,
            if g.drill { "Try it in context" } else { "You played the move" },
            match g.exercise() {
                Exercise::Cue => "Did you hear the same attack both times?",
                Exercise::Loop => "Did the loop repeat without a skip?",
                Exercise::Bass => "Did the kick stay full when the bass changed hands?",
                Exercise::Blend => "Could you follow one pulse through the mix?",
                Exercise::Echo => "Did the echo leave enough space for the entrance?",
                Exercise::Cut => "Did the second track arrive where you expected it?",
            },
        ),
    }
}

fn controller(snap: &LiveEngineSnapshot, target: Target, fx: Option<f32>) -> El {
    let decks = snap.decks;
    let cross = snap.crossfader;
    let white = practise::srgb_color(184, 188, 199);
    let dark = practise::srgb_color(12, 13, 17);
    let board = canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h).rounded_rect([0.0, 0.0, w, h], 10.0, CONTROL).rounded_rect(
            [1.0, 1.0, w - 2.0, h - 2.0],
            9.0,
            practise::srgb_color(27, 28, 34),
        );
        let circle = |x: f32, y: f32, r: f32| {
            (0..=52)
                .map(|i| {
                    let a = TAU * i as f32 / 52.0;
                    [x + r * a.cos(), y + r * a.sin()]
                })
                .collect::<Vec<_>>()
        };
        let light = |active| if active { ACCENT } else { white.alpha(0.35) };
        for (i, d) in decks.iter().enumerate() {
            let left = i == 0;
            let center = if left { 85.0 } else { 369.0 };
            let x = if left { 22.0 } else { 303.0 };
            let fader = if left { 204.0 } else { 248.0 };
            let play = if left { Target::Play1 } else { Target::Play2 };
            let shade = deck_color(i);
            shape = shape
                .fill(circle(center, 68.0, 48.0), dark)
                .stroke(circle(center, 68.0, 47.0), 1.0, white.alpha(0.34))
                .stroke(circle(center, 68.0, 42.0), 2.0, white.alpha(0.14))
                .fill(circle(center, 68.0, 25.0), CONTROL)
                .stroke(circle(center, 68.0, 25.0), 1.0, shade.alpha(0.65));
            let angle = (d.position_sec * TAU as f64 / 1.8) as f32;
            shape = shape.stroke(
                [
                    [center + 29.0 * angle.sin(), 68.0 - 29.0 * angle.cos()],
                    [center + 40.0 * angle.sin(), 68.0 - 40.0 * angle.cos()],
                ],
                2.5,
                shade,
            );
            for j in 0..8 {
                let px = center - 42.0 + (j % 4) as f32 * 22.0;
                let py = 126.0 + (j / 4) as f32 * 17.0;
                shape = shape.rounded_rect([px, py, 19.0, 14.0], 2.5, shade.alpha(if d.hot_cues[j].is_some() { 0.55 } else { 0.16 }));
            }
            for (y, on) in [(102.0, target == if left { Target::Cue1 } else { Target::Cue2 }), (140.0, target == play)] {
                shape = shape.fill(circle(x, y, 14.0), if on { ACCENT } else { dark }).stroke(
                    circle(x, y, 14.0),
                    1.5,
                    if y == 140.0 && d.playing { practise::rb_green() } else { light(on) },
                );
            }
            shape = shape.fill(
                [[x - 3.0, 134.0], [x + 6.0, 140.0], [x - 3.0, 146.0]],
                if target == play { dark } else { white },
            );
            for j in 0..3 {
                shape = shape.rounded_rect(
                    [center - 69.0 + j as f32 * 20.0, 6.0, 17.0, 8.0],
                    2.0,
                    light(left && target == Target::Loop),
                );
            }
            let selected = target == if left { Target::Fader1 } else { Target::Fader2 };
            shape = shape.rounded_rect([fader - 2.0, 75.0, 4.0, 60.0], 2.0, dark);
            for j in 0..9 {
                shape = shape.rect([fader - 11.0, 75.0 + 7.5 * j as f32, 5.0, 1.0], white.alpha(0.5));
            }
            let y = 132.0 - d.fader * 56.0;
            shape = shape
                .rounded_rect(
                    [fader - 12.0, y - 6.0, 24.0, 12.0],
                    2.0,
                    if selected { ACCENT } else { white.alpha(0.55) },
                )
                .rect([fader - 11.0, y - 1.0, 22.0, 2.0], dark);
            let angle = (d.eq[0] - 0.5) * 5.0;
            shape = shape
                .fill(circle(fader, 39.0, 13.0), dark)
                .stroke(circle(fader, 39.0, 13.0), 2.0, light(target == Target::Low))
                .stroke([[fader, 39.0], [fader + angle.sin() * 11.0, 39.0 - angle.cos() * 11.0]], 2.5, white);
        }
        shape = shape
            .rect([193.0, 150.0, 66.0, 4.0], dark)
            .rounded_rect(
                [188.0 + cross * 66.0, 143.0, 10.0, 18.0],
                2.0,
                if target == Target::Cross { ACCENT } else { white },
            )
            .rounded_rect([410.0, 9.0, 33.0, 16.0], 3.0, light(target == Target::Sync))
            .fill(circle(275.0, 130.0, 10.0), light(target == Target::Effect || fx.is_some()));
        shape
    })
    .size(452.0, 172.0);
    let mut layout = el().size(452.0, 172.0).child(board);
    for (label, x, y, width, color) in [
        ("1", 72.0, 54.0, 26.0, deck_color(0)),
        ("2", 356.0, 54.0, 26.0, deck_color(1)),
        ("CUE", 9.0, 94.0, 26.0, if target == Target::Cue1 { BG } else { INK }),
        ("CUE", 290.0, 94.0, 26.0, if target == Target::Cue2 { BG } else { INK }),
        ("LOW", 186.0, 7.0, 36.0, SECONDARY),
        ("LOW", 230.0, 7.0, 36.0, SECONDARY),
        ("FX", 261.0, 122.0, 28.0, INK),
        ("SYNC", 408.0, 9.0, 37.0, INK),
    ] {
        layout = layout.child(
            el().absolute(x, y)
                .size(width, if y == 54.0 { 28.0 } else { 16.0 })
                .center()
                .child(text(label).font(TextStyle::new(if y == 54.0 { 18.0 } else { 10.0 }, 700.0)).color(color)),
        );
    }
    layout
}

pub(crate) fn guide(s: &State, snap: &LiveEngineSnapshot) -> El {
    let g = &s.learn.game;
    let Some(step) = g.step else { return el() };
    let (target, title, hint) = instruction(s, snap, step);
    let hint = g.lesson.as_ref().and_then(|l| (step == Step::ListenBack).then_some(l.reflect.as_deref()).flatten()).unwrap_or(hint);
    let mut controls = row().gap(8.0).center_y().flex_wrap();
    if matches!(step, Step::ListenBack | Step::RetryCut) {
        if let Some(id) = g.take {
            controls = controls
                .child(control("Listen back", "play", false, "guide-take", move |s| super::super::open_take(s, id)));
        }
        if step == Step::RetryCut {
            controls = controls.child(control("Retry", "undo", true, "guide-retry", practise::retry));
        } else if !snap.recording && !snap.decks.iter().any(|d| d.playing) {
            controls = controls.child(control(
                if g.drill { "Full lesson" } else { "Next lesson" },
                "chevronRight",
                true,
                "guide-next",
                |s| if s.learn.game.drill { prepare(s, false) } else { next_lesson(s) },
            ));
        } else {
            let hint = if snap.recording { "Stop recording to continue" } else { "Pause to continue" };
            controls = controls.child(text(hint).font(TextStyle::new(13.0, 550.0)).color(MUTED));
        }
    }
    controls = controls.child(control("Lessons", "list", false, "guide-back", back));
    let copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(14.0)
        .child(text(title).font(TextStyle::new(25.0, 700.0).tracking(-0.5)).color(INK))
        .child(text(hint).font(TextStyle::new(16.0, 500.0)).color(SECONDARY).wrap())
        .child(controls);
    let lesson = g.lesson.as_ref().and_then(|l| l.title.as_deref()).unwrap_or(name(g.exercise()));
    let label = if g.drill { format!("{lesson}   /   Short drill") } else { lesson.into() };
    col()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .fill(BG)
        .child(
            row()
                .px(32.0)
                .h(44.0)
                .center_y()
                .justify_between()
                .fill(RAISED)
                .child(text(label).font(TextStyle::new(14.0, 650.0)).color(INK))
                .child(
                    text(if practise::flx4_connected(s) {
                        "FLX4 connected    ·    Press BROWSE to retry"
                    } else {
                        "FLX4 disconnected"
                    })
                    .font(TextStyle::new(12.0, 550.0))
                    .color(SECONDARY),
                ),
        )
        .child(row().px(38.0).py(26.0).gap(42.0).center_y().child(copy).child(controller(
            snap,
            target,
            practise::beat_fx(s),
        )))
}
