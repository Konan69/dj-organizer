pub(crate) mod model;
mod paint;
mod panel;
mod playback;

use std::collections::HashMap;
use std::sync::Arc;

use rune::{El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use backend::Id;

use crate::{
    ACCENT, CONTROL, HIGHLIGHT, INK, LINE, MUTED, RAISED, SECONDARY, SURFACE, State, Tab, button,
    clickable, kit,
};

use model::{Analysis, Draft, Prep, Timeline, clock};
use paint::Viewport;
use playback::Audition;

#[derive(Default)]
pub(crate) struct StudioState {
    draft: Option<Draft>,
    pub(crate) analyses: Arc<HashMap<Id, Arc<Analysis>>>,
    timeline: Arc<Timeline>,
    drawing: u64,
    selected: Option<String>,
    pub(super) requested_sequence: Option<backend::prep::Sequence>,
    sequence: Option<usize>,
    notes: TextEdit,
    loading: bool,
    saving: bool,
    error: Option<String>,
    analysis_issue: Option<String>,
    point_menu: Option<panel::Side>,
    width: f32,
    zoom: f64,
    from: f64,
    looping: bool,
    audition: Audition,
}

pub(crate) fn open_transition(s: &mut State, key: String) {
    s.tab = Tab::Studio;
    s.menu = false;
    s.set_picker = None;
    s.modal = None;
    s.studio.selected = Some(key);
    on_open(s);
}

pub(crate) fn on_open(s: &mut State) {
    if s.studio.loading || s.studio.saving {
        return;
    }
    s.studio.loading = true;
    s.studio.error = None;
    s.request(
        |backend| backend.draft(None),
        |s, result| {
            let draft = match result {
                Ok(draft) => draft,
                Err(error) => {
                    s.studio.loading = false;
                    s.studio.error = Some(error);
                    return;
                }
            };
            let d = &s.studio;
            let same_set = d
                .draft
                .as_ref()
                .is_none_or(|old| old.set_id == draft.set_id);
            if !same_set {
                s.studio.selected = None;
                s.studio.sequence = None;
                s.studio.audition.reset();
                s.studio.zoom = 1.0;
                s.studio.from = 0.0;
                s.studio.looping = false;
            }
            let d = &mut s.studio;
            if let Some(i) = d.sequence
                && d.draft.as_ref().and_then(|old| old.sequences.get(i)).map(|seq| &seq.track_ids)
                    != draft.sequences.get(i).map(|seq| &seq.track_ids)
            {
                d.sequence = None;
            }
            d.draft = Some(draft);
            d.point_menu = None;
            d.analysis_issue = None;
            let pending = {
                let ids = &d.draft.as_ref().unwrap().track_ids;
                Arc::make_mut(&mut d.analyses).retain(|id, _| ids.contains(id));
                ids.iter()
                    .copied()
                    .filter(|id| !d.analyses.contains_key(id))
                    .collect::<Vec<_>>()
            };
            if pending.is_empty() {
                complete_load(s);
                return;
            }
            s.request(
                move |backend| {
                    Ok(std::thread::scope(|scope| {
                        pending
                            .into_iter()
                            .map(|id| (id, scope.spawn(move || backend.analysis(id))))
                            .collect::<Vec<_>>()
                            .into_iter()
                            .map(|(id, job)| {
                                (
                                    id,
                                    job.join().unwrap_or_else(|_| {
                                        Err(anyhow::anyhow!("Analysis worker panicked"))
                                    }),
                                )
                            })
                            .collect::<Vec<_>>()
                    }))
                },
                |s, result| {
                    if let Ok(results) = result {
                        let mut unavailable = 0;
                        let analyses = Arc::make_mut(&mut s.studio.analyses);
                        for (id, result) in results {
                            match result {
                                Ok(analysis) => {
                                    analyses.insert(id, Arc::new(analysis));
                                }
                                Err(_) => unavailable += 1,
                            }
                        }
                        if unavailable > 0 {
                            s.studio.analysis_issue =
                                Some(format!("Analysis unavailable for {unavailable} tracks"));
                        }
                    }
                    complete_load(s);
                },
            );
        },
    );
}

fn complete_load(s: &mut State) {
    s.studio.loading = false;
    rebuild(s);
    let d = &mut s.studio;
    if let Some(sequence) = d.requested_sequence.take()
        && let Some(first) = d.timeline.clips.windows(sequence.track_ids.len())
            .position(|clips| clips.iter().map(|c| c.id).eq(sequence.track_ids.iter().copied()))
    {
        let ids = &sequence.track_ids;
        d.sequence = d.draft.as_ref().and_then(|draft| draft.sequences.iter()
            .position(|seq| seq.name == sequence.name && seq.track_ids == *ids));
        let incoming = &d.timeline.transitions[first];
        let outgoing = &d.timeline.transitions[first + ids.len() - 2];
        let from = (incoming.start - 16.0 * incoming.beat).max(0.0);
        let to = (outgoing.end + 16.0 * outgoing.beat).min(d.timeline.duration);
        d.zoom = (d.timeline.duration / (to - from).max(1.0)).max(1.0);
        d.set_from(from);
        d.select(first, true);
    }
    s.studio.reset_notes();
}

pub(crate) fn invalidate_analyses(s: &mut State, tracks: &[Id]) {
    let analyses = Arc::make_mut(&mut s.studio.analyses);
    if tracks.is_empty() {
        analyses.clear();
    } else {
        for id in tracks {
            analyses.remove(id);
        }
    }
    if s.tab == Tab::Studio {
        on_open(s);
    } else if s.tab == Tab::Set && super::set::draft(s).is_some_and(|draft| {
        tracks.is_empty() || tracks.iter().any(|id| draft.track_ids.contains(id))
    }) {
        super::set::refresh_checks(s, false);
    }
}

fn sync_audio(s: &mut State) {
    let loop_range = s.studio.loop_range();
    s.studio.audition.sync(
        s.studio.drawing,
        &s.studio.timeline,
        loop_range,
        s.backend.as_deref(),
        &s.facts,
    );
}

pub(crate) fn rebuild(s: &mut State) {
    if s.studio.loading {
        return;
    }
    let Some(draft) = &s.studio.draft else { return };
    let timeline = model::build(s, draft, &s.studio.analyses);
    let d = &mut s.studio;
    d.timeline = Arc::new(timeline);
    d.drawing += 1;
    d.set_from(d.from);
    if d.selection().is_none() {
        d.selected = None;
        d.looping = false;
    }
    d.audition.time = d.audition.time.min(d.timeline.duration);
    sync_audio(s);
}

fn edit_transition(s: &mut State, f: impl FnOnce(&mut Prep)) {
    if s.studio.loading || s.studio.saving {
        return;
    }
    let (Some(key), Some(draft)) = (&s.studio.selected, &s.studio.draft) else {
        return;
    };
    let mut draft = draft.clone();
    f(draft.transitions.entry(key.clone()).or_default());
    s.studio.saving = true;
    s.studio.error = None;
    s.request(
        move |backend| backend.save_draft(draft),
        |s, result| {
            s.studio.saving = false;
            match result {
                Ok(draft) => {
                    s.studio.draft = Some(draft);
                    rebuild(s);
                }
                Err(error) => s.studio.error = Some(error),
            }
        },
    );
}

impl StudioState {
    fn selection(&self) -> Option<usize> {
        self.timeline
            .transitions
            .iter()
            .position(|tr| Some(&tr.key) == self.selected.as_ref())
    }

    fn reset_notes(&mut self) {
        let notes = self
            .selection()
            .map_or("", |i| self.timeline.transitions[i].prep.notes.as_str());
        self.notes = TextEdit::new(notes);
    }

    fn viewport(&self) -> Viewport {
        let zoom = self.zoom.max(1.0);
        Viewport {
            from: self.from,
            span: self.timeline.duration.max(1.0) / zoom,
            width: self.width.max(1.0),
        }
    }

    fn set_from(&mut self, from: f64) {
        self.from = from.clamp(
            0.0,
            (self.timeline.duration - self.viewport().span).max(0.0),
        );
    }

    fn zoom(&mut self, factor: f64, at: f32) {
        let old = self.viewport();
        let time = old.time(at);
        let max = (400.0 * self.timeline.duration / f64::from(old.width)).max(1.0);
        self.zoom = (self.zoom.max(1.0) * factor).clamp(1.0, max);
        self.set_from(time - (self.viewport().time(at) - self.from));
    }

    fn zoom_center(&mut self, factor: f64) {
        let view = self.viewport();
        let x = view.x(self.audition.time);
        self.zoom(
            factor,
            if (0.0..=view.width).contains(&x) {
                x
            } else {
                view.width / 2.0
            },
        );
    }

    fn seek(&mut self, time: f64) {
        self.audition.seek(time, &self.timeline);
    }

    fn select(&mut self, index: usize, seek: bool) {
        let Some(tr) = self.timeline.transitions.get(index) else {
            return;
        };
        let start = tr.start - 4.0 * tr.beat;
        let end = tr.end + 4.0 * tr.beat;
        if self.selected.as_ref() != Some(&tr.key) {
            self.selected = Some(tr.key.clone());
            self.reset_notes();
            self.point_menu = None;
        }
        if seek || self.looping {
            self.seek(start);
            let view = self.viewport();
            if start < view.from || end > view.from + view.span {
                self.set_from(start - 4.0);
            }
        }
    }

    fn step(&mut self, next: bool) {
        let list = &self.timeline.transitions;
        if list.is_empty() || self.loading {
            return;
        }
        let time = self.audition.time;
        let index = match (next, self.selection()) {
            (true, Some(i)) => (i + 1).min(list.len() - 1),
            (false, Some(i)) => i.saturating_sub(1),
            (true, None) => list
                .iter()
                .position(|tr| tr.start > time + 0.01)
                .unwrap_or(list.len() - 1),
            (false, None) => list
                .iter()
                .rposition(|tr| tr.start < time - 0.01)
                .unwrap_or(0),
        };
        self.select(index, true);
    }

    fn loop_range(&self) -> Option<(f64, f64)> {
        let tr = &self.timeline.transitions[self.selection()?];
        self.looping.then(|| {
            (
                (tr.start - 4.0 * tr.beat).max(0.0),
                (tr.end + 4.0 * tr.beat).min(self.timeline.duration),
            )
        })
    }

    fn toggle_loop(&mut self) {
        if self.loading || self.timeline.transitions.is_empty() {
            return;
        }
        self.looping = !self.looping;
        if self.looping {
            if self.selection().is_none() {
                let index = self
                    .timeline
                    .transitions
                    .iter()
                    .position(|tr| tr.end > self.audition.time)
                    .unwrap_or(self.timeline.transitions.len() - 1);
                self.select(index, true);
            } else if let Some((start, end)) = self.loop_range()
                && !(start..end).contains(&self.audition.time)
            {
                self.seek(start);
            }
        }
    }
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.tab != Tab::Studio || s.modal.is_some() {
        return s.studio.audition.pause();
    }
    if s.studio
        .audition
        .needs_sync(s.studio.drawing, s.studio.loop_range())
    {
        sync_audio(s);
    }
    s.studio.audition.tick(tx)
}

pub(crate) fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tab != Tab::Studio
        || s.modal.is_some()
        || s.agent.open
        || tx.text_focused()
        || event.mods.cmd
        || event.mods.ctrl
        || event.mods.alt
    {
        return false;
    }
    match &event.key {
        Key::Text(key) if key == " " => toggle(s, tx),
        Key::Left => s.studio.step(false),
        Key::Right => s.studio.step(true),
        Key::Text(key) if key.eq_ignore_ascii_case("l") => s.studio.toggle_loop(),
        Key::Text(key) if key == "+" || key == "=" => s.studio.zoom_center(1.5),
        Key::Text(key) if key == "-" || key == "_" => s.studio.zoom_center(1.0 / 1.5),
        Key::Escape => {
            if s.studio.point_menu.take().is_none() {
                s.studio.selected = None;
                s.studio.looping = false;
            }
        }
        _ => return false,
    }
    if s.studio
        .audition
        .needs_sync(s.studio.drawing, s.studio.loop_range())
    {
        sync_audio(s);
    }
    true
}

