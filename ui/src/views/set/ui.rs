use std::path::PathBuf;

use rune::{El, Key, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit, TextArea, TextInput};

use crate::{ACCENT, BG, INK, MUTED, RAISED, SURFACE, State, api::Track, keys, player};

use super::*;

fn action(
    k: &Kit,
    label: impl Into<String>,
    key: impl Into<String>,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .disabled(!enabled)
        .on_press(on_press)
        .build(k)
        .key(key)
}

fn small(k: &Kit, value: impl Into<String>) -> El {
    text(value).font(k.ty.text_small).color(MUTED)
}

fn heading(k: &Kit, value: &'static str) -> El {
    text(value).font(k.ty.ui_medium).color(INK)
}

fn track(s: &State, id: Id) -> Option<&Track> {
    s.data.as_ref()?.tracks.iter().find(|track| track.id == id)
}

fn title(track: Option<&Track>) -> &str {
    track.map_or("Unavailable track", Track::name)
}

fn key(s: &State, id: Id) -> Option<keys::Camelot> {
    keys::parse(s.facts.get(&id).and_then(|f| f.key.as_deref()))
}

fn bpm(s: &State, id: Id) -> Option<f64> {
    s.facts.get(&id).and_then(|f| f.bpm)
}

fn key_text(key: Option<keys::Camelot>) -> El {
    match key {
        Some(key) => text(key.label()).color(key.color()),
        None => text("—").color(MUTED),
    }
}

fn compat(from: Option<keys::Camelot>, to: Option<keys::Camelot>) -> &'static str {
    let Some((a, b)) = from.zip(to).map(|(a, b)| (a.rank(), b.rank())) else {
        return "Key unknown";
    };
    match (
        a / 2 == b / 2,
        a % 2 == b % 2,
        (b / 2 - a / 2).rem_euclid(12),
    ) {
        (true, true, _) => "Same key",
        (true, false, _) | (_, true, 1 | 11) => "Harmonic",
        (_, true, 2 | 7) => "Energy boost",
        _ => "Key clash",
    }
}

fn tempo(from: Option<f64>, to: Option<f64>) -> String {
    let Some((from, to)) = from.zip(to).filter(|(from, to)| *from > 0.0 && *to > 0.0) else {
        return String::new();
    };
    let ratio = to / from;
    let shift = (ratio - 1.0) * 100.0;
    if (ratio - 2.0).abs() < 0.12 {
        "Double time".into()
    } else if (ratio - 0.5).abs() < 0.03 {
        "Half time".into()
    } else if shift.abs() < 0.05 {
        "Same tempo".into()
    } else {
        format!("{shift:+.1}%")
    }
}

fn format_bpm(bpm: Option<f64>) -> String {
    match bpm {
        Some(n) if (n - n.round()).abs() < 0.05 => format!("{n:.0}"),
        Some(n) => format!("{n:.1}"),
        None => "—".into(),
    }
}

fn preview(s: &State, k: &Kit, id: Id, size: f32, prefix: &str) -> El {
    action(
        k,
        if s.player.is_playing(id) {
            "Ⅱ"
        } else {
            "▶"
        },
        format!("set-{prefix}-play-{id}"),
        track(s, id).is_some(),
        move |s| s.player.play_or_toggle(id),
    )
    .label(format!("Preview {}", title(track(s, id))))
    .size(size, size)
}

