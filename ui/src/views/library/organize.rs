use super::*;
use backend::PlaylistChange;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Item {
    Track(Id),
    Playlist(Id),
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Mark {
    Before,
    After,
    Copy,
    Move,
}

impl Item {
    fn id(self) -> Id {
        match self {
            Self::Track(id) | Self::Playlist(id) => id,
        }
    }
}

pub(super) fn editable(s: &State) -> Option<Id> {
    let Collection::Playlist(id) = s.library.collection else { return None };
    s.data.as_ref()?.playlists.iter().any(|p| p.id == id && p.kind == PlaylistKind::Playlist).then_some(id)
}

fn commit(s: &mut State, mut edits: Vec<PlaylistChange>, undo: bool, message: String) {
    if s.library.busy || edits.is_empty() { return; }
    s.library.busy = true;
    s.library.picker = None;
    s.request(move |db| {
        db.edit_playlists(&edits)?;
        edits.retain(|edit| edit.before != edit.after);
        for edit in &mut edits {
            std::mem::swap(&mut edit.before, &mut edit.after);
        }
        Ok((db.state()?, edits))
    }, move |s, result| {
        s.library.busy = false;
        match result {
            Ok((data, edits)) => {
                if undo {
                    s.library.undo.pop();
                } else {
                    if s.library.undo.len() == 20 { s.library.undo.remove(0); }
                    s.library.undo.push(edits);
                }
                s.install(data);
                s.notice = Some(message);
            }
            Err(err) => s.notice = Some(err),
        }
    });
}

pub(super) fn undo(s: &mut State) {
    if let Some(edits) = s.library.undo.last() {
        commit(s, edits.clone(), true, "Change undone".into());
    }
}

pub(super) fn transfer(s: &mut State, ids: &[Id], from: Option<Id>, targets: &[Id]) {
    let Some(data) = &s.data else { return };
    if ids.is_empty() || targets.iter().any(|id| Some(*id) == from ||
        !data.playlists.iter().any(|p| p.id == *id && p.kind == PlaylistKind::Playlist)) { return; }
    let mut edits = Vec::new();
    for p in &data.playlists {
        if p.kind != PlaylistKind::Playlist { continue; }
        if !targets.contains(&p.id) && Some(p.id) != from { continue; }
        let mut after = p.track_ids.clone();
        if targets.contains(&p.id) {
            after.extend(ids.iter().filter(|id| !p.track_ids.contains(id)));
        } else {
            after.retain(|id| !ids.contains(id));
        }
        if after != p.track_ids || (from.is_some() && targets.contains(&p.id)) {
            edits.push(PlaylistChange { playlist: Some(p.id), before: p.track_ids.clone(), after });
        }
    }
    s.library.picker = None;
    if edits.is_empty() {
        s.notice = Some("Already in playlist".into());
        return;
    }
    let message = match targets {
        [] => "Removed from playlist".into(),
        [id] => {
            let name = &data.playlists.iter().find(|p| p.id == *id).unwrap().name;
            format!("{} to {name}", if from.is_some() { "Moved" } else { "Added" })
        }
        _ => format!("Updated {} playlists", targets.len()),
    };
    commit(s, edits, false, message);
}

fn reorder(s: &mut State, playlist: Option<Id>, ids: &[Id], target: Id, below: bool) {
    let Some(data) = &s.data else { return };
    let before: Vec<_> = match playlist {
        Some(id) => data.playlists.iter().find(|p| p.id == id).unwrap().track_ids.clone(),
        None => data.playlists.iter().filter(|p| p.kind == PlaylistKind::Playlist).map(|p| p.id).collect(),
    };
    let mut after = before.clone();
    after.retain(|id| !ids.contains(id));
    let Some(i) = after.iter().position(|id| *id == target) else { return };
    let at = i + usize::from(below);
    after.splice(at..at, ids.iter().copied());
    if before != after {
        commit(s, vec![PlaylistChange { playlist, before, after }], false, "Order saved".into());
    }
}

pub(super) fn draggable(s: &State, mut view: El, item: Item, title: &str) -> El {
    let grid = matches!(item, Item::Track(_)) && s.library.mode == Mode::Grid;
    let source = editable(s);
    let manual = source.is_some() && s.library.table.sort() == Some(("order", SortDir::Ascending));
    let selected = matches!(item, Item::Track(_)) && s.library.is_selected(&item.id().to_string());
    let count = s.library.table.selected_len() + s.library.grid_selection.len();
    if s.library.dragging == Some(item) || selected {
        view = view.fill(ACCENT.alpha(0.18));
    }
    if let Some((target, mark)) = s.library.drop_mark && target == item {
        match mark {
            Mark::Copy | Mark::Move => {
                view = view.fill(ACCENT.alpha(0.22)).border(1.0, ACCENT);
            }
            Mark::Before | Mark::After => {
                let start = (mark == Mark::Before).then_some(0.0);
                let end = (mark == Mark::After).then_some(0.0);
                let line = if grid {
                    el().pin(start, Some(0.0), end, Some(0.0)).w(3.0)
                } else {
                    el().pin(Some(0.0), start, Some(0.0), end).h(3.0)
                };
                view = view.child(line.fill(ACCENT).a11y_hidden());
            }
        }
    }
    let below = move |p: rune::PointerEvent| if grid { p.x >= p.w * 0.5 } else { p.y >= p.h * 0.5 };
    if let Item::Track(id) = item {
        view = view.on_secondary_press(move |s: &mut State, point, _| {
            if !s.library.is_selected(&id.to_string()) {
                s.library.clear_selection();
                s.library.table.select(id.to_string());
            }
            s.library.picker = None;
            s.library.menu = Some(MenuPosition::Pointer(point));
        });
    }
    view.drag_payload(item)
        .on_payload_drag_start(move |s: &mut State, _, _| s.library.dragging = Some(item))
        .on_payload_drag_end(|s: &mut State, _, _| s.library.dragging = None)
        .drag_preview_label(if selected && count > 1 { format!("{count} tracks") } else { title.into() })
        .accepts_payload(move |s: &State, payload| !s.library.busy && match (payload.downcast_ref::<Item>(), item) {
            (Some(Item::Track(id)), Item::Track(target)) => manual && *id != target &&
                !(selected && s.library.is_selected(&id.to_string())),
            (Some(Item::Track(_)), Item::Playlist(id)) => source != Some(id),
            (Some(Item::Playlist(id)), Item::Playlist(target)) => *id != target,
            _ => false,
        })
        .on_payload_hover(move |s: &mut State, hover, tx| {
            s.library.drop_mark = hover.point().map(|point| {
                let mark = match (hover.downcast_ref::<Item>(), item) {
                    (Some(Item::Track(_)), Item::Playlist(_)) if source.is_some() && tx.mods().shift => Mark::Move,
                    (Some(Item::Track(_)), Item::Playlist(_)) => Mark::Copy,
                    _ if below(point) => Mark::After,
                    _ => Mark::Before,
                };
                (item, mark)
            });
        })
        .on_payload_drop_as(move |s: &mut State, dragged: &Item, point, tx| {
            let ids = if matches!(dragged, Item::Track(_)) && s.library.is_selected(&dragged.id().to_string()) {
                s.library.selected()
            } else { vec![dragged.id()] };
            match (*dragged, item) {
                (Item::Track(_), Item::Playlist(id)) => transfer(s, &ids, source.filter(|_| tx.mods().shift), &[id]),
                (Item::Track(_), Item::Track(target)) => reorder(s, source, &ids, target, below(point)),
                (Item::Playlist(_), Item::Playlist(target)) => reorder(s, None, &ids, target, below(point)),
                _ => {}
            }
        })
}

pub(super) enum MenuPosition {
    Toolbar,
    Pointer(rune::PointerPress),
}

pub(super) fn actions(s: &State, k: &Kit, layer: &mut Vec<El>, ids: &[Id]) -> El {
    use rune_kit::{Menu, MenuItem};
    let trigger = clickable(el().size(36.0, 34.0).radius(6.0).center().hover_fill(CONTROL)
        .help("More track actions").child(kit::icon("more", 18.0, SECONDARY)),
        "More track actions", "more-track-actions", |s| s.library.menu = Some(MenuPosition::Toolbar));
    let Some(position) = &s.library.menu else { return trigger };
    let item = |label: &str, key: &str, f: fn(&mut State)| {
        MenuItem::new(label).key(key).on_select(move |s: &mut State| {
            s.library.menu = None;
            f(s);
        })
    };
    let mut menu = Menu::new("track-actions").trigger(trigger).open(true).min_width(210.0)
        .surface_fill(RAISED).on_close(|s: &mut State| s.library.menu = None);
    if let MenuPosition::Pointer(p) = position {
        menu = menu.at(p.x, p.y);
        if set::can_switch(s) {
            menu = menu.item(item("Add to set", "menu-set", |s| set::add_tracks(s, s.library.selected())));
        }
        menu = menu.item(item("Queue in player", "menu-queue", |s| s.player.enqueue(&s.library.selected())))
            .item(item("Add to playlist…", "menu-add", |s| s.library.pick(Picker::Add)));
        if editable(s).is_some() {
            menu = menu.item(item("Move to playlist…", "menu-move", |s| s.library.pick(Picker::Move)));
        }
        menu = menu.separator();
    }
    if let [id] = ids && let Some(track) = s.data.as_ref().and_then(|d| d.tracks.iter().find(|t| t.id == *id)) {
        let id = *id;
        let favorite = !track.favorite;
        menu = menu.item(MenuItem::new(if favorite { "Add to favourites" } else { "Remove from favourites" })
            .key("toggle-favourite").on_select(move |s: &mut State| {
                s.library.menu = None;
                s.request(move |db| { db.set_favorite(id, favorite)?; db.state() },
                    |s, result| match result { Ok(data) => s.install(data), Err(e) => s.notice = Some(e) });
            }));
    }
    if editable(s).is_some() {
        menu = menu.item(item("Remove from playlist", "remove-from-playlist", |s| {
            transfer(s, &s.library.selected(), editable(s), &[]);
        }));
    }
    menu = menu.item(item("Analyze", "analyze-selected", |s| s.enqueue_analysis(&s.library.selected())));
    if ids.iter().any(|id| s.facts.get(id).and_then(|f| f.loudness).and_then(|l| l.integrated_lufs).is_none()) {
        menu = menu.item(item("Measure loudness", "measure-selected-loudness", |s| s.enqueue_loudness(&s.library.selected())).description("Optional for auto-gain"));
    }
    let restore = s.library.collection == Collection::Pending;
    menu.separator().item(MenuItem::new(if restore { "Keep files" } else { "Mark for deletion" })
        .key("stage-delete").danger(!restore).on_select(move |s: &mut State| {
            s.library.menu = None;
            stage(s, restore);
        })).build(k, layer)
}

pub(super) fn rename(s: &mut State) {
    let Some(id) = editable(s) else { return };
    let Some(field) = &s.library.rename else { return };
    let name = field.text.trim().to_owned();
    if name.is_empty() || s.library.busy { return; }
    if s.library.playlist_names.iter().any(|(&other, label)| other != id && label.eq_ignore_ascii_case(&name)) {
        s.notice = Some("A playlist with this name already exists.".into());
        return;
    }
    s.library.busy = true;
    s.request(move |db| { db.rename_playlist(id, &name)?; db.state() }, move |s, result| {
        s.library.busy = false;
        match result {
            Ok(data) => {
                if editable(s) == Some(id) {
                    s.library.rename = None;
                    s.library.playlist_query = TextEdit::default();
                }
                s.install(data);
            }
            Err(e) => s.notice = Some(e),
        }
    });
}
