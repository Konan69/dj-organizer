use super::*;
use super::engine::{ensure_engine, publish_live_state};
use super::theme::{btn, ink, line, raised, sec};
use backend::practice::{Attempt, AttemptEvent, NewAttemptEvent};
use midi::Deck;
use rune::{El, TextStyle, col, row, text};
use crate::views::studio::model::{Timeline, clock};
use backend::prep::{Draft, Sequence};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Run {
    pub(super) set_id: String,
    name: String,
    notes: String,
    current: usize,
    pairs: Vec<Pair>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Pair {
    tracks: [Id; 2],
    cues: [f64; 2],
    change: f64,
    bars: u8,
    preset: String,
    note: String,
}

impl Run {
    pub(crate) fn from_studio(
        draft: &Draft,
        timeline: &Timeline,
        sequence: Option<&Sequence>,
        selected: usize,
    ) -> Self {
        let run = sequence.and_then(|seq| {
            let first = timeline
                .clips
                .windows(seq.track_ids.len())
                .position(|clips| clips.iter().map(|c| c.id).eq(seq.track_ids.iter().copied()))?;
            let range = first..first + seq.track_ids.len() - 1;
            range.contains(&selected).then_some((seq, range))
        });
        let range = run
            .as_ref()
            .map_or(selected..selected + 1, |(_, range)| range.clone());
        let current = selected - range.start;
        let pairs = range
            .map(|i| {
                let a = &timeline.clips[i];
                let b = &timeline.clips[i + 1];
                let tr = &timeline.transitions[i];
                Pair {
                    tracks: [a.id, b.id],
                    cues: [
                        a.source_at((tr.start - 4.0 * tr.beat).max(a.start)),
                        b.source_start,
                    ],
                    change: a.source_at(tr.start),
                    bars: tr.prep.bars(),
                    preset: tr.prep.preset.unwrap_or_default().label().into(),
                    note: tr.prep.notes.clone(),
                }
            })
            .collect();
        Self {
            set_id: draft.set_id.clone(),
            name: run
                .as_ref()
                .map_or(&draft.name, |(seq, _)| &seq.name)
                .clone(),
            notes: run.map_or_else(String::new, |(seq, _)| seq.notes.clone()),
            current,
            pairs,
        }
    }

    pub(crate) fn load(self, s: &mut State, resume: Option<[f64; 2]>) {
        if recording_secs(s).is_some() || current_snapshot(s).decks.iter().any(|d| d.playing) {
            s.notice = Some("Pause both decks and finish recording before changing pairs.".into());
            return;
        }
        let pair = &self.pairs[self.current];
        let [a, b] = pair.tracks;
        if !pair.tracks.iter().all(|&id| {
            s.backend
                .as_ref()
                .and_then(|db| db.audio_path(id))
                .is_some()
        }) {
            s.notice = Some("A track in this pair is unavailable.".into());
            return;
        }
        if open_pair_on_flx4(
            s,
            a,
            Some(b),
            Some(pair.preset.clone()),
            pair.bars,
            pair.cues.map(Some),
        ) {
            if let Some(positions) = resume {
                for deck in [Deck::One, Deck::Two] {
                    ensure_engine(s).seek(deck, positions[deck.index()]);
                }
                s.practise.restart = Some(positions.map(|p| (p, false)));
                publish_live_state(s);
            }
            s.practise.run = Some(self);
        }
    }

    pub(super) fn event(&self) -> NewAttemptEvent {
        NewAttemptEvent {
            time_sec: 0.0,
            bar: None,
            deck: 0,
            kind: "studio_run".into(),
            value: self.current as f64,
            extra: Some(serde_json::to_string(self).expect("Studio run is serializable")),
        }
    }

    pub(crate) fn recorded(events: &[AttemptEvent]) -> Option<Self> {
        let event = events.iter().find(|e| e.kind == "studio_run")?;
        let run: Self = serde_json::from_str(event.extra.as_deref()?).ok()?;
        run.pairs.get(run.current)?;
        Some(run)
    }

    pub(crate) fn label(&self) -> String {
        format!(
            "{}   ·   Pair {} of {}",
            self.name,
            self.current + 1,
            self.pairs.len()
        )
    }

    pub(crate) fn detail(&self) -> String {
        let pair = &self.pairs[self.current];
        let mut line = format!(
            "Out {}    In {}    ·    {} · {} bars",
            clock(pair.change),
            clock(pair.cues[1]),
            pair.preset,
            pair.bars
        );
        for note in [&self.notes, &pair.note] {
            if !note.trim().is_empty() {
                line.push_str("    /    ");
                line.push_str(note.trim());
            }
        }
        line
    }

    pub(super) fn strip(&self, s: &State) -> El {
        let detail = self.detail();
        let mut bar = row()
            .w_full()
            .h(48.0)
            .pl(16.0)
            .pr(12.0)
            .center_y()
            .gap(6.0)
            .fill(raised())
            .border_sides([0.0, 0.0, 1.0, 0.0], line())
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .mr(6.0)
                    .gap(3.0)
                    .child(
                        text(self.label())
                            .font(TextStyle::new(13.0, 650.0))
                            .color(ink())
                            .truncate(),
                    )
                    .child(
                        text(&detail)
                            .font(TextStyle::new(12.0, 500.0))
                            .color(sec())
                            .help_when_truncated(detail.clone())
                            .truncate(),
                    ),
            );
        if let Some(id) = s.practise.review_take {
            bar = bar.child(btn(
                "Review take",
                "review-sequence-take",
                false,
                false,
                move |s| learn::open_take(s, id),
            ));
        }
        if self.current > 0 {
            bar = bar.child(btn("Previous", "sequence-prev", false, false, |s| {
                if let Some(mut run) = s.practise.run.clone() {
                    run.current -= 1;
                    run.load(s, None);
                }
            }));
        }
        if self.current + 1 < self.pairs.len() {
            bar = bar.child(btn("Next pair", "sequence-next", false, false, |s| {
                if let Some(mut run) = s.practise.run.clone() {
                    run.current += 1;
                    run.load(s, None);
                }
            }));
        }
        bar
    }
}