fn add_tracks_button(k: &Kit, label: &'static str, enabled: bool) -> El {
    Button::new(label)
        .variant(ButtonVariant::Submit)
        .disabled(!enabled)
        .on_press(|s: &mut State| {
            s.set.field = TextEdit::default();
            s.set.overlay = Some(Overlay::Tracks);
        })
        .build(k)
        .fill(ACCENT)
        .key("set-add-tracks")
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let Some(draft) = &s.set.draft else {
        let mut body = col().center().gap(12.0).child(
            text(if s.set.busy {
                "Loading set…"
            } else {
                "Your set didn’t open"
            })
            .color(INK),
        );
        if !s.set.busy {
            body = body.child(action(k, "Try again", "set-retry", true, on_open));
        }
        return body;
    };
    let ready = !s.set.busy && !s.set.save_failed;
    let mut head = row()
        .center_y()
        .gap(8.0)
        .px(28.0)
        .pt(24.0)
        .pb(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(&draft.name)
                        .font(TextStyle::new(26.0, 650.0))
                        .color(INK)
                        .truncate(),
                )
                .child(small(k, metadata(s, draft))),
        )
        .child(action(k, "Sets", "set-switcher", true, |s| {
            s.set.overlay = Some(Overlay::Sets)
        }))
        .child(action(
            k,
            "Undo",
            "set-undo",
            ready && !s.set.undo.is_empty(),
            undo,
        ))
        .child(action(
            k,
            "Export",
            "set-export",
            can_switch(s) && !draft.track_ids.is_empty(),
            |s| {
                start_export(s, Export::RunSheet);
            },
        ));
    if !draft.track_ids.is_empty() {
        head = head.child(add_tracks_button(k, "Add tracks", ready));
    }

    let mut main = col().grow(1.0).min_w(0.0).min_h(0.0).child(head);
    if s.set.save_failed {
        main = main.child(
            row()
                .px(28.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .child(text("Couldn’t save your last change.").color(INK).grow(1.0))
                .child(action(k, "Retry", "set-retry-save", !s.set.busy, save))
                .child(action(
                    k,
                    "Use saved",
                    "set-use-saved",
                    !s.set.busy,
                    use_saved,
                )),
        );
    }
    if let Some(dialog) = s.set.overlay {
        main = main.child(overlay(s, k, draft, dialog));
    }
    let mut order = col().key("set-order-content").px(16.0).pb(48.0);
    if draft.track_ids.is_empty() {
        order = order.child(
            col()
                .pt(96.0)
                .gap(12.0)
                .center()
                .child(
                    text("Start your set")
                        .font(TextStyle::new(20.0, 650.0))
                        .color(INK),
                )
                .child(add_tracks_button(k, "Browse library", ready)),
        );
    }
    for (index, &id) in draft.track_ids.iter().enumerate() {
        order = order.child(track_row(s, k, draft, index, id));
        if let Some(&to) = draft.track_ids.get(index + 1) {
            order = order.child(connector(s, k, draft, id, to));
        }
    }
    main = main.child(
        col()
            .key("set-order")
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(order),
    );
    row()
        .key("set-view")
        .fill(BG)
        .h_full()
        .min_h(0.0)
        .child(main)
        .child(panel(s, k, draft))
}

fn metadata(s: &State, draft: &Draft) -> String {
    let n = draft.track_ids.len();
    if n == 0 {
        return "No tracks yet".into();
    }
    let duration: f64 = draft
        .track_ids
        .iter()
        .filter_map(|&id| track(s, id)?.duration)
        .sum();
    let mut info = format!("{n} {}", if n == 1 { "track" } else { "tracks" });
    if duration > 0.0 {
        let hours = (duration / 3600.0) as u64;
        let minutes = ((duration % 3600.0) / 60.0).round() as u64;
        if hours == 0 {
            info.push_str(&format!(" · {minutes} min"));
        } else {
            info.push_str(&format!(" · {hours}h {minutes}m"));
        }
    }
    let bpms = draft
        .track_ids
        .iter()
        .filter_map(|&id| bpm(s, id))
        .collect::<Vec<_>>();
    if let Some(lo) = bpms.iter().copied().reduce(f64::min) {
        let hi = bpms.iter().copied().reduce(f64::max).unwrap_or(lo);
        if lo.round() == hi.round() {
            info.push_str(&format!(" · {lo:.0} BPM"));
        } else {
            info.push_str(&format!(" · {lo:.0}–{hi:.0} BPM"));
        }
    }
    info
}

struct OrderedTrack(Id);

fn row_key(id: Id) -> String {
    format!("set-track-{id}")
}

fn open_track(s: &mut State, id: Id) {
    s.set.field = TextEdit::new(
        s.set
            .draft
            .as_ref()
            .and_then(|draft| draft.track_notes.get(&id))
            .map_or("", String::as_str),
    );
    s.set.overlay = Some(Overlay::Track(id));
}