fn toggle(s: &mut State, tx: &mut Tx) {
    if !s.studio.loading && s.studio.timeline.duration > 0.0 && !s.studio.audition.pause() {
        let loop_range = s.studio.loop_range();
        s.studio.audition.start(
            s.studio.drawing,
            &s.studio.timeline,
            loop_range,
            s.backend.as_deref(),
            &s.facts,
            tx,
        );
    }
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let d = &s.studio;
    if d.draft.is_none() && d.error.is_some() {
        return empty(
            "Couldn't open this set",
            button("Retry", "studio-retry", k, on_open),
        );
    }
    if d.draft
        .as_ref()
        .is_some_and(|draft| draft.track_ids.is_empty())
    {
        return empty("No tracks in this set", add_tracks(k));
    }
    let selected = d.selection();
    let mut layer = Vec::new();
    let panel = if let Some(i) = selected {
        panel::view(s, k, i, &mut layer)
    } else {
        col().padding(16.0).child(
            text(if d.loading {
                "Loading waveforms…"
            } else if d.timeline.transitions.is_empty() {
                "Add a second track"
            } else {
                ""
            })
            .color(MUTED),
        )
    };
    let body = col()
        .key("studio")
        .min_h(0.0)
        .on_mount(|_: &mut State, tx| tx.focus("studio-stage", false))
        .child(stage(s, k))
        .child(transport(d, selected, k))
        .child(
            col()
                .key("studio-panel")
                .h(if selected.is_some() { 250.0 } else if d.loading || d.timeline.transitions.is_empty() { 54.0 } else { 0.0 })
                .fill(SURFACE)
                .child(panel),
        );
    rune_kit::root(body, layer)
}