pub(crate) fn replay(s: &mut State, take: &Attempt, events: &[AttemptEvent], from_learn: bool) {
    let positions = [1, 2].map(|deck| events.iter()
        .find(|e| e.deck == deck && e.kind == "position").map(|e| e.value));
    if let Some(run) = Run::recorded(events) {
        let resume = positions[0].zip(positions[1]).map(|(a, b)| [a, b]);
        run.load(s, resume);
    } else if let Some(a) = take.from_track_id {
        let (bars, cues) = if from_learn { (16, positions) } else { (s.practise.active_bars, [None; 2]) };
        open_pair_on_flx4(s, a, take.to_track_id, None, bars, cues);
    }
}

#[test]
fn recording_preserves_the_selected_handoff_and_its_track_local_cues() -> anyhow::Result<()> {
    use backend::analysis::Source;
    use backend::analysis_write::AnalysisPayload;
    use backend::practice::NewAttempt;
    use backend::prep::{Point, PointKind, Preset};
    let db = backend::Backend::open_in_memory()?;
    let mut draft = db.draft(None)?;
    for name in ["A.wav", "B.wav", "C.wav"] {
        let id = db.register_audio_file(name.as_ref())?;
        db.write_analysis(id, &Source::Rekordbox, &AnalysisPayload {
            duration: Some(180.0), ..Default::default()
        })?;
        draft.track_ids.push(id);
    }
    let [a,b,c] = draft.track_ids[..] else { unreachable!() };
    let point = |time| Point { time, kind: PointKind::Cue, label: String::new() };
    draft.transitions.entry(format!("{a}:{b}")).or_default().mix_in = Some(point(12.0));
    let tr = draft.transitions.entry(format!("{b}:{c}")).or_default();
    tr.mix_out = Some(point(94.0));
    tr.mix_in = Some(point(8.0));
    tr.preset = Some(Preset::EchoOut);
    let seq = Sequence { track_ids: draft.track_ids.clone(), name: "Run".into(), notes: "Leave space".into() };
    let mut state = State::default();
    state.data = Some(db.state()?);
    let timeline = crate::views::studio::model::build(&state, &draft, &HashMap::new());
    let run = Run::from_studio(&draft, &timeline, Some(&seq), 1);
    let take = db.create_attempt(&NewAttempt { from_track_id: Some(b), to_track_id: Some(c), ..Default::default() })?;
    db.record_attempt_events(take.id, &[run.event()])?;
    let saved = Run::recorded(&db.get_attempt(take.id)?.unwrap().1).unwrap();
    assert_eq!(saved.current, 1);
    assert_eq!(saved.notes, "Leave space");
    assert_eq!(saved.pairs[1].tracks, [b,c]);
    assert_eq!(saved.pairs[1].cues, [92.0,8.0]);
    assert_eq!(saved.pairs[1].bars, 4);
    Ok(())
}