fn track_row(s: &State, k: &Kit, draft: &Draft, index: usize, id: Id) -> El {
    let entry = track(s, id);
    let current = s.player.id == Some(id);
    let mut labels = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(title(entry))
                .font(k.ty.ui_medium)
                .color(if current { ACCENT } else { INK })
                .truncate(),
        )
        .child(
            small(
                k,
                match entry {
                    None => "File missing",
                    Some(track) if track.pending_delete => "Marked for deletion",
                    Some(track) => track.artist.as_deref().unwrap_or("Unknown artist"),
                },
            )
            .truncate(),
        );
    if let Some(note) = draft
        .track_notes
        .get(&id)
        .and_then(|note| note.lines().find(|line| !line.trim().is_empty()))
    {
        labels = labels.child(small(k, note).truncate());
    }
    row()
        .key(row_key(id))
        .h(72.0)
        .center_y()
        .gap(12.0)
        .px(8.0)
        .radius(8.0)
        .hover(RAISED)
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .label(format!("{}. {}", index + 1, title(entry)))
        .on_press_tx(move |_: &mut State, tx| tx.focus(row_key(id), false))
        .on_double_press(move |s: &mut State| {
            if track(s, id).is_some() {
                s.player.play_or_toggle(id);
            }
        })
        .on_secondary_press(move |s: &mut State, _, _| open_track(s, id))
        .on_key(move |s: &mut State, event, tx| {
            let step = match &event.key {
                Key::Up => -1,
                Key::Down => 1,
                Key::Command('z') if !event.mods.shift => {
                    undo(s);
                    return true;
                }
                Key::Text(key)
                    if key == " " && !event.mods.alt && !event.mods.ctrl && !event.mods.cmd =>
                {
                    if track(s, id).is_some() {
                        s.player.play_or_toggle(id);
                    }
                    return true;
                }
                _ => return false,
            };
            if let Some(next) = index
                .checked_add_signed(step)
                .and_then(|to| s.set.draft.as_ref()?.track_ids.get(to).map(|id| (to, *id)))
            {
                if event.mods.alt {
                    move_track(s, id, next.0);
                } else {
                    tx.focus(row_key(next.1), true);
                    tx.scroll_into_view(row_key(next.1));
                }
            }
            true
        })
        .on_payload_drop_as(move |s: &mut State, source: &OrderedTrack, point, _| {
            let Some(draft) = &s.set.draft else { return };
            let Some(from) = draft.track_ids.iter().position(|&id| id == source.0) else {
                return;
            };
            let target = index + usize::from(point.y >= point.h / 2.0);
            move_track(s, source.0, target - usize::from(from < target));
        })
        .child(
            el().size(16.0, 40.0)
                .center()
                .drag_payload(OrderedTrack(id))
                .drag_preview_label(title(entry))
                .child(small(k, "⠿")),
        )
        .child(small(k, (index + 1).to_string()).w(24.0))
        .child(preview(s, k, id, 52.0, "order"))
        .child(labels)
        .child(key_text(key(s, id)).w(40.0))
        .child(small(k, format_bpm(bpm(s, id))).w(44.0))
        .child(
            small(
                k,
                player::time(entry.and_then(|track| track.duration).unwrap_or(0.0)),
            )
            .w(44.0),
        )
        .child(
            action(k, "⋯", format!("set-more-{id}"), true, move |s| {
                open_track(s, id)
            })
            .label("More"),
        )
}