fn stage(s: &State, k: &Kit) -> El {
    let d = &s.studio;
    let viewport = d.viewport();
    let selected = d.selection();
    let time = d.audition.time;
    let duration = d.timeline.duration;
    let mut chips = el().h(30.0).clip_soft(0.0);
    for (i, tr) in d.timeline.transitions.iter().enumerate() {
        let x = viewport.x(tr.start);
        let end = viewport.x(tr.end);
        if end <= 0.0 || x >= viewport.width {
            continue;
        }
        let (a, b) = (&d.timeline.clips[i], &d.timeline.clips[i + 1]);
        let key = |clip: &model::Clip| clip.key.map_or("—".into(), |key| key.label());
        let label = format!("{} → {} · {}", key(a), key(b), tr.prep.bars());
        chips = chips.child(
            button(label, format!("studio-transition-{i}"), k, move |s| {
                s.studio.select(i, false)
            })
            .fill(if selected == Some(i) {
                paint::tinted(ACCENT, 0.24)
            } else {
                RAISED
            })
            .h(26.0)
            .pin(Some(x.max(0.0)), Some(2.0), None, None),
        );
    }
    let mut lanes = col()
        .grow(1.0)
        .min_h(0.0)
        .key("studio-lanes")
        .child(scrub(
            paint::ruler(viewport, duration, d.loop_range(), k).key("studio-ruler"),
            Scrub::Ruler,
        ))
        .child(chips);
    for lane in 0..2 {
        lanes = lanes.child(scrub(
            paint::lane(s, viewport, lane, selected, k).key(format!("studio-lane-{lane}")),
            Scrub::Lane,
        ));
    }
    let x = viewport.x(time);
    if (0.0..viewport.width).contains(&x) && duration > 0.0 {
        lanes = lanes.child(
            el().w(1.0)
                .fill(ACCENT)
                .pin(Some(x), Some(0.0), None, Some(0.0)),
        );
    }

    let mut decks = col().w(152.0).fill(SURFACE).child(
        row()
            .h(90.0)
            .gap(4.0)
            .center()
            .child(button("−", "studio-zoom-out", k, |s| {
                s.studio.zoom_center(1.0 / 1.5)
            }))
            .child(button("+", "studio-zoom-in", k, |s| {
                s.studio.zoom_center(1.5)
            }))
            .child(button("Fit", "studio-zoom-fit", k, |s| {
                s.studio.zoom = 1.0;
                s.studio.from = 0.0;
            })),
    );
    for lane in 0..2 {
        let active = d
            .timeline
            .clips
            .iter()
            .find(|c| c.lane == lane && (c.start..c.end).contains(&time));
        let info = row().center_y().child(
            text(format!("Deck {}", lane + 1))
                .font(k.ty.ui_medium)
                .color(if active.is_some() { INK } else { MUTED }),
        );
        decks = decks.child(col().grow(1.0).pt(9.0).px(16.0).child(info));
    }

    row()
        .key("studio-stage")
        .focusable(true)
        .on_key(on_key)
        .grow(1.0)
        .min_h(0.0)
        .child(decks)
        .child(
            col()
                .key("studio-timeline")
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .on_layout(|s: &mut State, [_, _, width, _]| s.studio.width = width)
                .on_wheel(|s: &mut State, e, _| {
                    let d = &mut s.studio;
                    if d.loading || d.timeline.duration <= 0.0 {
                        return false;
                    }
                    if e.mods.ctrl || e.mods.cmd {
                        d.zoom((-f64::from(e.dy) * 0.0015).exp(), e.x);
                    } else {
                        let delta = if e.dx.abs() > e.dy.abs() { e.dx } else { e.dy };
                        d.set_from(d.viewport().time(delta));
                    }
                    true
                })
                .on_magnify(|s: &mut State, e, _| {
                    s.studio.zoom(1.0 + f64::from(e.delta), e.x);
                    true
                })
                .child(scrub(
                    paint::minimap(d.timeline.clone(), viewport, selected, time)
                        .h(30.0)
                        .key("studio-minimap"),
                    Scrub::Minimap,
                ))
                .child(lanes),
        )
}

