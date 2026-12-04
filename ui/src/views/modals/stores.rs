use serde_json::{Value, json};

use super::*;
use rune::Align;

#[derive(Default)]
pub(super) struct Stores {
    comparison: Option<Comparison>,
    plan: Option<Plan>,
    store: Store,
    show_plan: bool,
    busy: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Store {
    #[default]
    Rekordbox,
    Disk,
}

impl Store {
    fn path(self) -> &'static str {
        match self {
            Self::Rekordbox => "rekordbox",
            Self::Disk => "fs",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Rekordbox => "Rekordbox",
            Self::Disk => "Disk",
        }
    }
}

#[derive(Deserialize)]
struct StoresData {
    comparison: Comparison,
}

#[derive(Deserialize)]
struct Comparison {
    totals: PerStore<usize>,
    available: PerStore<bool>,
    missing: Missing,
    dangling: Dangling,
    groups: Vec<StoreGroup>,
}

#[derive(Deserialize)]
struct PerStore<T> {
    rekordbox: T,
    fs: T,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Missing {
    not_in_rekordbox: usize,
    rekordbox_not_on_disk: usize,
}

#[derive(Deserialize)]
struct Dangling {
    rekordbox: usize,
}

#[derive(Deserialize)]
struct StoreGroup {
    name: String,
    rekordbox: usize,
    fs: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    observed_at: Option<u64>,
    stale: bool,
    pending: usize,
    satisfied: usize,
    actions: Vec<PlanAction>,
}

#[derive(Deserialize)]
struct PlanAction {
    action: String,
    label: Option<String>,
    playlist: Option<String>,
    path: Option<String>,
    satisfied: bool,
}

pub(super) fn refresh(s: &mut State) {
    if s.tools.stores.busy {
        return;
    }
    let store = s.tools.stores.store;
    s.tools.stores.busy = true;
    s.request(
        move |api| {
            let comparison = api.get::<StoresData>("/stores");
            let plan = api.get(&format!("/plan/{}", store.path()));
            Ok((comparison, plan))
        },
        move |s, result| {
            s.tools.stores.busy = false;
            match result {
                Ok((comparison, plan)) => {
                    match comparison {
                        Ok(data) => s.tools.stores.comparison = Some(data.comparison),
                        Err(error) => s.notice = Some(error),
                    }
                    match plan {
                        Ok(plan) if s.tools.stores.store == store => {
                            s.tools.stores.plan = Some(plan);
                        }
                        Ok(_) => (),
                        Err(error) => s.notice = Some(error),
                    }
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn choose_store(s: &mut State, store: Store) {
    if s.tools.stores.store == store {
        return;
    }
    s.tools.stores.store = store;
    s.tools.stores.plan = None;
    s.request(
        move |api| api.get(&format!("/plan/{}", store.path())),
        move |s, result| match result {
            Ok(plan) if s.tools.stores.store == store => s.tools.stores.plan = Some(plan),
            Ok(_) => (),
            Err(error) => s.notice = Some(error),
        },
    );
}

fn stat(store: Store, available: bool, total: usize, missing: usize) -> El {
    let subtitle = if missing > 0 {
        format!("tracks · {}", plural(missing, "missing file"))
    } else {
        "tracks".into()
    };
    col()
        .gap(4.0)
        .grow(1.0)
        .padding(12.0)
        .radius(12.0)
        .fill(RAISED)
        .child(bar().child(label(store.label())).child(badge(
            if available {
                "• Connected"
            } else {
                "• Unavailable"
            },
            if available { Tone::Ok } else { Tone::Danger },
        )))
        .child(
            text(total.to_string())
                .font(rune::TextStyle::new(24.0, 650.0))
                .color(INK)
                .pt(6.0),
        )
        .child(muted(subtitle))
}

fn comparison(data: &Comparison) -> El {
    let body = lines()
        .child(
            bar()
                .child(stat(
                    Store::Rekordbox,
                    data.available.rekordbox,
                    data.totals.rekordbox,
                    data.dangling.rekordbox,
                ))
                .child(stat(Store::Disk, data.available.fs, data.totals.fs, 0)),
        )
        .child(
            card()
                .child(
                    line()
                        .child(label("On disk, not in rekordbox"))
                        .child(muted(data.missing.not_in_rekordbox.to_string())),
                )
                .child(
                    line()
                        .child(label("In rekordbox, not on disk"))
                        .child(muted(data.missing.rekordbox_not_on_disk.to_string())),
                ),
        )
        .child(
            text("Playlists / folders")
                .font(TextStyle::new(14.0, 600.0))
                .color(INK)
                .pt(16.0),
        );
    let mut groups = card().child(
        line()
            .min_h(38.0)
            .child(label("Name"))
            .child(muted("Playlist").w(88.0).align(Align::End))
            .child(muted("Folder").w(88.0).align(Align::End)),
    );
    for group in &data.groups {
        groups = groups.child(
            line()
                .child(label(group.name.as_str()))
                .child(muted(group.rekordbox.to_string()).w(88.0).align(Align::End))
                .child(muted(group.fs.to_string()).w(88.0).align(Align::End)),
        );
    }
    body.child(groups).key("stores-comparison")
}

fn action_mark(kind: &str) -> (&str, Tone) {
    match kind {
        "create_playlist" => ("Create", Tone::Ok),
        "delete_playlist" | "delete_file" | "delete_track" => ("Delete", Tone::Danger),
        "rename_playlist" => ("Rename", Tone::Neutral),
        "add" | "add_to" => ("Add", Tone::Ok),
        "remove" | "remove_from" => ("Remove", Tone::Warn),
        "download_track" => ("Download", Tone::Ok),
        "edit_metadata" => ("Edit", Tone::Neutral),
        other => (other, Tone::Neutral),
    }
}

fn plan(data: &Plan) -> El {
    let mut status = bar().child(
        muted(format!(
            "{} to apply · {} done · checked {}",
            data.pending,
            data.satisfied,
            ago(data.observed_at)
        ))
        .grow(1.0),
    );
    if data.stale {
        status = status.child(badge("Out of date", Tone::Warn));
    }
    let mut body = lines().child(status);
    if data.actions.is_empty() {
        return body.child(empty("Nothing to apply"));
    }
    for item in &data.actions {
        let (mark, tone) = if item.satisfied {
            ("Done", Tone::Neutral)
        } else {
            action_mark(&item.action)
        };
        let title = item
            .label
            .as_deref()
            .or(item.playlist.as_deref())
            .or(item.path.as_deref())
            .unwrap_or("");
        let display = match (&item.label, &item.playlist) {
            (Some(title), Some(playlist)) => format!("{title} · {playlist}"),
            _ => title.into(),
        };
        body = body.child(line().child(super::mark(mark, tone)).child(label(display)));
    }
    body
}

pub(super) fn view(s: &State, k: &Kit) -> (El, Option<El>) {
    let state = &s.tools.stores;
    let tabs = segments()
        .child(segment(
            "Files & folders",
            "stores-files",
            k,
            !state.show_plan,
            |s| s.tools.stores.show_plan = false,
        ))
        .child(segment(
            "To apply",
            "stores-plan",
            k,
            state.show_plan,
            |s| s.tools.stores.show_plan = true,
        ));
    let mut tabs = bar().child(tabs).child(el().grow(1.0));
    let mut footer = bar().justify_end();
    let content = if state.show_plan {
        let mut stores = segments();
        for store in [Store::Rekordbox, Store::Disk] {
            stores = stores.child(segment(
                store.label(),
                format!("plan-{}", store.path()),
                k,
                state.store == store,
                move |s| choose_store(s, store),
            ));
        }
        tabs = tabs.child(stores);
        let store = state.store.path();
        footer = footer.child(export(
            "Download plan",
            format!("/plan/{store}/text"),
            format!("plan-{store}.txt"),
            k,
        ));
        state.plan.as_ref().map_or_else(wait, plan)
    } else {
        state.comparison.as_ref().map_or_else(wait, comparison)
    };
    footer = footer.child(action(
        if state.busy {
            "Checking…"
        } else {
            "Check again"
        },
        "stores-refresh",
        k,
        true,
        state.busy,
        refresh,
    ));
    (lines().gap(12.0).child(tabs).child(content), Some(footer))
}

#[derive(Default)]
pub(super) struct Ops {
    data: Option<Vec<Op>>,
    undoing: bool,
}

#[derive(Deserialize)]
struct Op {
    id: Id,
    at: u64,
    kind: String,
    playlist: Option<String>,
    to_playlist: Option<String>,
    track_label: Option<String>,
}

pub(super) fn load_ops(s: &mut State) {
    s.request(
        |api| api.get("/ops?limit=300"),
        |s, result| match result {
            Ok(ops) => s.tools.ops.data = Some(ops),
            Err(error) => s.notice = Some(error),
        },
    );
}

fn undo(s: &mut State, id: Id) {
    s.tools.ops.undoing = true;
    s.request(
        move |api| {
            api.post::<Value>("/ops/undo", json!({ "ids": [id] }))?;
            api.get("/ops?limit=300")
        },
        |s, result| {
            s.tools.ops.undoing = false;
            match result {
                Ok(ops) => {
                    s.tools.ops.data = Some(ops);
                    s.notice = Some("Change undone".into());
                }
                Err(error) => s.notice = Some(error),
            }
            s.reload();
        },
    );
}

pub(super) fn ops(s: &State, k: &Kit) -> El {
    let Some(items) = &s.tools.ops.data else {
        return wait();
    };
    if items.is_empty() {
        return empty("No changes yet");
    }
    let mut body = card();
    for item in items {
        let (mark, tone) = action_mark(&item.kind);
        let mut title = match (&item.track_label, &item.playlist) {
            (Some(track), Some(playlist)) => format!("{track} · {playlist}"),
            (Some(value), None) | (None, Some(value)) => value.clone(),
            (None, None) => String::new(),
        };
        if let Some(to) = &item.to_playlist {
            title.push_str(&format!(" to {to}"));
        }
        let id = item.id;
        body = body.child(
            line()
                .child(super::mark(mark, tone))
                .child(label(title))
                .child(muted(ago(Some(item.at))))
                .child(action(
                    "Undo",
                    format!("undo-op-{id}"),
                    k,
                    false,
                    s.tools.ops.undoing,
                    move |s| undo(s, id),
                )),
        );
    }
    body
}