fn connector(s: &State, k: &Kit, draft: &Draft, from: Id, to: Id) -> El {
    let prep = draft.transitions.get(&format!("{from}:{to}"));
    let from_key = key(s, from);
    let to_key = key(s, to);
    let mut line = row()
        .key(format!("set-transition-{from}-{to}"))
        .ml(68.0)
        .h(40.0)
        .gap(12.0)
        .px(8.0)
        .center_y()
        .radius(6.0)
        .hover(RAISED)
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .label(format!(
            "Transition from {} into {}",
            title(track(s, from)),
            title(track(s, to))
        ))
        .on_press(move |s: &mut State| open_transition(s, from, to))
        .child(small(k, "↳").w(40.0));
    if let Some((from, to)) = from_key.zip(to_key) {
        line = line.child(small(k, format!("{} → {}", from.label(), to.label())));
    }
    let plan = prep.and_then(|p| {
        if let Some(bars) = p.plan.get("bars").and_then(|bars| bars.as_u64()) {
            let name = match p.plan.get("preset").and_then(|preset| preset.as_str()) {
                Some("bass-swap") => "Bass swap",
                Some("crossfade") => "Crossfade",
                Some("high-to-low") => "High to low",
                Some("low-to-high") => "Low to high",
                Some("echo-out") => "Echo out",
                Some("cut") => "Cut",
                _ => "Custom",
            };
            Some(format!(
                "{name} · {bars} {}",
                if bars == 1 { "bar" } else { "bars" }
            ))
        } else if p.mix_out.is_some() || p.mix_in.is_some() {
            Some("Mix points".into())
        } else {
            None
        }
    });
    line.child(small(k, compat(from_key, to_key)))
        .child(small(k, tempo(bpm(s, from), bpm(s, to))))
        .child(small(k, plan.unwrap_or_else(|| "Not planned".into())))
        .child(small(
            k,
            prep.map_or(Rehearsal::NotTried, Transition::rehearsal)
                .label(),
        ))
        .child(
            small(
                k,
                prep.and_then(|p| p.notes.lines().find(|line| !line.trim().is_empty()))
                    .unwrap_or(""),
            )
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
        )
        .child(small(k, "›"))
}

fn field(s: &State, k: &Kit, id: &'static str, label: &'static str) -> El {
    TextInput::new(&s.set.field)
        .label(label)
        .placeholder(label)
        .width(None)
        .read_only(s.set.busy)
        .on_edit(|s: &mut State| &mut s.set.field)
        .build(k)
        .key(id)
}

