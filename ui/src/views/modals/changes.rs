use super::*;
use serde_json::json;

#[derive(Default)]
pub(super) struct Duplicates {
    data: Option<DuplicateList>,
    open: HashSet<Id>,
    busy: bool,
}

#[derive(Deserialize)]
struct DuplicateList {
    count: usize,
    reclaim: u64,
    groups: Vec<DuplicateGroup>,
}

#[derive(Deserialize)]
struct DuplicateGroup {
    kind: String,
    why: String,
    keep: Copy,
    redundant: Vec<Copy>,
    reclaim: u64,
}

#[derive(Deserialize)]
struct Copy {
    id: Id,
    title: Option<String>,
    filename: String,
    folder: String,
    ext: String,
    bitrate: Option<u64>,
    playlists: Vec<Id>,
}

pub(super) fn load_duplicates(s: &mut State) {
    s.request(
        |api| api.get("/duplicates"),
        |s, result| match result {
            Ok(data) => s.tools.duplicates.data = Some(data),
            Err(error) => s.notice = Some(error),
        },
    );
}

fn resolve(s: &mut State) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Resolved {
        staged: usize,
        memberships_merged: usize,
        skipped_manual: usize,
    }
    s.tools.duplicates.busy = true;
    s.request(
        |api| api.post::<Resolved>("/duplicates/resolve", json!({})),
        |s, result| {
            s.tools.duplicates.busy = false;
            match result {
                Ok(r) => {
                    let entries = if r.memberships_merged == 1 {
                        "playlist entry"
                    } else {
                        "playlist entries"
                    };
                    let mut notice = format!(
                        "{} marked for deletion · {} {entries} moved to the kept copy",
                        r.staged, r.memberships_merged
                    );
                    if r.skipped_manual > 0 {
                        notice.push_str(&format!(
                            " · {} in hand-made playlists left alone",
                            r.skipped_manual
                        ));
                    }
                    s.notice = Some(notice);
                    if s.modal == Some(Tool::Duplicates) {
                        s.modal = None;
                    }
                    s.tools.duplicates.data = None;
                    s.reload();
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn mb(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / 1e6)
}

fn duplicate_line(s: &State, track: &Copy, keep: bool) -> El {
    let name = format!("{}/{}", track.folder, track.filename);
    let mut details = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(name).color(INK).truncate());
    if !keep && !track.playlists.is_empty() {
        let names: Vec<_> = track
            .playlists
            .iter()
            .map(|id| playlist_name(s, *id).unwrap_or("?"))
            .collect();
        details = details.child(muted(format!("In {}", names.join(", "))).truncate());
    }
    let bitrate = track.bitrate.map_or("?".into(), |rate| rate.to_string());
    line()
        .child(mark(
            if keep { "Keep" } else { "Remove" },
            if keep { Tone::Ok } else { Tone::Warn },
        ))
        .child(kit::cover(s, track.id, 32.0))
        .child(details)
        .child(muted(format!("{} · {bitrate} kbps", track.ext)))
}

pub(super) fn duplicates(s: &State, k: &Kit) -> (El, Option<El>) {
    let state = &s.tools.duplicates;
    let Some(data) = &state.data else {
        return (wait(), None);
    };
    if data.count == 0 {
        return (empty("No duplicates"), None);
    }
    let mut body = lines();
    for item in &data.groups {
        let id = item.keep.id;
        let title = item.keep.title.as_deref().unwrap_or(&item.keep.filename);
        let open = state.open.contains(&id);
        let kind = match item.kind.as_str() {
            "identical" => "Identical",
            "source" => "Same source",
            "twin" => "Same name",
            kind => kind,
        };
        let mut group_card = card().child(
            line()
                .min_h(48.0)
                .child(
                    group(title, open, format!("duplicate-{id}"), k, move |s| {
                        toggle(&mut s.tools.duplicates.open, &id)
                    })
                    .grow(1.0)
                    .help(&item.why),
                )
                .child(badge(kind, Tone::Neutral))
                .child(badge(format!("{} extra", item.redundant.len()), Tone::Warn))
                .child(muted(mb(item.reclaim))),
        );
        if open {
            group_card = group_card.child(duplicate_line(s, &item.keep, true));
            for track in &item.redundant {
                group_card = group_card.child(duplicate_line(s, track, false));
            }
        }
        body = body.child(group_card);
    }
    let action_label = if state.busy {
        "Marking…".into()
    } else {
        format!("Mark {} for deletion", data.count)
    };
    let footer = bar()
        .child(
            muted(format!(
                "Frees {}. Files stay on disk until you delete them.",
                mb(data.reclaim)
            ))
            .grow(1.0)
            .wrap(),
        )
        .child(button("Cancel", "cancel-duplicates", k, |s| s.modal = None))
        .child(action(
            action_label,
            "resolve-duplicates",
            k,
            true,
            state.busy,
            resolve,
        ));
    (body, Some(footer))
}

#[derive(Default)]
pub(super) struct Changes {
    data: Option<ChangeList>,
    plain: String,
    show_plain: bool,
    expanded: HashSet<String>,
    show_deletes: bool,
    applying: bool,
}

#[derive(Deserialize)]
struct ChangeList {
    summary: Summary,
    playlists: PlaylistChanges,
    deletes: Vec<DeletedFile>,
}

#[derive(Deserialize)]
struct Summary {
    clean: bool,
}

#[derive(Deserialize)]
struct PlaylistChanges {
    created: Vec<PlaylistCount>,
    deleted: Vec<PlaylistCount>,
    modified: Vec<Modified>,
}

#[derive(Deserialize)]
struct PlaylistCount {
    name: String,
    tracks: usize,
}

#[derive(Deserialize)]
struct Modified {
    name: String,
    baseline: usize,
    staged: usize,
    added: Vec<ChangedTrack>,
    removed: Vec<ChangedTrack>,
}

#[derive(Deserialize)]
struct ChangedTrack {
    id: Option<Id>,
    filename: String,
    title: Option<String>,
    artist: Option<String>,
}

#[derive(Deserialize)]
struct DeletedFile {
    path: String,
}

pub(super) fn load(s: &mut State) {
    s.request(
        |api| api.get("/changes"),
        |s, result| match result {
            Ok(data) => s.tools.changes.data = Some(data),
            Err(error) => s.notice = Some(error),
        },
    );
    s.request(
        |api| api.get_text("/changes.txt"),
        |s, result| match result {
            Ok(plain) => s.tools.changes.plain = plain,
            Err(error) => s.notice = Some(error),
        },
    );
}

fn apply(s: &mut State) {
    #[derive(Deserialize)]
    struct Applied {
        ok: bool,
        output: String,
        reopened: bool,
    }
    s.tools.changes.applying = true;
    s.request(
        |api| {
            let r: Applied = api.post("/apply/rekordbox", json!({}))?;
            if r.ok {
                return Ok(r.reopened);
            }
            let errors = r
                .output
                .lines()
                .filter(|line| {
                    ["FAILED", "REFUSED", "REVIEW"]
                        .iter()
                        .any(|word| line.contains(word))
                })
                .collect::<Vec<_>>()
                .join(" · ");
            Err(if errors.is_empty() {
                "rekordbox import failed".into()
            } else {
                errors
            })
        },
        |s, result| {
            s.tools.changes.applying = false;
            match result {
                Ok(reopened) => {
                    s.notice = Some(
                        if reopened {
                            "Applied to rekordbox, reopening it"
                        } else {
                            "Applied to rekordbox"
                        }
                        .into(),
                    );
                    s.reload();
                    load(s);
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn playlist_line(s: &State, track: &ChangedTrack, added: bool) -> El {
    let name = track.title.as_deref().unwrap_or_else(|| {
        track
            .filename
            .rsplit_once('.')
            .map_or(track.filename.as_str(), |(stem, _)| stem)
    });
    let mut metadata = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(name).color(INK).truncate());
    if let Some(artist) = &track.artist {
        metadata = metadata.child(muted(artist.as_str()).truncate());
    }
    line()
        .child(mark(
            if added { "Add" } else { "Remove" },
            if added { Tone::Ok } else { Tone::Warn },
        ))
        .child(kit::cover(s, track.id.unwrap_or_default(), 32.0))
        .child(metadata)
}

pub(super) fn view(s: &State, k: &Kit) -> (El, Option<El>) {
    let state = &s.tools.changes;
    let Some(data) = &state.data else {
        return (wait(), None);
    };
    if data.summary.clean {
        return (empty("Nothing to apply"), None);
    }
    let mut body = lines().child(
        segments()
            .child(segment(
                "Grouped",
                "changes-grouped",
                k,
                !state.show_plain,
                |s| s.tools.changes.show_plain = false,
            ))
            .child(segment(
                "Plain text",
                "changes-text",
                k,
                state.show_plain,
                |s| s.tools.changes.show_plain = true,
            )),
    );
    if state.show_plain {
        body = body.child(
            text(&state.plain)
                .font(TextStyle::new(13.0, 400.0))
                .color(INK)
                .wrap()
                .padding(14.0)
                .radius(12.0)
                .fill(crate::BG),
        );
    } else {
        let mut edited = card();
        for (items, added) in [
            (&data.playlists.created, true),
            (&data.playlists.deleted, false),
        ] {
            for playlist in items {
                edited = edited.child(
                    line()
                        .child(mark(
                            if added { "New" } else { "Remove" },
                            if added { Tone::Ok } else { Tone::Danger },
                        ))
                        .child(label(playlist.name.as_str()))
                        .child(muted(format!(
                            "{}{}",
                            if added { "" } else { "had " },
                            plural(playlist.tracks, "track")
                        ))),
                );
            }
        }
        if !data.playlists.created.is_empty() || !data.playlists.deleted.is_empty() {
            body = body.child(edited);
        }
        for item in &data.playlists.modified {
            let name = item.name.clone();
            let open = state.expanded.contains(&name);
            let mut heading = line().min_h(48.0).child(
                group(&item.name, open, format!("changes-{name}"), k, move |s| {
                    toggle(&mut s.tools.changes.expanded, &name);
                })
                .grow(1.0),
            );
            if !item.added.is_empty() {
                heading = heading.child(badge(format!("+{}", item.added.len()), Tone::Ok));
            }
            if !item.removed.is_empty() {
                heading = heading.child(badge(format!("−{}", item.removed.len()), Tone::Warn));
            }
            let mut group_card =
                card().child(heading.child(muted(format!("{} → {}", item.baseline, item.staged))));
            if open {
                for track in &item.added {
                    group_card = group_card.child(playlist_line(s, track, true));
                }
                for track in &item.removed {
                    group_card = group_card.child(playlist_line(s, track, false));
                }
            }
            body = body.child(group_card);
        }
        if !data.deletes.is_empty() {
            let mut group_card = card().child(
                line()
                    .min_h(48.0)
                    .child(
                        group(
                            "Files to delete",
                            state.show_deletes,
                            "changes-deletes",
                            k,
                            |s| {
                                s.tools.changes.show_deletes = !s.tools.changes.show_deletes;
                            },
                        )
                        .grow(1.0),
                    )
                    .child(badge(data.deletes.len().to_string(), Tone::Danger)),
            );
            if state.show_deletes {
                for file in &data.deletes {
                    let path = file
                        .path
                        .strip_prefix("/mnt/c/Users/kixey/Music/tracks/")
                        .unwrap_or(&file.path);
                    group_card = group_card.child(
                        line()
                            .child(mark("Delete", Tone::Danger))
                            .child(label(path)),
                    );
                }
            }
            body = body.child(group_card);
        }
    }
    let footer = bar()
        .justify_end()
        .child(export(
            "Download",
            "/changes.txt".into(),
            "changeset.txt".into(),
            k,
        ))
        .child(
            Button::new("Copy list")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Large)
                .on_press_tx(|s: &mut State, tx| {
                    tx.copy_then(s.tools.changes.plain.clone(), |s: &mut State, result, _| {
                        s.notice = Some(
                            result
                                .err()
                                .map_or("Copied".into(), |error| error.to_string()),
                        );
                    });
                })
                .build(k)
                .key("copy-changes"),
        )
        .child(action(
            if state.applying {
                "Applying…"
            } else {
                "Apply to rekordbox"
            },
            "apply-rekordbox",
            k,
            true,
            state.applying,
            apply,
        ));
    (body, Some(footer))
}
