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

const ROUNDS: [&str; 3] = ["Guided", "Recall", "Solo"];

fn stars(earned: u8) -> El {
    let mut strip = row().gap(4.0).center_y();
    for i in 0..3 {
        let filled = i < earned;
        strip = strip.child(kit::icon(if filled {"starFill"} else {"star"}, 17.,
            if filled { practise::rb_amber() } else { MUTED }));
    }
    strip
}

fn course(s: &State) -> El {
    let mut strip = row().center_y().gap(8.).px(26.).py(12.).fill(BG);
    for (i, skill) in Exercise::PATH.into_iter().enumerate() {
        let active = s.learn.game.exercise() == skill;
        let earned = s.learn.lessons.iter().find(|l| l.key == skill.key())
            .map_or(0, |l| l.stars.max(u8::from(l.completed)));
        let mut progress = row().gap(3.);
        for j in 0..3 {
            progress = progress.child(el().grow(1.).h(3.).radius(1.5)
                .fill(if j < earned { practise::rb_amber() } else { LINE }));
        }
        strip = strip.child(clickable(
            col().gap(10.).grow(1.).min_w(0.).px(12.).py(10.).radius(6.)
                .fill(if active { RAISED } else { Color::TRANSPARENT }).hover_fill(CONTROL)
                .child(row().gap(9.).center_y()
                    .child(text(format!("{:02}",i+1)).font(TextStyle::new(12.,700.)).color(if active {ACCENT} else {MUTED}))
                    .child(text(["Cue", "Loop", "Cut", "Blend", "Bass swap", "Echo out"][i])
                        .font(TextStyle::new(15.,700.)).color(if active {INK} else {SECONDARY}).truncate()))
                .child(progress),
            name(skill), format!("lesson-{}",skill.key()), move |s|choose(s,Lesson::course(skill))));
    }
    strip
}