fn overlay(s: &State, k: &Kit, draft: &Draft, dialog: Overlay) -> El {
    let ready = !s.set.busy && !s.set.save_failed;
    let (label, content) = match dialog {
        Overlay::Sets => {
            let mut list = col().gap(4.0);
            for set in &s.set.sets {
                let id = set.id.clone();
                let active = id == draft.set_id;
                list = list.child(action(
                    k,
                    format!("{} · {} tracks", set.name, set.track_count),
                    format!("set-open-{id}"),
                    !active && can_switch(s),
                    move |s| open_set(s, id.clone()),
                ));
            }
            let mut actions = row().gap(8.0);
            for action_kind in [NameAction::New, NameAction::Rename, NameAction::Copy] {
                actions = actions.child(action(
                    k,
                    action_kind.label(),
                    action_kind.label(),
                    can_switch(s),
                    move |s| {
                        let current = s.set.draft.as_ref().map_or("", |draft| draft.name.as_str());
                        s.set.field = TextEdit::new(match action_kind {
                            NameAction::New => "New set".into(),
                            NameAction::Rename => current.into(),
                            NameAction::Copy => format!("{current} copy"),
                        });
                        s.set.overlay = Some(Overlay::Name(action_kind));
                    },
                ));
            }
            (
                "Sets",
                col()
                    .gap(8.0)
                    .child(list.max_h(130.0).scroll(ScrollSpec::default()))
                    .child(actions),
            )
        }
        Overlay::Name(kind) => (
            kind.label(),
            row()
                .gap(8.0)
                .center_y()
                .child(field(s, k, "set-name-field", "Set name").grow(1.0))
                .child(action(
                    k,
                    "Save",
                    "set-save-name",
                    can_switch(s) && !s.set.field.text.trim().is_empty(),
                    move |s| save_name(s, kind),
                )),
        ),
        Overlay::Tracks => {
            let query = s.set.field.text.trim().to_lowercase();
            let mut results = col().gap(4.0);
            for entry in s
                .data
                .iter()
                .flat_map(|data| &data.tracks)
                .filter(|entry| !entry.pending_delete && !draft.track_ids.contains(&entry.id))
                .filter(|entry| {
                    query.is_empty()
                        || entry.name().to_lowercase().contains(&query)
                        || entry
                            .artist
                            .as_ref()
                            .is_some_and(|artist| artist.to_lowercase().contains(&query))
                })
                .take(60)
            {
                let id = entry.id;
                results = results.child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(entry.name())
                                .color(INK)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(action(
                            k,
                            "Add",
                            format!("set-add-library-{id}"),
                            ready,
                            move |s| add_track(s, id, false),
                        )),
                );
            }
            (
                "Browse library",
                col()
                    .gap(8.0)
                    .child(field(s, k, "set-search-tracks", "Search title or artist"))
                    .child(col().h(188.0).scroll(ScrollSpec::default()).child(results)),
            )
        }
        Overlay::Track(id) => {
            let index = draft.track_ids.iter().position(|&track| track == id);
            (
                title(track(s, id)),
                col()
                    .gap(8.0)
                    .child(
                        row()
                            .center_y()
                            .gap(8.0)
                            .child(field(s, k, "set-track-note", "Track note").grow(1.0))
                            .child(action(
                                k,
                                "Save note",
                                "set-save-track-note",
                                ready,
                                move |s| {
                                    let note = s.set.field.text.clone();
                                    edit(s, |draft| {
                                        if note.is_empty() {
                                            draft.track_notes.remove(&id);
                                        } else {
                                            draft.track_notes.insert(id, note);
                                        }
                                    });
                                },
                            )),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(action(
                                k,
                                "Suggest after",
                                "set-suggest-after",
                                ready && track(s, id).is_some(),
                                move |s| {
                                    edit(s, |draft| {
                                        draft.seed_track_id =
                                            (draft.track_ids.last() != Some(&id)).then_some(id)
                                    });
                                },
                            ))
                            .child(action(
                                k,
                                "Move up",
                                "set-move-up",
                                ready && index.is_some_and(|i| i > 0),
                                move |s| {
                                    if let Some(to) = index.and_then(|i| i.checked_sub(1)) {
                                        move_track(s, id, to);
                                    }
                                },
                            ))
                            .child(action(
                                k,
                                "Move down",
                                "set-move-down",
                                ready && index.is_some_and(|i| i + 1 < draft.track_ids.len()),
                                move |s| {
                                    if let Some(from) = index {
                                        move_track(s, id, from + 1);
                                    }
                                },
                            ))
                            .child(action(
                                k,
                                "Remove",
                                "set-remove-track",
                                ready && index.is_some(),
                                move |s| {
                                    s.set.overlay = None;
                                    edit(s, |draft| draft.track_ids.retain(|&track| track != id));
                                },
                            )),
                    ),
            )
        }
        Overlay::Transition(from, to) => ("Transition", transition_editor(s, k, draft, from, to)),
        Overlay::Export(kind) => {
            let playlist = !s.set.gap_list.iter().any(|gap| gap.kind == "file")
                && draft
                    .track_ids
                    .iter()
                    .all(|&id| track(s, id).is_some_and(|t| !t.pending_delete));
            (
                "Export",
                col()
                    .gap(8.0)
                    .child(
                        row()
                            .gap(8.0)
                            .child(action(
                                k,
                                Export::RunSheet.label(),
                                "set-run-sheet",
                                ready,
                                |s| start_export(s, Export::RunSheet),
                            ))
                            .child(action(
                                k,
                                Export::Playlist.label(),
                                "set-m3u8",
                                ready && playlist,
                                |s| start_export(s, Export::Playlist),
                            )),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(field(s, k, "set-export-path", "Save as").grow(1.0))
                            .child(action(
                                k,
                                "Save file",
                                "set-export-save",
                                can_switch(s) && (kind != Export::Playlist || playlist),
                                move |s| export(s, kind),
                            )),
                    ),
            )
        }
    };
    col()
        .key("set-details")
        .mx(28.0)
        .mb(12.0)
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(RAISED)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(
                    text(label)
                        .font(k.ty.ui_medium)
                        .color(INK)
                        .grow(1.0)
                        .truncate(),
                )
                .child(action(k, "Close", "set-close-details", true, |s| {
                    s.set.overlay = None
                })),
        )
        .child(content)
}

