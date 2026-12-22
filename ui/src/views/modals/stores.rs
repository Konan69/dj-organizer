use backend::{
    Op,
    rekordbox::{Comparison, Plan, PlanStep, StoreName},
};

use super::*;
use rune::Align;

pub(super) struct Stores {
    comparison: Option<Comparison>,
    plan: Option<Plan>,
    store: StoreName,
    show_plan: bool,
    busy: bool,
}

impl Default for Stores {
    fn default() -> Self {
        Self {
            comparison: None,
            plan: None,
            store: StoreName::Rekordbox,
            show_plan: false,
            busy: false,
        }
    }
}

fn store_key(store: StoreName) -> &'static str {
    match store {
        StoreName::Rekordbox => "rekordbox",
        StoreName::Fs => "fs",
    }
}

pub(super) fn refresh(s: &mut State) {
    if s.tools.stores.busy {
        return;
    }
    let store = s.tools.stores.store;
    s.tools.stores.busy = true;
    s.request(
        move |backend| {
            let comparison = backend.stores().map_err(|e| e.to_string());
            let plan = backend.plan(store).map_err(|e| e.to_string());
            Ok((comparison, plan))
        },
        move |s, result| {
            s.tools.stores.busy = false;
            match result {
                Ok((comparison, plan)) => {
                    match comparison {
                        Ok(data) => s.tools.stores.comparison = Some(data),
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

fn choose_store(s: &mut State, store: StoreName) {
    if s.tools.stores.store == store {
        return;
    }
    s.tools.stores.store = store;
    s.tools.stores.plan = None;
    s.request(
        move |backend| backend.plan(store),
        move |s, result| match result {
            Ok(plan) if s.tools.stores.store == store => s.tools.stores.plan = Some(plan),
            Ok(_) => (),
            Err(error) => s.notice = Some(error),
        },
    );
}

fn stat(name: &'static str, available: bool, total: usize, missing: usize) -> El {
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
        .child(bar().child(label(name)).child(badge(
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
                    "Rekordbox",
                    data.available.rekordbox,
                    data.totals.rekordbox,
                    data.dangling_rekordbox,
                ))
                .child(stat("Disk", data.available.fs, data.totals.fs, 0)),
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
        let (mark, tone, title, playlist, path) = match &item.step {
            PlanStep::CreatePlaylist { playlist } => {
                ("Create", Tone::Ok, None, Some(playlist.as_str()), None)
            }
            PlanStep::DeletePlaylist { playlist } => {
                ("Delete", Tone::Danger, None, Some(playlist.as_str()), None)
            }
            PlanStep::RenamePlaylist { playlist, .. } => {
                ("Rename", Tone::Neutral, None, Some(playlist.as_str()), None)
            }
            PlanStep::Add {
                playlist,
                path,
                label,
            } => (
                "Add",
                Tone::Ok,
                label.as_deref(),
                Some(playlist.as_str()),
                Some(path.as_str()),
            ),
            PlanStep::Remove {
                playlist,
                path,
                label,
            } => (
                "Remove",
                Tone::Warn,
                label.as_deref(),
                Some(playlist.as_str()),
                Some(path.as_str()),
            ),
            PlanStep::DeleteFile { path, label } => (
                "Delete",
                Tone::Danger,
                label.as_deref(),
                None,
                Some(path.as_str()),
            ),
            PlanStep::EditMetadata { label, .. } => {
                ("Edit", Tone::Neutral, label.as_deref(), None, None)
            }
        };
        let (mark, tone) = if item.satisfied {
            ("Done", Tone::Neutral)
        } else {
            (mark, tone)
        };
        let display = match (title, playlist) {
            (Some(title), Some(playlist)) => format!("{title} · {playlist}"),
            _ => title.or(playlist).or(path).unwrap_or_default().to_owned(),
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
        for (store, name) in [(StoreName::Rekordbox, "Rekordbox"), (StoreName::Fs, "Disk")] {
            stores = stores.child(segment(
                name,
                format!("plan-{}", store_key(store)),
                k,
                state.store == store,
                move |s| choose_store(s, store),
            ));
        }
        tabs = tabs.child(stores);
        let store = state.store;
        footer = footer.child(export(
            "Download plan",
            move |backend| backend.plan_text(store),
            format!("plan-{}.txt", store_key(store)),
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

pub(super) fn load_ops(s: &mut State) {
    s.request(
        |backend| backend.ops(300, false),
        |s, result| match result {
            Ok(ops) => s.tools.ops.data = Some(ops),
            Err(error) => s.notice = Some(error),
        },
    );
}

fn undo(s: &mut State, id: Id) {
    s.tools.ops.undoing = true;
    s.request(
        move |backend| {
            backend.undo_ops(&[id])?;
            backend.ops(300, false)
        },
        |s, result| {
            s.tools.ops.undoing = false;
            match result {
                Ok(ops) => {
                    s.tools.ops.data = Some(ops);
                    s.notice = Some("Dismissed from sync queue".into());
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
        let (mark, tone) = match item.kind.as_str() {
            "create_playlist" => ("Create", Tone::Ok),
            "delete_playlist" | "delete_file" | "delete_track" => ("Delete", Tone::Danger),
            "rename_playlist" => ("Rename", Tone::Neutral),
            "add" | "add_to" => ("Add", Tone::Ok),
            "remove" | "remove_from" => ("Remove", Tone::Warn),
            "download_track" => ("Download", Tone::Ok),
            "edit_metadata" => ("Edit", Tone::Neutral),
            other => (other, Tone::Neutral),
        };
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
                .child(
                    action(
                        "Dismiss",
                        format!("undo-op-{id}"),
                        k,
                        false,
                        s.tools.ops.undoing,
                        move |s| undo(s, id),
                    )
                    .help("Remove from the sync queue; local playlists and files stay as they are"),
                ),
        );
    }
    body
}
