mod model;
mod ui;

use std::path::PathBuf;

use rune::TextEdit;
use serde_json::json;

use crate::{
    State,
    api::{self, Api, Facts, Id},
};
use model::*;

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
    mix_choices: [Option<Vec<MixPoint>>; 2],
    gap_list: Vec<Gap>,
    candidates: Vec<Candidate>,
    suggestions_loading: bool,
    suggestion_request: u64,
    priority: Priority,
    half_double: bool,
    ai: Option<AiStatus>,
    ai_setup: bool,
    ai_key: TextEdit,
    intent: TextEdit,
    insights: Option<Insights>,
    steering: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Overlay {
    Tracks,
    Track(Id),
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

    fn route(self) -> &'static str {
        match self {
            Self::RunSheet => "run-sheet",
            Self::Playlist => "export.m3u8",
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::RunSheet => "html",
            Self::Playlist => "m3u8",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Priority {
    #[default]
    Balanced,
    Tempo,
    Key,
}

impl Priority {
    fn value(self) -> &'static str {
        match self {
            Self::Balanced => "balanced",
            Self::Tempo => "tempo",
            Self::Key => "key",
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

fn track(s: &State, id: Id) -> Option<&api::Track> {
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
        |api| {
            Ok((
                api.get::<Draft>("/prep/draft")?,
                api.get::<Sets>("/prep/sets")?,
            ))
        },
        |s, result| {
            s.set.busy = false;
            match result {
                Ok((draft, sets)) => {
                    s.set.sets = sets.sets;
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
    s.request(
        |api| api.get("/suggestions/ai/status"),
        |s, result| match result {
            Ok(status) => s.set.ai = Some(status),
            Err(error) => s.notice = Some(error),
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

fn refresh_checks(s: &mut State, refresh_facts: bool) {
    let Some(draft) = &s.set.draft else { return };
    let set_id = draft.set_id.clone();
    s.request(
        move |api| {
            let facts = if refresh_facts {
                Some(api.get::<Facts>("/suggestions/model?refresh=1")?)
            } else {
                None
            };
            let gaps: Gaps = api.get(&format!("/prep/gaps?limit=8&setId={set_id}"))?;
            Ok((facts, gaps))
        },
        |s, result| match result {
            Ok((facts, gaps)) => {
                if let Some(facts) = facts {
                    s.facts = facts.tracks.into_iter().map(|t| (t.id, t)).collect();
                    s.refresh_rows();
                    refresh_suggestions(s);
                }
                s.set.gap_list = gaps.gaps;
            }
            Err(error) => s.notice = Some(error),
        },
    );
}

fn refresh_suggestions(s: &mut State) {
    s.set.suggestion_request += 1;
    let request = s.set.suggestion_request;
    s.set.insights = None;
    s.set.steering = false;
    s.set.candidates.clear();
    let Some(draft) = &s.set.draft else { return };
    let Some(seed) = draft.seed() else {
        s.set.suggestions_loading = false;
        return;
    };
    let mut path = format!(
        "/suggestions?trackId={seed}&limit=6&priority={}&setId={}",
        s.set.priority.value(),
        draft.set_id
    );
    if s.set.half_double {
        path.push_str("&allowHalfDouble=1");
    }
    s.set.suggestions_loading = true;
    s.request(
        move |api| api.get::<Suggestions>(&path),
        move |s, result| {
            if s.set.suggestion_request == request {
                s.set.suggestions_loading = false;
                match result {
                    Ok(value) => s.set.candidates = value.candidates,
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
        move |api| api.put::<Draft>("/prep/draft", json!(draft)),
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
    work: impl FnOnce(&Api, Draft) -> api::Result<OpenedSet> + Send + 'static,
) {
    if !can_switch(s) {
        return;
    }
    let Some(draft) = s.set.draft.clone() else {
        return;
    };
    s.set.busy = true;
    s.request(
        move |api| work(api, draft),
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
    switch(s, move |api, draft| {
        api.post(
            &format!("/prep/sets/{id}/open"),
            json!({
                "revision": draft.revision, "setId": draft.set_id,
            }),
        )
    });
}

pub(crate) fn create_set(s: &mut State, name: &str, from_current: bool) {
    let name = name.trim().to_owned();
    if name.is_empty() || name.chars().count() > 120 {
        return;
    }
    switch(s, move |api, draft| {
        api.post(
            "/prep/sets",
            json!({
                "name": name, "fromCurrent": from_current,
                "revision": draft.revision, "setId": draft.set_id,
            }),
        )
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
        move |api| api.patch::<RenamedSet>(&format!("/prep/sets/{id}"), json!({ "name": name })),
        |s, result| {
            s.set.busy = false;
            match result {
                Ok(response) => {
                    if let Some(draft) = &mut s.set.draft
                        && draft.set_id == response.set.id
                    {
                        draft.name.clone_from(&response.set.name);
                    }
                    if let Some(summary) =
                        s.set.sets.iter_mut().find(|set| set.id == response.set.id)
                    {
                        *summary = response.set;
                    }
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

pub(crate) fn delete_set(s: &mut State, id: &str) {
    let id = id.to_owned();
    switch(s, move |api, _| api.delete(&format!("/prep/sets/{id}")));
}

fn steer(s: &mut State) {
    let Some(draft) = &s.set.draft else { return };
    let Some(seed) = draft.seed() else { return };
    let intent = s.set.intent.text.trim();
    if intent.is_empty() || s.set.steering {
        return;
    }
    let body = json!({
        "trackId": seed, "intent": intent, "priority": s.set.priority.value(),
        "allowHalfDouble": s.set.half_double, "setId": draft.set_id,
    });
    let request = s.set.suggestion_request;
    s.set.steering = true;
    s.request(
        move |api| api.post("/suggestions/ai", body),
        move |s, result| {
            if s.set.suggestion_request == request {
                s.set.steering = false;
                match result {
                    Ok(insights) => s.set.insights = Some(insights),
                    Err(error) => s.notice = Some(error),
                }
            }
        },
    );
}

fn update_ai(s: &mut State, remove: bool) {
    let key = s.set.ai_key.text.trim().to_owned();
    if s.set.busy || (!remove && key.is_empty()) {
        return;
    }
    s.set.busy = true;
    s.request(
        move |api| {
            if remove {
                api.delete("/suggestions/ai/config")
            } else {
                api.put("/suggestions/ai/config", json!({ "apiKey": key }))
            }
        },
        move |s, result| {
            s.set.busy = false;
            match result {
                Ok(status) => {
                    s.set.ai = Some(status);
                    s.set.ai_key = TextEdit::default();
                    s.notice = Some(if remove { "Key removed" } else { "Key saved" }.into());
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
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
    let route = format!("/prep/{}?setId={}", kind.route(), draft.set_id);
    s.set.busy = true;
    s.request(
        move |api| {
            use std::io::Write;
            let contents = api.get_text(&route)?;
            let mut file = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
            file.write_all(contents.as_bytes())
                .map_err(|e| e.to_string())?;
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
            move |api| api.get::<Analysis>(&format!("/prep/analysis/{id}")),
            move |s, result| {
                if s.set.overlay == Some(Overlay::Transition(from, to)) {
                    s.set.mix_choices[index] = Some(match result {
                        Ok(analysis) => analysis.choices(index == 1),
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
    let route = format!("/prep/draft?setId={}", draft.set_id);
    s.set.busy = true;
    s.request(
        move |api| api.get(&route),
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