fn transition_editor(s: &State, k: &Kit, draft: &Draft, from: Id, to: Id) -> El {
    let transition = draft.transitions.get(&format!("{from}:{to}"));
    let rehearsal = transition.map_or(Rehearsal::NotTried, Transition::rehearsal);
    let ready = !s.set.busy && !s.set.save_failed;
    let mut marks = row().gap(8.0);
    for state in Rehearsal::ALL {
        let item = action(
            k,
            state.label(),
            format!("set-rehearsal-{}", state.label()),
            ready,
            move |s| {
                change_transition(s, from, to, |transition| {
                    transition.rehearsal = Some(state);
                    transition.practiced = state == Rehearsal::Works;
                });
            },
        );
        marks = marks.child(if state == rehearsal {
            item.border(1.0, MUTED)
                .label(format!("{} (selected)", state.label()))
        } else {
            item
        });
    }

    let point_text = |point: &MixPoint| {
        let seconds = point.time as u64;
        format!("{}:{:02}  {}", seconds / 60, seconds % 60, point.label)
    };
    let mut editor = col()
        .gap(8.0)
        .child(
            small(
                k,
                format!("{} → {}", title(track(s, from)), title(track(s, to))),
            )
            .truncate(),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    TextArea::new(&s.set.field)
                        .label("Transition notes")
                        .placeholder("Transition notes")
                        .width(None)
                        .rows(2)
                        .read_only(!ready)
                        .on_edit(|s: &mut State| &mut s.set.field)
                        .build(k)
                        .key("set-transition-note")
                        .grow(1.0),
                )
                .child(action(
                    k,
                    "Save note",
                    "set-save-transition-note",
                    ready,
                    move |s| {
                        change_transition(s, from, to, |_| {});
                    },
                )),
        )
        .child(marks);

    for (index, label) in ["Mix out", "Mix in"].into_iter().enumerate() {
        let saved = transition.and_then(|transition| {
            if index == 0 {
                transition.mix_out.as_ref()
            } else {
                transition.mix_in.as_ref()
            }
        });
        let summary = saved.map_or_else(
            || label.to_owned(),
            |point| format!("{label} · {}", point_text(point)),
        );
        let mut choices = row()
            .gap(8.0)
            .center_y()
            .child(small(k, summary).w(160.0).truncate());
        match &s.set.mix_choices[index] {
            None => choices = choices.child(small(k, "Loading mix points…")),
            Some(points) if points.is_empty() => {
                choices = choices.child(small(k, "No saved markers"))
            }
            Some(points) => {
                for (option, point) in points.iter().enumerate() {
                    let choice = point.clone();
                    choices = choices.child(action(
                        k,
                        point_text(point),
                        format!("set-mix-{index}-{option}"),
                        ready,
                        move |s| {
                            change_transition(s, from, to, |transition| {
                                if index == 0 {
                                    transition.mix_out = Some(choice.clone());
                                } else {
                                    transition.mix_in = Some(choice.clone());
                                }
                            });
                        },
                    ));
                }
            }
        }
        if saved.is_some() {
            choices = choices.child(action(
                k,
                "Clear",
                format!("set-mix-clear-{index}"),
                ready,
                move |s| {
                    change_transition(s, from, to, |transition| {
                        if index == 0 {
                            transition.mix_out = None;
                        } else {
                            transition.mix_in = None;
                        }
                    });
                },
            ));
        }
        editor = editor.child(choices);
    }
    editor
}

fn start_export(s: &mut State, kind: Export) {
    let dir = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads");
    let dir = if dir.is_dir() { dir } else { PathBuf::new() };
    s.set.field = TextEdit::new(
        dir.join(format!("dj-set.{}", kind.extension()))
            .to_string_lossy(),
    );
    s.set.overlay = Some(Overlay::Export(kind));
}