fn videos(s: &State) -> El {
    let active = s.learn.game.lesson.as_ref();
    let mut list = col().px(26.).py(16.).gap(5.)
        .child(row().center_y().gap(10.).mb(6.)
            .child(text("From your videos").font(TextStyle::new(17.,700.)).color(INK))
            .child(el().grow(1.))
            .child(control("Choose a video","plus",false,"lessons-videos", |s| {
                video::cancel(s);
                s.learn.game.study = true;
                s.learn.takes = false;
                if !matches!(s.learn.selected, Some(super::super::SelectedItem::Video(_))) {
                    s.learn.selected = None;
                    super::super::ensure_selection(s);
                }
            })));
    for lesson in s.learn.lessons.iter().filter(|l| l.video_id.is_some()) {
        let item = lesson.clone();
        let id = lesson.video_id.as_deref().unwrap();
        let selected = active.is_some_and(|l| l.key == lesson.key);
        list = list.child(clickable(
            row().gap(14.).px(10.).h(58.).center_y().radius(6.)
                .fill(if selected { RAISED } else { Color::TRANSPARENT }).hover_fill(CONTROL)
                .child(video::poster(s,id,72.,40.))
                .child(col().grow(1.).min_w(0.).gap(3.)
                    .child(text(lesson.title.as_ref().unwrap_or(&lesson.source)).font(TextStyle::new(14.,670.)).color(INK).truncate())
                    .child(text(format!("{}    ·    {}", clock(lesson.moment),lesson.source)).font(TextStyle::new(12.,500.)).color(SECONDARY).truncate()))
                .child(text(name(lesson.exercise)).font(TextStyle::new(13.,550.)).color(SECONDARY))
                .child(stars(lesson.stars.max(u8::from(lesson.completed))))
                .child(kit::icon("chevronRight",16.,MUTED)),
            &lesson.source, format!("saved-lesson-{}",lesson.key), move |s| choose(s,item.clone())));
    }
    list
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
        Exercise::Loop => (Target::LoopIn, "Hear the same bar come around three times"),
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

pub(crate) fn view(s: &State, width: f32) -> El {
    let g = &s.learn.game;
    let mut page = col().grow(1.).min_w(0.).min_h(0.).fill(BG).scroll(ScrollSpec::default()).child(course(s));
    let Some(lesson) = &g.lesson else {return page.child(videos(s))};
    let skill = lesson.exercise;
    let (intro, _, _) = explanation(skill);
    let earned = g.stars();
    let round = earned.min(2) as usize;
    let playing = s.learn.playback.is_some();
    let demo = s.learn.playback.as_ref().map(|engine| demonstration(lesson,engine));
    let (snap,target,hint) = demo.clone().unwrap_or_else(|| {
        let snap = practise::current_snapshot(s);
        let (target,_,hint) = instruction(s,&snap,g.start());
        (snap,target,hint)
    });
    let mut copy = col().grow(1.).min_w(0.).gap(14.)
        .child(row().center_y().gap(14.).child(stars(earned))
            .child(text(if earned==3 {"All three rounds cleared"} else {ROUNDS[round]})
                .font(TextStyle::new(14.,680.)).color(INK)))
        .child(text(lesson.title.as_deref().unwrap_or(name(skill))).font(TextStyle::new(34.,740.).tracking(-0.9)).color(INK).wrap())
        .child(text(if playing {hint} else {lesson.listen_for.as_deref().unwrap_or(intro)})
            .font(TextStyle::new(16.,510.)).color(SECONDARY).wrap());
    if let Some(error) = &g.error {copy=copy.child(text(error).color(practise::rb_amber()).wrap());}
    let mut actions = row().center_y().gap(8.).flex_wrap();
    if g.cues.is_some() {
        let play = ["Start guided round", "Play from memory", "Start solo round", "Play again"][earned as usize];
        actions = actions
            .child(clickable(row().center_y().gap(8.).px(16.).h(40.).radius(6.).fill(ACCENT)
                .hover_fill(practise::srgb_color(255,149,109))
                .child(kit::icon("play",17.,BG))
                .child(text(play).font(TextStyle::new(14.,730.)).color(BG)),
                play,"load-lesson",|s| prepare(s,false)))
            .child(control(if playing {"Stop demo"} else {"Hear the demo"}, if playing {"pause"} else {"headphones"},
                false, "lesson-example-audio",preview));
    } else if g.pair.is_none() {
        actions = actions.child(control("Choose tracks","practise",true,"choose-on-decks",|s|crate::switch_tab(s,Tab::Practise)));
    } else if g.error.is_none() { actions=actions.child(text("Finding cue points…").color(MUTED)); }
    copy=copy.child(actions)
        .child(text(["Follow the lights, then try with fewer hints.", "Follow the lights without the written steps.", "Play the move without prompts.", "Replay solo or choose another move."][earned as usize])
            .font(TextStyle::new(13.,550.)).color(SECONDARY).wrap());
    let mut tools = row().center_y().gap(4.).flex_wrap()
        .child(control("Ask agent","sparkle",false,"lesson-ask",|s|crate::agent::open_with_prompt(s,"Can you walk me through this move?")));
    if lesson.guide.is_empty() && g.short.is_some() && skill != Exercise::Cue {
        tools = tools.child(control("Two-bar warm-up","loop",false,"lesson-short",|s|prepare(s,true)));
    }
    if lesson.guide.is_empty() && skill == Exercise::Cut {
        tools=tools.child(control(if g.alternate {"Direct cut"} else {"Leave one beat"},"transition",false,"variation",|s| {
            s.learn.playback=None;
            s.learn.game.alternate=!s.learn.game.alternate;
        }));
    }
    if earned>0 {tools=tools.child(control("Next move","skipFwd",false,"lesson-next",next_lesson));}
    let tint = g.pair.and_then(|p|s.covers.accent(p[usize::from(skill==Exercise::Cue)])).unwrap_or(ACCENT);
    let mut feature = if width<900. {col()} else {row()};
    feature=feature.gap(28.).px(34.).py(22.).center_y().fill(SURFACE)
        .radial_gradient([0.77,0.36],[630.,380.],[(0.,tint.alpha(0.28)),(1.,Color::TRANSPARENT)])
        .child(copy).child(controller(&snap,target,None,(width*0.41).clamp(340.,570.)));
    page=page.child(feature);
    let mut footer = row().px(26.).py(10.).gap(12.).center_y().fill(SURFACE).child(tools).child(el().grow(1.));
    if let Some((id, at))=reference(s,lesson) {
        let video_title=s.learn.videos().iter().find(|v|v.video_id==id).map(|v|v.title.clone()).unwrap_or_default();
        footer=footer.child(clickable(row().center_y().gap(10.).shrink().min_w(0.).px(8.).py(4.).radius(5.).hover_fill(CONTROL)
            .child(video::poster(s,&id,64.,36.))
            .child(col().gap(2.).min_w(0.).shrink()
                .child(text(format!("Watch at {}",clock(at))).font(TextStyle::new(13.,700.)).color(INK))
                .child(text(if lesson.video_id.is_some(){lesson.evidence.clone()}else{video_title})
                    .font(TextStyle::new(12.,500.)).color(SECONDARY).truncate())),
            "Watch this part","lesson-video",move|s|watch_reference(s,&id,at)));
    }
    page=page.child(footer);
    if let (Some(pair),Some(cues),Some(analyses))=(g.pair,g.cues,&g.analyses) {
        let mut tracks=row().gap(24.).px(30.).py(16.).border_sides([0.,0.,1.,0.],LINE);
        for (i,id) in pair.into_iter().enumerate() {
            if (skill==Exercise::Cue && i==0)||(skill==Exercise::Loop && i==1){continue;}
            let track=s.data.as_ref().and_then(|d|d.tracks.iter().find(|t|t.id==id));
            let bpm=s.facts.get(&id).and_then(|f|f.bpm);
            let duration=track.and_then(|t|t.duration).unwrap_or(analyses[i].duration).max(1.);
            let pos=demo.as_ref().map_or(cues[i],|(snap,_,_)|snap.decks[i].position_sec);
            let label=if lesson.video_id.is_some() && lesson.matches[i]!=Some(id) {"   ·   Substitute"} else {""};
            let tint=deck_color(i);
            tracks=tracks.child(col().grow(1.).min_w(0.).gap(9.)
                .child(row().gap(10.).center_y()
                    .child(kit::cover(s,id,38.))
                    .child(col().gap(2.).min_w(0.).grow(1.)
                        .child(text(track_title(s,Some(id))).font(TextStyle::new(15.,670.)).color(INK).truncate())
                        .child(text(format!("Deck {}     {}{}",i+1,clock(pos as u64),label))
                            .font(TextStyle::new(12.,560.)).color(tint).truncate()))
                    .child(text(format!("{} BPM",crate::keys::bpm(bpm))).font(TextStyle::new(13.,650.)).color(SECONDARY)))
                .child(practise::overview_wave(Some(analyses[i].clone()),s.overviews.get(&id).cloned(),(pos/duration) as f32,44.)));
        }
        page=page.child(tracks);
    }
    if let Some(move_text)=&lesson.try_it {
        page=page.child(text(move_text).px(30.).pt(12.).font(TextStyle::new(14.,500.)).color(SECONDARY).wrap());
    }
    page.child(videos(s))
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
    Low1,
    Low2,
    Master,
    Fader1,
    Fader2,
    Sync,
    LoopIn,
    LoopOut,
    LoopExit,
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
        return (Master, "Bring up the master", "Start low and raise MASTER LEVEL until you can hear the music.");
    }
    if g.exercise() == Exercise::Bass && !g.bass_ready && !met(Signal::Low1Center, snap, None, None) {
        return (Low1, "Bring the bass back", if a.eq_kills[0] {
            "Release the LOW cut on deck 1, then turn LOW to noon."
        } else {
            "Return LOW on deck 1 to noon so the first track carries the bass."
        });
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
                Signal::Low1Cut | Signal::Low1Center => Low1,
                Signal::Low2Cut | Signal::Low2Center => Low2,
                Signal::TemposMatched => Sync,
                Signal::Loop1In => LoopIn,
                Signal::Loop1Repeating if a.loop_active => Listen,
                Signal::Loop1Repeating => LoopOut,
                Signal::Loop1Off => LoopExit,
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
        Step::LoopIn => (LoopIn, "Catch the start", "Press IN on the first beat of a bar. Count one, two, three, four."),
        Step::LoopOut if a.loop_active => (Listen, "Hear it come around", "Listen to the start of the bar as it repeats."),
        Step::LoopOut => (LoopOut, "Close the loop", "Press OUT on the next one. Listen to the seam as the bar repeats."),
        Step::ExitLoop => {
            (LoopExit, "Let the track move on", "Press 4 BEAT / EXIT on the one. Listen for the music that follows.")
        }
        Step::Match if b.fader > 0.08 => {
            (Fader2, "Keep the new track quiet", "Lower channel 2 before bringing in the next groove.")
        }
        Step::Match if g.exercise() == Exercise::Bass && b.eq[0] >= 0.15 => {
            (Low2, "Leave room for the kick", "Turn the right LOW knob down. The first track will carry the bass.")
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

fn controller(snap: &LiveEngineSnapshot, target: Target, fx: Option<f32>, width: f32) -> El {
    use rune::{Pixels, SurfaceFit};
    use Target::*;
    thread_local! {
        static FLX4: (Pixels, Pixels, Pixels) = {
            let (width, _, rgba) = rune::image::png_rgba_bytes(include_bytes!("../../../../assets/ddj-flx4.png")).unwrap();
            let part = |x: usize, y: usize, w: usize, h: usize| {
                let mut pixels = Vec::with_capacity(w*h*4);
                for line in y..y+h {
                    let offset = (width as usize*line + x)*4;
                    pixels.extend_from_slice(&rgba[offset..offset+w*4]);
                }
                Pixels::from_rgba(w as u32, h as u32, pixels)
            };
            (part(80,196,1632,924),part(791,879,74,32),part(880,1019,32,74))
        };
    }
    let decks = snap.decks;
    let scale = width / 1632.0;
    let (w,h) = (1632.*scale,924.*scale);
    let cross = 750.0 + snap.crossfader*132.0;
    let faders = decks.map(|d| 765.0 - d.fader*132.0);
    let (label, x, y, radius) = match target {
        Play1 => ("1   PLAY",78.,819.,56.),
        Play2 => ("2   PLAY",1142.,819.,56.),
        Cue1 => ("1   CUE",78.,724.,56.),
        Cue2 => ("2   CUE",1142.,724.,56.),
        LoopIn => ("1   IN",78.,110.,39.),
        LoopOut => ("1   OUT",164.,110.,39.),
        LoopExit => ("1   4 BEAT / EXIT",250.,110.,38.),
        Low1 => ("1   LOW",748.,395.,43.),
        Low2 => ("2   LOW",884.,395.,43.),
        Low => ("LOW   1 + 2",748.,395.,43.),
        Fader1 => ("1   CH FADER",748.,faders[0],53.),
        Fader2 => ("2   CH FADER",884.,faders[1],53.),
        Effect => ("BEAT FX",1008.,765.,43.),
        Sync => ("2   BEAT SYNC",1554.,110.,38.),
        Master => ("MASTER LEVEL",1008.,147.,44.),
        Cross => ("CROSSFADER",cross,860.,50.),
        Listen => ("",0.,0.,0.),
    };
    let jog: f32 = if matches!(target, Fader2 | Play2 | Cue2 | Low2 | Effect | Master | Sync) {1348.} else {283.};
    let tag_width = 30.0 + label.len() as f32 * 6.0;
    let mut plate = FLX4.with(|(base,_,_)| el().size(w,h).pixels_fit(base,SurfaceFit::Fill));
    let controls = canvas_with(move |_, _| {
        let mut s = Shape::new().view_box(1632.,924.);
        let black = practise::srgb_color(12,12,13);
        let rail = practise::srgb_color(40,40,42);
        let circle = |cx: f32, cy: f32, r: f32| (0..=48).map(|i| {
            let a = TAU * i as f32 / 48.;
            [cx + r*a.cos(), cy + r*a.sin()]
        }).collect::<Vec<_>>();
        s = s.rect([795.,821.,42.,79.],rail).rect([736.,855.,162.,10.],black);
        for (i,d) in decks.iter().enumerate() {
            let fader = 748.+136.*i as f32;
            let offset = 1064.*i as f32;
            s = s.rect([fader-42.,678.,84.,43.],rail).rect([fader-5.,623.,10.,154.],black);
            for n in 0..=10 {
                let y = 633.+n as f32*13.2;
                for x in [fader-39., fader+6.] {
                    s = s.rect([x,y-1.,33.,2.], INK.alpha(0.62));
                }
            }
            for (j, gain) in [d.trim,d.eq[2],d.eq[1],d.eq[0],d.cfx].into_iter().enumerate() {
                let cy = [147.,229.,312.,395.,477.][j];
                let a = (gain-0.5)*5.0;
                s = s.fill(circle(fader,cy,21.),black)
                    .stroke([[fader,cy],[fader+21.*a.sin(),cy-21.*a.cos()]],5.,INK);
            }
            let vu = 801. + 30.*i as f32;
            for n in 0..5 {
                let color = if d.peak_level > [0.01,0.08,0.25,0.55,0.95][n] {
                    [practise::rb_green(),practise::rb_green(),practise::rb_amber(),practise::rb_amber(),practise::rb_red()][n]
                } else {black};
                s = s.rect([vu-4.,359.-n as f32*28.7,8.,24.],color);
            }
            if d.playing {
                let angle = (d.position_sec * f64::from(TAU) / 1.8) as f32;
                s = s.stroke(circle(78.+offset,819.,42.),7.,practise::rb_green())
                    .stroke([170.,211.].map(|r| [283.+offset+r*angle.sin(),397.-r*angle.cos()]),6.,deck_color(i));
            }
            for (j,cue) in d.hot_cues.iter().enumerate() {
                if cue.is_some() {
                    s = s.rounded_rect([145.+offset+75.*(j%4) as f32,735.+75.*(j/4) as f32,51.,52.],4.,deck_color(i).alpha(0.8));
                }
            }
        }
        if fx.is_some() || decks.iter().any(|d| d.echo_send) {
            s = s.stroke(circle(1008.,765.,30.),7.,practise::rb_amber());
        }
        if target != Listen {
            let length = (jog-x).hypot(397.-y);
            let edge = [x+(jog-x)*radius/length,y+(397.-y)*radius/length];
            s = s.stroke([edge,[jog,397.]],6.,black).stroke([edge,[jog,397.]],3.,ACCENT);
            for cx in [Some(x),(target == Low).then_some(884.)].into_iter().flatten() {
                s = s.stroke(circle(cx,y,radius),14.,black)
                    .stroke(circle(cx,y,radius),8.,ACCENT);
            }
        }
        s
    }).absolute(0.,0.).size(w,h);
    plate = plate.child(controls);
    FLX4.with(|(_,channel,xfader)| {
        for (i, pos) in faders.into_iter().enumerate() {
            plate = plate.child(el().absolute((711.+136.*i as f32)*scale,(pos-16.)*scale)
                .size(74.*scale,32.*scale).pixels_fit(channel,SurfaceFit::Fill));
        }
        plate = plate.child(el().absolute((cross-16.)*scale,823.*scale)
            .size(32.*scale,74.*scale).pixels_fit(xfader,SurfaceFit::Fill));
        if target != Listen {
            plate = plate.child(el().absolute(jog*scale-tag_width*0.5,397.*scale-12.).size(tag_width,24.)
                .fill(ACCENT).radius(4.).center()
                .child(text(label).font(TextStyle::new(11.,750.)).color(BG)));
        }
        plate
    })
}

pub(crate) fn guide(s: &State, snap: &LiveEngineSnapshot) -> El {
    let g = &s.learn.game;
    let Some(step) = g.step else { return el() };
    let (target, title, hint) = instruction(s, snap, step);
    let done = step == Step::ListenBack;
    let hidden = !done && step != Step::RetryCut && !g.revealed && g.round>0;
    let target = if hidden && g.round==2 {Target::Listen} else {target};
    let title = if done && !g.drill && !g.revealed {
        ["Guided round cleared", "Recall round cleared", "Solo round cleared"][g.round as usize]
    } else if hidden { name(g.exercise()) } else {title};
    let hint = if hidden && g.round==2 { "Play from memory. Bring the guide back whenever you need it." }
        else if hidden { "Follow the light on your FLX4." } else {hint};
    let hint = g.lesson.as_ref().and_then(|l| (step == Step::ListenBack).then_some(l.reflect.as_deref()).flatten()).unwrap_or(hint);
    let mut controls = row().gap(8.0).center_y().flex_wrap();
    if hidden {
        controls=controls.child(control("Show guide","list",false,"guide-help",|s| s.learn.game.revealed=true));
    }
    if matches!(step, Step::ListenBack | Step::RetryCut) {
        if done && !g.drill && !snap.recording {
            let next = if g.revealed { "Retry round" } else { ["Play recall round", "Play solo round", "Play again"][g.round as usize] };
            controls = controls.child(control(next, "repeat", true, "guide-again", practise::retry));
        }
        if let Some(id) = g.take {
            controls = controls
                .child(control("Listen back", "play", false, "guide-take", move |s| super::super::open_take(s, id)));
        }
        if step == Step::RetryCut {
            controls = controls.child(control("Retry", "undo", true, "guide-retry", practise::retry));
        } else if !snap.recording && !snap.decks.iter().any(|d| d.playing) {
            controls = controls.child(control(
                if g.drill { "Full lesson" } else { "Next move" },
                "chevronRight",
                g.drill || g.stars()==3,
                "guide-next",
                |s| if s.learn.game.drill { prepare(s, false) } else { next_lesson(s) },
            ));
        } else {
            if snap.recording {
                controls = controls.child(text("Stop recording to listen back").font(TextStyle::new(13.0, 550.0)).color(MUTED));
            }
        }
    }
    controls = controls.child(control("Lessons", "list", false, "guide-back", back));
    let mut copy = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(14.0)
        .child(text(title).font(TextStyle::new(25.0, 700.0).tracking(-0.5)).color(INK))
        .child(text(hint).font(TextStyle::new(16.0, 500.0)).color(SECONDARY).wrap());
    if !done && !matches!(step, Step::RetryCut) && !(hidden && g.round == 2)
        && let Some(analyses) = &g.analyses {
        let side = usize::from(g.exercise()==Exercise::Cue);
        let d = snap.decks[side];
        let beats = &analyses[side].beats;
        let pos = beats.partition_point(|b| b.time <= d.position_sec+0.0001);
        if let Some(beat) = pos.checked_sub(1).and_then(|i| beats.get(i)).filter(|_|d.playing) {
            let mut bar = row().gap(6.).center_y();
            for n in 1..=4 {
                let current = n==beat.beat;
                bar=bar.child(el().size(44.,30.).center().radius(4.)
                    .fill(if current {ACCENT} else {CONTROL})
                    .child(text(n.to_string()).font(TextStyle::new(16.,720.)).color(if current {BG} else {SECONDARY})));
            }
            if side==0 && matches!(g.exercise(),Exercise::Cut|Exercise::Loop|Exercise::Echo) && !d.loop_active {
                let remaining=beats.partition_point(|b| b.time < g.change - 0.05).saturating_sub(pos-1);
                let label = if remaining==0 && (d.position_sec-g.change).abs() < 60./d.bpm.max(1.) {"Now".to_string()}
                    else if remaining==1 {"1 beat".into()} else if remaining>0 {format!("{remaining} beats")} else {String::new()};
                bar=bar.child(text(label).pl(8.).font(TextStyle::new(15.,660.)).color(INK));
            }
            copy=copy.child(bar);
        }
    }
    copy=copy.child(controls);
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
                .child(row().center_y().gap(14.).min_w(0.).shrink()
                    .child(stars(g.stars()))
                    .child(text(label).font(TextStyle::new(14.0, 650.0)).color(INK).truncate().shrink())
                    .child(text(if g.drill {"Warm-up"} else if g.revealed {"Guided practice"} else { ROUNDS[g.round as usize] })
                        .font(TextStyle::new(13.,550.)).color(SECONDARY)))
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
        .child(row().px(32.0).py(10.0).gap(26.0).center_y().child(copy).child(controller(
            snap,
            target,
            practise::beat_fx(s),
            404.,
        )))
}
