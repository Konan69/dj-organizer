mod model;
mod ui;

use std::path::PathBuf;

use backend::prep::{
    Draft, Gap, GapKind, OpenedSet, Point as MixPoint, Preset, Priority, Rehearsal, Sequence,
    SetSummary as Summary, SuggestionRequest, TrackFacts, Transition,
};
use backend::{Backend, Id, Track};
use rune::TextEdit;

use crate::State;

pub(crate) use ui::view;

pub(crate) struct SetSummary {
    pub name: String,
    pub tracks: usize,
    pub seconds: f64,
}

pub(crate) struct SetEntry {
    pub id: String,
    pub name: String,
    pub tracks: usize,
    pub active: bool,
}

#[derive(Default)]
pub(crate) struct SetState {
    draft: Option<Draft>,
    sets: Vec<Summary>,
    busy: bool,
    save_failed: bool,
    undo: Vec<Vec<Id>>,
    notes: TextEdit,
    overlay: Option<Overlay>,
    field: TextEdit,
    sequence_name: TextEdit,
    range: [usize; 2],
    range_menu: Option<usize>,
    flow_width: f32,
    mix_choices: [Option<Vec<MixPoint>>; 2],
    gap_list: Vec<Gap>,
    candidates: Vec<TrackFacts>,
    suggestions_loading: bool,
    suggestion_request: u64,
    priority: Priority,
    half_double: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    Tracks,
    Track(Id),
    Sequence(Option<usize>),
    Transition(Id, Id),
    Export(Export),
}

#[derive(Clone, Copy, PartialEq)]
enum Export {
    RunSheet,
    Playlist,
}

impl Export {
    fn label(self) -> &'static str {
        match self {
            Self::RunSheet => "Run sheet",
            Self::Playlist => "Rekordbox playlist (M3U8)",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::RunSheet => "html",
            Self::Playlist => "m3u8",
        }
    }
}

pub(crate) fn ensure_loaded(s: &mut State) {
    if s.set.draft.is_none() {
        on_open(s);
    }
}

pub(crate) fn summary(s: &State) -> Option<SetSummary> {
    let draft = s.set.draft.as_ref()?;
    let seconds = draft
        .track_ids
        .iter()
        .filter_map(|&id| track(s, id)?.duration)
        .sum();
    Some(SetSummary {
        name: draft.name.clone(),
        tracks: draft.track_ids.len(),
        seconds,
    })
}

pub(crate) fn draft(s: &State) -> Option<&Draft> {
    s.set.draft.as_ref()
}

pub(crate) fn selected_transition(s: &State) -> Option<(Id, Id)> {
    match s.set.overlay {
        Some(Overlay::Transition(from, to)) => Some((from, to)),
        _ => None,
    }
}

pub(crate) fn set_rehearsal(s: &mut State, key: String, state: Rehearsal) {
    edit(s, move |draft| {
        let tr = draft.transitions.entry(key).or_default();
        tr.practiced = matches!(state, Rehearsal::Works);
        tr.rehearsal = Some(state);
    });
}

pub(crate) fn export_run_sheet(s: &mut State) {
    s.tab = crate::Tab::Set;
    ui::start_export(s, Export::RunSheet);
}

fn track(s: &State, id: Id) -> Option<&Track> {
    s.data.as_ref()?.tracks.iter().find(|track| track.id == id)
}

pub(crate) fn sets(s: &State) -> Vec<SetEntry> {
    let active = s.set.draft.as_ref().map(|draft| draft.set_id.as_str());
    s.set
        .sets
        .iter()
        .map(|set| SetEntry {
            id: set.id.clone(),
            name: set.name.clone(),
            tracks: set.track_count,
            active: active == Some(set.id.as_str()),
        })
        .collect()
}