fn panel(s: &State, k: &Kit, draft: &Draft) -> El {
    let ready = !s.set.busy && !s.set.save_failed;
    let dirty = s.set.notes.text != draft.notes;
    let mut content = col().px(20.0).pt(24.0).pb(40.0).gap(32.0);
    if let Some(seed) = draft.seed() {
        content = content.child(suggestions(s, k, draft, seed));
    }
    content = content.child(
        col()
            .gap(10.0)
            .child(heading(k, "Set notes"))
            .child(
                TextArea::new(&s.set.notes)
                    .label("Set notes")
                    .placeholder("Opening idea, backup plan…")
                    .width(None)
                    .rows(5)
                    .read_only(!ready)
                    .on_edit(|s: &mut State| &mut s.set.notes)
                    .build(k)
                    .key("set-notes"),
            )
            .child(action(
                k,
                "Save notes",
                "set-save-notes",
                ready && dirty,
                |s| {
                    let notes = s.set.notes.text.clone();
                    edit(s, |draft| draft.notes = notes);
                },
            )),
    );
    if !s.set.gap_list.is_empty() {
        let mut checks = col().gap(4.0).child(
            row()
                .center_y()
                .gap(8.0)
                .child(heading(k, "Before you play").grow(1.0))
                .child(action(
                    k,
                    "Check again",
                    "set-refresh-gaps",
                    !s.set.busy,
                    |s| refresh_checks(s, true),
                )),
        );
        for gap in &s.set.gap_list {
            let id = gap.track_id;
            let issue = if gap.kind == "file" {
                "File missing".to_owned()
            } else {
                gap.missing.join(" · ")
            };
            checks = checks.child(
                Button::new(format!(
                    "{} · {issue}",
                    track(s, id).map_or(gap.title.as_str(), Track::name)
                ))
                .variant(ButtonVariant::Ghost)
                .on_press_tx(move |_: &mut State, tx| {
                    tx.focus(row_key(id), true);
                    tx.scroll_into_view(row_key(id));
                })
                .build(k)
                .key(format!("set-gap-{id}")),
            );
        }
        content = content.child(checks);
    }
    col()
        .key("set-panel")
        .w(380.0)
        .min_h(0.0)
        .fill(SURFACE)
        .scroll(ScrollSpec::default())
        .child(content)
}

fn suggestions(s: &State, k: &Kit, draft: &Draft, seed: Id) -> El {
    let mut panel = col()
        .gap(10.0)
        .child(heading(k, "Up next"))
        .child(small(k, format!("after {}", title(track(s, seed)))).truncate());
    let mut filters = row().gap(4.0);
    for (priority, label) in [
        (Priority::Balanced, "Balanced"),
        (Priority::Tempo, "Closer tempo"),
        (Priority::Key, "Closer key"),
    ] {
        let item = action(
            k,
            label,
            format!("set-priority-{}", priority.value()),
            true,
            move |s| {
                s.set.priority = priority;
                refresh_suggestions(s);
            },
        )
        .grow(1.0);
        filters = filters.child(if priority == s.set.priority {
            item.label(format!("{label} (selected)")).border(1.0, MUTED)
        } else {
            item
        });
    }
    panel = panel.child(filters).child(row().child(action(
        k,
        if s.set.half_double {
            "✓ Half/double tempo"
        } else {
            "Half/double tempo"
        },
        "set-half-double",
        true,
        |s| {
            s.set.half_double = !s.set.half_double;
            refresh_suggestions(s);
        },
    )));

    if let Some(insights) = &s.set.insights {
        panel = panel.child(action(k, "Clear", "set-clear-steering", true, |s| {
            s.set.insights = None
        }));
        for insight in &insights.suggestions {
            let Some((id, entry)) = insight
                .candidate_id
                .parse::<Id>()
                .ok()
                .and_then(|id| track(s, id).map(|entry| (id, entry)))
            else {
                continue;
            };
            panel = panel.child(pick(
                s,
                k,
                draft,
                seed,
                Pick {
                    id,
                    title: entry.name(),
                    artist: entry.artist.as_deref(),
                    bpm: bpm(s, id),
                    key: key(s, id),
                    reason: Some(&insight.reason),
                },
            ));
        }
    } else if s.set.suggestions_loading {
        panel = panel.child(small(k, "Loading suggestions…"));
    } else if s.set.candidates.is_empty() {
        panel = panel.child(small(
            k,
            if track(s, seed).is_some() {
                "No close matches"
            } else {
                "File missing"
            },
        ));
    } else {
        for candidate in &s.set.candidates {
            let id = candidate.track_id;
            let entry = track(s, id);
            panel = panel.child(pick(
                s,
                k,
                draft,
                seed,
                Pick {
                    id,
                    title: entry.map_or(&candidate.title, Track::name),
                    artist: entry
                        .and_then(|entry| entry.artist.as_deref())
                        .or(candidate.artist.as_deref()),
                    bpm: candidate.bpm,
                    key: keys::parse(candidate.key.as_deref()),
                    reason: None,
                },
            ));
        }
    }
    if let Some(status) = &s.set.ai
        && track(s, seed).is_some()
    {
        if status.configured {
            panel = panel.child(
                row()
                    .gap(8.0)
                    .center_y()
                    .child(
                        TextInput::new(&s.set.intent)
                            .label("Describe the vibe")
                            .placeholder("Describe the vibe…")
                            .width(None)
                            .on_edit(|s: &mut State| &mut s.set.intent)
                            .on_submit(|s: &mut State, _| steer(s))
                            .build(k)
                            .key("set-steer-intent")
                            .grow(1.0),
                    )
                    .child(action(
                        k,
                        if s.set.steering {
                            "Steering…"
                        } else {
                            "Steer"
                        },
                        "set-steer",
                        !s.set.steering && !s.set.intent.text.trim().is_empty(),
                        steer,
                    )),
            );
        }
        panel = panel.child(action(
            k,
            if status.configured {
                "AI settings"
            } else {
                "Set up AI"
            },
            "set-ai-setup",
            true,
            |s| {
                s.set.ai_setup = !s.set.ai_setup;
                if !s.set.ai_setup {
                    s.set.ai_key = TextEdit::default();
                }
            },
        ));
        if s.set.ai_setup {
            panel = panel.child(ai_settings(s, k, status));
        }
    }
    panel
}