#[derive(Clone, Copy, PartialEq)]
enum Scrub {
    Ruler,
    Minimap,
    Lane,
}

fn scrub(target: El, kind: Scrub) -> El {
    target.on_drag(move |s: &mut State, drag, tx| {
        let d = &mut s.studio;
        if d.loading || drag.cancelled() || drag.w <= 0.0 || d.timeline.duration <= 0.0 {
            return;
        }
        let down = drag.phase == rune::Phase::Down;
        if down {
            tx.focus("studio-stage", false);
        }
        let time = if kind == Scrub::Minimap {
            f64::from(drag.x / drag.w).clamp(0.0, 1.0) * d.timeline.duration
        } else {
            d.viewport().time(drag.x)
        };
        if kind == Scrub::Lane
            && let Some(i) = d
                .timeline
                .transitions
                .iter()
                .position(|tr| (tr.start..tr.end).contains(&time))
        {
            if down {
                d.select(i, false);
            }
            return;
        }
        d.seek(time);
        if kind == Scrub::Minimap {
            d.set_from(time - d.viewport().span * 0.5);
        }
    })
}

fn empty(title: &str, action: El) -> El {
    col()
        .key("studio-empty")
        .gap(12.0)
        .center()
        .child(
            text(title)
                .font(rune::TextStyle::new(20.0, 650.0))
                .color(INK),
        )
        .child(action)
}