pub(crate) fn on_open(s: &mut State) {
    if s.set.busy
        || s.set.save_failed
        || s.set
            .draft
            .as_ref()
            .is_some_and(|d| s.set.notes.text != d.notes)
    {
        return;
    }
    s.set.busy = true;
    s.request(
        |backend| Ok((backend.draft(None)?, backend.sets()?)),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok((draft, sets)) => {
                    s.set.sets = sets;
                    let changed = s.set.draft.as_ref().is_none_or(|old| {
                        old.set_id != draft.set_id || old.revision != draft.revision
                    });
                    if changed {
                        install(s, draft);
                    } else {
                        s.set.draft = Some(draft);
                    }
                    refresh_checks(s, false);
                    refresh_suggestions(s);
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn install(s: &mut State, draft: Draft) {
    s.set.notes = TextEdit::new(&draft.notes);
    s.set.draft = Some(draft);
    s.set.undo.clear();
    s.set.gap_list.clear();
    s.set.overlay = None;
    s.set.save_failed = false;
}

pub(super) fn refresh_checks(s: &mut State, refresh_facts: bool) {
    let Some(draft) = &s.set.draft else { return };
    let set_id = draft.set_id.clone();
    let pending = draft.track_ids.iter().copied()
        .filter(|id| s.tab == crate::Tab::Set && !s.studio.analyses.contains_key(id))
        .collect::<Vec<_>>();
    s.request(
        move |backend| {
            let facts = refresh_facts
                .then(|| backend.suggestion_model())
                .transpose()?;
            let gaps = backend.gaps(Some(&set_id))?;
            let analyses = pending.into_iter().filter_map(|id| {
                backend.analysis(id).ok().map(|a| (id, std::sync::Arc::new(a)))
            }).collect::<Vec<_>>();
            Ok((facts, gaps, analyses))
        },
        |s, result| match result {
            Ok((facts, gaps, analyses)) => {
                if let Some(facts) = facts {
                    s.facts = facts.tracks.into_iter().map(|t| (t.track_id, t)).collect();
                    s.refresh_rows();
                    refresh_suggestions(s);
                }
                s.set.gap_list = gaps;
                if !analyses.is_empty() {
                    std::sync::Arc::make_mut(&mut s.studio.analyses).extend(analyses);
                }
            }
            Err(error) => s.notice = Some(error),
        },
    );
}

fn refresh_suggestions(s: &mut State) {
    s.set.suggestion_request += 1;
    let request = s.set.suggestion_request;
    s.set.candidates.clear();
    let Some(draft) = &s.set.draft else { return };
    let Some(seed) = draft.seed() else {
        s.set.suggestions_loading = false;
        return;
    };
    let set_id = draft.set_id.clone();
    let options = SuggestionRequest {
        seed: Some(seed),
        limit: Some(6),
        priority: s.set.priority,
        half_double: s.set.half_double,
        ..Default::default()
    };
    s.set.suggestions_loading = true;
    s.request(
        move |backend| backend.suggestions(Some(&set_id), options),
        move |s, result| {
            if s.set.suggestion_request == request {
                s.set.suggestions_loading = false;
                match result {
                    Ok(value) => s.set.candidates = value,
                    Err(error) => s.notice = Some(error),
                }
            }
        },
    );
}

fn save(s: &mut State) {
    let Some(draft) = s.set.draft.clone() else {
        return;
    };
    s.set.busy = true;
    s.request(
        move |backend| backend.save_draft(draft),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(draft) => {
                    if let Some(summary) = s.set.sets.iter_mut().find(|set| set.id == draft.set_id)
                    {
                        summary.track_count = draft.track_ids.len();
                    }
                    s.set.draft = Some(draft);
                    s.set.save_failed = false;
                    refresh_checks(s, false);
                    refresh_suggestions(s);
                }
                Err(error) => {
                    s.set.save_failed = true;
                    s.notice = Some(error);
                }
            }
        },
    );
}

fn edit(s: &mut State, change: impl FnOnce(&mut Draft)) {
    if s.set.busy || s.set.save_failed {
        return;
    }
    if let Some(draft) = &mut s.set.draft {
        let before = draft.track_ids.clone();
        change(draft);
        if before != draft.track_ids {
            if s.set.undo.len() == 20 {
                s.set.undo.remove(0);
            }
            s.set.undo.push(before);
        }
        save(s);
    }
}

fn undo(s: &mut State) {
    if s.set.busy || s.set.save_failed {
        return;
    }
    if let Some((draft, order)) = s.set.draft.as_mut().zip(s.set.undo.pop()) {
        draft.track_ids = order;
        save(s);
    }
}

fn move_track(s: &mut State, id: Id, to: usize) {
    let Some(draft) = &s.set.draft else { return };
    let Some(from) = draft.track_ids.iter().position(|other| *other == id) else {
        return;
    };
    if to < draft.track_ids.len() && from != to {
        edit(s, |draft| {
            draft.track_ids.remove(from);
            draft.track_ids.insert(to, id);
        });
    }
}

pub(crate) fn add_track(s: &mut State, track: Id) {
    insert_track(s, track, false);
}

pub(crate) fn add_tracks(s: &mut State, ids: Vec<Id>) {
    if !can_switch(s) { return; }
    let Some(draft) = draft(s) else { return };
    let fresh: Vec<_> = ids.into_iter().filter(|id| !draft.track_ids.contains(id)).collect();
    if fresh.is_empty() {
        s.notice = Some(format!("Already in {}", draft.name));
    } else if fresh.len() + draft.track_ids.len() > 500 {
        s.notice = Some("Select fewer tracks. Sets hold up to 500.".into());
    } else {
        s.notice = Some(format!("Added {} to {}", fresh.len(), draft.name));
        edit(s, |draft| draft.track_ids.extend(fresh));
    }
}

pub(crate) fn contains_track(s: &State, track: Id) -> bool {
    s.set
        .draft
        .as_ref()
        .is_some_and(|draft| draft.track_ids.contains(&track))
}

fn insert_track(s: &mut State, id: Id, after_seed: bool) {
    let Some(draft) = &s.set.draft else { return };
    if draft.track_ids.contains(&id) || draft.track_ids.len() >= 500 {
        return;
    }
    edit(s, |draft| {
        let position = after_seed
            .then(|| draft.seed_track_id)
            .flatten()
            .and_then(|seed| draft.track_ids.iter().position(|other| *other == seed));
        if let Some(index) = position.filter(|index| index + 1 < draft.track_ids.len()) {
            draft.track_ids.insert(index + 1, id);
            draft.seed_track_id = Some(id);
        } else {
            draft.track_ids.push(id);
            if after_seed {
                draft.seed_track_id = None;
            }
        }
    });
}

pub(crate) fn can_switch(s: &State) -> bool {
    !s.set.busy
        && !s.set.save_failed
        && s.set
            .draft
            .as_ref()
            .is_some_and(|draft| s.set.notes.text == draft.notes)
}

fn switch(
    s: &mut State,
    work: impl FnOnce(&Backend, Draft) -> anyhow::Result<OpenedSet> + Send + 'static,
) {
    if !can_switch(s) {
        return;
    }
    let Some(draft) = s.set.draft.clone() else {
        return;
    };
    s.set.busy = true;
    s.request(
        move |backend| work(backend, draft),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(opened) => {
                    if let Some(sets) = opened.sets {
                        s.set.sets = sets;
                    }
                    if s.set.draft.as_ref().is_some_and(|draft| {
                        draft.set_id == opened.draft.set_id
                            && draft.revision == opened.draft.revision
                    }) {
                        s.set.draft = Some(opened.draft);
                    } else {
                        install(s, opened.draft);
                        refresh_checks(s, false);
                        refresh_suggestions(s);
                    }
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

pub(crate) fn open_set(s: &mut State, id: &str) {
    let id = id.to_owned();
    switch(s, move |backend, draft| {
        backend.open_set(&id, (&draft.set_id, draft.revision))
    });
}

pub(crate) fn create_set(s: &mut State, name: &str, from_current: bool) {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 120 {
        return;
    }
    switch(s, move |backend, draft| {
        backend.create_set(&name, from_current, (&draft.set_id, draft.revision))
    });
}

pub(crate) fn rename_set(s: &mut State, id: &str, name: &str) {
    let name = name.trim().to_owned();
    if !can_switch(s) || name.is_empty() || name.chars().count() > 120 {
        return;
    }
    let id = id.to_owned();
    s.set.busy = true;
    s.request(
        move |backend| backend.rename_set(&id, &name),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(response) => {
                    if let Some(draft) = &mut s.set.draft
                        && draft.set_id == response.id
                    {
                        draft.name.clone_from(&response.name);
                    }
                    if let Some(summary) = s.set.sets.iter_mut().find(|set| set.id == response.id) {
                        *summary = response;
                    }
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

pub(crate) fn delete_set(s: &mut State, id: &str) {
    let id = id.to_owned();
    switch(s, move |backend, _| backend.delete_set(&id));
}

fn export(s: &mut State, kind: Export) {
    let Some(draft) = &s.set.draft else { return };
    if !can_switch(s) || draft.track_ids.is_empty() {
        return;
    }
    let path = PathBuf::from(s.set.field.text.trim());
    if path.as_os_str().is_empty() {
        return;
    }
    let set_id = draft.set_id.clone();
    s.set.busy = true;
    s.request(
        move |backend| {
            use std::io::Write;
            let contents = match kind {
                Export::RunSheet => backend.run_sheet(Some(&set_id))?,
                Export::Playlist => backend.export_m3u8(Some(&set_id))?,
            };
            let mut file = std::fs::File::create_new(&path)?;
            file.write_all(contents.as_bytes())?;
            Ok(path)
        },
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(path) => {
                    s.set.overlay = None;
                    s.notice = Some(format!("Saved {}", path.display()));
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn open_transition(s: &mut State, from: Id, to: Id) {
    let Some(draft) = &s.set.draft else { return };
    s.set.field = TextEdit::new(
        draft
            .transitions
            .get(&format!("{from}:{to}"))
            .map_or("", |transition| transition.notes.as_str()),
    );
    s.set.overlay = Some(Overlay::Transition(from, to));
    s.set.mix_choices = [None, None];
    for (index, id) in [from, to].into_iter().enumerate() {
        s.request(
            move |backend| backend.analysis(id),
            move |s, result| {
                if s.set.overlay == Some(Overlay::Transition(from, to)) {
                    s.set.mix_choices[index] = Some(match result {
                        Ok(analysis) => model::choices(
                            analysis.duration,
                            backend::prep::anchors(&analysis),
                            index == 1,
                        ),
                        Err(error) => {
                            s.notice = Some(error);
                            Vec::new()
                        }
                    });
                }
            },
        );
    }
}

fn change_transition(s: &mut State, from: Id, to: Id, change: impl FnOnce(&mut Transition)) {
    let notes = s.set.field.text.clone();
    edit(s, |draft| {
        let transition = draft.transitions.entry(format!("{from}:{to}")).or_default();
        transition.notes = notes;
        change(transition);
    });
}

fn use_saved(s: &mut State) {
    let Some(draft) = &s.set.draft else { return };
    let set_id = draft.set_id.clone();
    s.set.busy = true;
    s.request(
        move |backend| backend.draft(Some(&set_id)),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(draft) => {
                    install(s, draft);
                    refresh_checks(s, false);
                    refresh_suggestions(s);
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}