struct Pick<'a> {
    id: Id,
    title: &'a str,
    artist: Option<&'a str>,
    bpm: Option<f64>,
    key: Option<keys::Camelot>,
    reason: Option<&'a str>,
}

fn pick(s: &State, k: &Kit, draft: &Draft, seed: Id, pick: Pick<'_>) -> El {
    let id = pick.id;
    let mut info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(pick.title)
                .font(k.ty.ui_medium)
                .color(if s.player.id == Some(id) { ACCENT } else { INK })
                .truncate(),
        )
        .child(small(k, pick.artist.unwrap_or("Unknown artist")).truncate())
        .child(small(k, compat(key(s, seed), pick.key)).truncate());
    if let Some(reason) = pick.reason {
        info = info.child(small(k, reason).truncate());
    }
    let added = draft.track_ids.contains(&id);
    row()
        .key(format!("set-candidate-{id}"))
        .gap(8.0)
        .center_y()
        .radius(6.0)
        .hover(RAISED)
        .child(preview(s, k, id, 40.0, "pick"))
        .child(info)
        .child(key_text(pick.key).w(34.0))
        .child(small(k, format_bpm(pick.bpm)).w(38.0))
        .child(
            action(
                k,
                if added { "✓" } else { "+" },
                format!("set-add-pick-{id}"),
                !added && !s.set.busy && !s.set.save_failed,
                move |s| add_track(s, id, true),
            )
            .label(format!(
                "{} {}",
                if added { "In set" } else { "Add" },
                pick.title
            )),
        )
}

fn ai_settings(s: &State, k: &Kit, status: &AiStatus) -> El {
    let mut settings = col().gap(8.0).child(small(
        k,
        if status.configured {
            "Steering on"
        } else {
            "Steering off"
        },
    ));
    if status.source.as_deref() != Some("environment") {
        let mut controls = row()
            .gap(8.0)
            .center_y()
            .child(
                TextInput::new(&s.set.ai_key)
                    .secure()
                    .label("OpenRouter API key")
                    .placeholder(if status.configured {
                        "Replace key"
                    } else {
                        "OpenRouter API key"
                    })
                    .width(None)
                    .read_only(s.set.busy)
                    .on_edit(|s: &mut State| &mut s.set.ai_key)
                    .on_submit(|s: &mut State, _| update_ai(s, false))
                    .build(k)
                    .key("set-ai-key")
                    .grow(1.0),
            )
            .child(action(
                k,
                "Save key",
                "set-save-ai-key",
                !s.set.busy && !s.set.ai_key.text.trim().is_empty(),
                |s| update_ai(s, false),
            ));
        if status.source.as_deref() == Some("saved") {
            controls = controls.child(action(k, "Remove", "set-remove-ai-key", !s.set.busy, |s| {
                update_ai(s, true)
            }));
        }
        settings = settings.child(controls);
    }
    settings
}