fn add_tracks(k: &Kit) -> El {
    Button::new("Add tracks")
        .variant(ButtonVariant::Contrast)
        .on_press(|s: &mut State| {
            s.studio.audition.pause();
            s.tab = Tab::Library;
        })
        .build(k)
        .key("studio-add-tracks")
}

fn transport(d: &StudioState, selected: Option<usize>, k: &Kit) -> El {
    let mut left = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .center_y()
        .child(add_tracks(k));
    if let Some(i) = selected {
        left = left.child(
            Button::new("Practice")
                .variant(ButtonVariant::Contrast)
                .disabled(d.loading || d.saving)
                .on_press(move |s: &mut State| {
                    let d = &mut s.studio;
                    let Some(draft) = &d.draft else { return };
                    let sequence = d.sequence.and_then(|n| draft.sequences.get(n));
                    let run = super::practise::sequence::Run::from_studio(draft, &d.timeline, sequence, i);
                    d.audition.pause();
                    run.load(s);
                })
                .build(k).key("studio-practice").fill(ACCENT),
        );
    }
    if let Some(issue) = d
        .error
        .as_deref()
        .or(d.audition.issue.as_deref())
        .or(d.analysis_issue.as_deref())
    {
        left = left.child(
            text(issue)
                .color(ACCENT)
                .font(k.ty.text_small)
                .grow(1.0)
                .truncate(),
        );
    }
    if d.error.is_some() {
        left = left.child(button("Reload", "studio-reload", k, on_open));
    }
    let no_transitions = d.loading || d.timeline.transitions.is_empty();
    let nav = |label, key, next| {
        Button::new(label)
            .variant(ButtonVariant::Ghost)
            .label_with(move |_, _| kit::icon(if next { "skipFwd" } else { "skipBack" }, 17.0, INK))
            .disabled(no_transitions)
            .on_press(move |s: &mut State| {
                s.studio.step(next);
                sync_audio(s);
            })
            .build(k)
            .key(key)
    };
    let playing = d.audition.playing();
    let controls = row()
        .gap(8.0)
        .center_y()
        .child(nav("←", "studio-prev", false).label("Previous transition"))
        .child(
            Button::new(if playing { "Pause" } else { "Play" })
                .label_with(move |_, _| kit::icon(if playing { "pause" } else { "play" }, 19.0, SURFACE))
                .disabled(d.loading || d.timeline.duration <= 0.0)
                .on_press_tx(toggle)
                .build(k)
                .key("studio-play")
                .size(44.0, 44.0)
                .radius(22.0)
                .fill(INK),
        )
        .child(nav("→", "studio-next", true).label("Next transition"))
        .child(
            Button::new("Loop")
                .disabled(no_transitions)
                .on_press(|s: &mut State| {
                    s.studio.toggle_loop();
                    sync_audio(s);
                })
                .build(k)
                .key("studio-loop")
                .fill(if d.looping {
                    paint::tinted(ACCENT, 0.3)
                } else {
                    CONTROL
                }),
        );
    let gain_label = if !d.audition.auto_gain {
        "TRIM OFF".to_owned()
    } else if let Some(gain) = d.audition.active_gain() {
        gain.format_db()
    } else {
        "AUTO".to_owned()
    };
    let auto_gain_pill = clickable(
        el().h(28.0)
            .px(8.0)
            .center()
            .radius(6.0)
            .fill(if d.audition.auto_gain {
                CONTROL
            } else {
                SURFACE
            })
            .border(1.0, if d.audition.auto_gain { HIGHLIGHT } else { LINE })
            .child(
                text(gain_label)
                    .font(TextStyle::new(10.5, 650.0).features("'tnum' 1"))
                    .color(if d.audition.auto_gain {
                        SECONDARY
                    } else {
                        MUTED
                    }),
            ),
        "Toggle auto-gain leveling",
        "studio-auto-gain",
        |s| {
            s.studio.audition.auto_gain = !s.studio.audition.auto_gain;
            sync_audio(s);
        },
    );
    let active_bars = selected.map_or(16, |i| d.timeline.transitions[i].prep.bars());
    let mut bars = row().gap(2.0).center_y();
    for count in [1, 2, 4, 8, 16, 32] {
        bars = bars.child(
            Button::new(count.to_string())
                .disabled(selected.is_none() || d.saving || d.loading)
                .on_press(move |s: &mut State| edit_transition(s, |prep| prep.bars = Some(count)))
                .build(k)
                .key(format!("studio-bars-{count}"))
                .size(32.0, 28.0)
                .fill(if count == active_bars {
                    paint::tinted(ACCENT, 0.25)
                } else {
                    CONTROL
                }),
        );
    }
    row()
        .h(60.0)
        .px(16.0)
        .gap(12.0)
        .center_y()
        .fill(SURFACE)
        .child(left)
        .child(controls)
        .child(
            row()
                .grow(1.0)
                .justify_end()
                .center_y()
                .gap(12.0)
                .child(auto_gain_pill)
                .children(selected.map(|_| bars))
                .child(
                    text(format!(
                        "{} / {}",
                        clock(d.audition.time),
                        clock(d.timeline.duration)
                    ))
                    .font(k.ty.mono)
                    .color(MUTED),
                ),
        )
}
