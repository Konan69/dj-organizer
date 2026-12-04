use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, el, row, text};
use rune_kit::{Cell, Kit, SortDir, Table, TableColumn, TableState, TableStyle, TextInput};
use serde_json::{Value, json};

use crate::api::{Api, Id, LibraryState, Track, TrackFacts};
use crate::{ACCENT, CONTROL, INK, MUTED, RAISED, SURFACE, State, Tab, button, keys, player};

#[derive(Clone, Copy, Default, PartialEq)]
enum Collection {
    #[default]
    All,
    Favourites,
    Unfiled,
    Pending,
    Playlist(Id),
}

#[derive(Clone, Copy, PartialEq)]
enum Picker {
    Add,
    Copy,
    Move,
}

#[derive(Clone)]
struct Membership {
    ids: Vec<Id>,
    playlist: Id,
    add: bool,
}

#[derive(Default)]
struct Filters {
    duplicates: bool,
    shared: bool,
    staged: bool,
    quality: Option<bool>,
}

pub struct Library {
    collection: Collection,
    search: TextEdit,
    table: TableState,
    rows: Vec<(usize, String)>,
    playlist_names: HashMap<Id, String>,
    filters: Filters,
    picker: Option<Picker>,
    targets: HashSet<Id>,
    undo: Vec<Membership>,
    pub busy: bool,
}

impl Default for Library {
    fn default() -> Self {
        let mut table = TableState::new().key("tracks").multi_select(true);
        table.set_sort("artist", SortDir::Ascending);
        Self {
            collection: Collection::All,
            search: TextEdit::default(),
            table,
            rows: Vec::new(),
            playlist_names: HashMap::new(),
            filters: Filters::default(),
            picker: None,
            targets: HashSet::new(),
            undo: Vec::new(),
            busy: false,
        }
    }
}

impl Library {
    pub fn refresh(&mut self, data: &LibraryState, facts: &HashMap<Id, TrackFacts>) {
        self.playlist_names = data
            .playlists
            .iter()
            .map(|p| (p.id, p.name.clone()))
            .collect();
        let terms: Vec<_> = self
            .search
            .text
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let duplicates: HashSet<_> = data.duplicate_ids.iter().copied().collect();
        let relevant = |t: &Track| match self.collection {
            Collection::All => true,
            Collection::Favourites => t.favorite != 0,
            Collection::Unfiled => t.playlists.is_empty(),
            Collection::Pending => t.pending_delete,
            Collection::Playlist(id) => t.playlists.contains(&id),
        };
        self.rows = data
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                relevant(t)
                    && (!self.filters.duplicates || duplicates.contains(&t.id))
                    && (!self.filters.shared || t.playlists.len() > 1)
                    && (!self.filters.staged || t.pending_delete)
                    && self
                        .filters
                        .quality
                        .is_none_or(|lossless| (t.bitrate.unwrap_or(0) > 400) == lossless)
                    && (terms.is_empty() || {
                        let hay = format!(
                            "{} {} {} {}",
                            t.name(),
                            t.artist.as_deref().unwrap_or(""),
                            t.folder,
                            t.filename
                        )
                        .to_lowercase();
                        terms.iter().all(|term| hay.contains(term))
                    })
            })
            .map(|(i, t)| (i, t.id.to_string()))
            .collect();
        let (column, direction) = self.table.sort().unwrap_or(("artist", SortDir::Ascending));
        self.rows.sort_by_cached_key(|(index, _)| {
            let track = &data.tracks[*index];
            let fact = facts.get(&track.id);
            match column {
                "title" => (false, 0, track.name().to_lowercase()),
                "playlists" => (
                    false,
                    0,
                    playlist_text(track, &self.playlist_names).to_lowercase(),
                ),
                "duration" => (
                    false,
                    (track.duration.unwrap_or(0.0) * 1000.0) as i64,
                    String::new(),
                ),
                "key" => {
                    let key = fact.and_then(|f| keys::parse(f.key.as_deref()));
                    (
                        key.is_none(),
                        key.map_or(0, keys::Camelot::rank),
                        String::new(),
                    )
                }
                "bpm" => {
                    let bpm = fact.and_then(|f| f.bpm);
                    (
                        bpm.is_none(),
                        (bpm.unwrap_or(0.0) * 1000.0) as i64,
                        String::new(),
                    )
                }
                _ => (
                    false,
                    0,
                    track.artist.as_deref().unwrap_or("").to_lowercase(),
                ),
            }
        });
        if direction == SortDir::Descending {
            let known = self
                .rows
                .iter()
                .position(|(index, _)| {
                    let fact = facts.get(&data.tracks[*index].id);
                    match column {
                        "key" => fact.and_then(|f| keys::parse(f.key.as_deref())).is_none(),
                        "bpm" => fact.and_then(|f| f.bpm).is_none(),
                        _ => false,
                    }
                })
                .unwrap_or(self.rows.len());
            self.rows[..known].reverse();
        }
    }

    fn selected(&self) -> Vec<Id> {
        let selected: HashSet<_> = self.table.selected().collect();
        self.rows
            .iter()
            .filter(|(_, id)| selected.contains(id.as_str()))
            .filter_map(|(_, id)| id.parse().ok())
            .collect()
    }

    fn pick(&mut self, mode: Picker) {
        self.picker = Some(mode);
        self.targets.clear();
    }
}

fn track_at(s: &State, row: usize) -> &Track {
    &s.data.as_ref().expect("library loaded").tracks[s.library.rows[row].0]
}

fn playlist_text(track: &Track, names: &HashMap<Id, String>) -> String {
    track
        .playlists
        .iter()
        .filter_map(|id| names.get(id).map(String::as_str))
        .collect::<Vec<_>>()
        .join(", ")
}

fn membership(s: &mut State, edits: Vec<Membership>, undo: bool) {
    if s.library.busy || edits.is_empty() {
        return;
    }
    s.library.busy = true;
    s.library.picker = None;
    s.request(
        move |api| {
            let mut reverted = Vec::new();
            let mut error = None;
            for edit in edits {
                match api.membership(edit.playlist, &edit.ids, edit.add) {
                    Ok(0) => {}
                    Ok(_) => reverted.push(Membership {
                        add: !edit.add,
                        ..edit
                    }),
                    Err(issue) => {
                        error = Some(issue);
                        break;
                    }
                }
            }
            reverted.reverse();
            Ok((api.get("/state"), reverted, error))
        },
        move |s, result| {
            s.library.busy = false;
            match result {
                Ok((data, reverted, error)) => {
                    if !undo && !reverted.is_empty() {
                        s.library.undo = reverted;
                    }
                    if undo && error.is_none() {
                        s.library.undo.clear();
                    }
                    s.notice = match data {
                        Ok(data) => {
                            s.install(data);
                            error.or_else(|| {
                                Some(
                                    if undo {
                                        "Change undone"
                                    } else {
                                        "Playlists updated"
                                    }
                                    .into(),
                                )
                            })
                        }
                        Err(issue) => error.or(Some(issue)),
                    };
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn apply_picker(s: &mut State) {
    let Some(mode) = s.library.picker else { return };
    let Some(data) = &s.data else { return };
    let selected: HashSet<_> = s.library.selected().into_iter().collect();
    let mut edits = Vec::new();
    for p in &data.playlists {
        if s.library.targets.contains(&p.id) {
            let ids: Vec<_> = data
                .tracks
                .iter()
                .filter(|t| selected.contains(&t.id) && !t.playlists.contains(&p.id))
                .map(|t| t.id)
                .collect();
            if !ids.is_empty() {
                edits.push(Membership {
                    ids,
                    playlist: p.id,
                    add: true,
                });
            }
        }
    }
    if mode == Picker::Move && !s.library.targets.is_empty() {
        if let Collection::Playlist(playlist) = s.library.collection {
            edits.push(Membership {
                ids: selected.into_iter().collect(),
                playlist,
                add: false,
            });
        }
    }
    if edits.is_empty() {
        s.library.picker = None;
        s.notice = Some("No playlist memberships changed".into());
    } else {
        membership(s, edits, false);
    }
}

fn mutate(s: &mut State, work: impl FnOnce(&Api) -> crate::api::Result<Value> + Send + 'static) {
    if s.library.busy {
        return;
    }
    s.library.busy = true;
    s.request(
        move |api| {
            work(api)?;
            api.get("/state")
        },
        |s, result| {
            s.library.busy = false;
            match result {
                Ok(data) => s.install(data),
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn undo(s: &mut State) {
    membership(s, s.library.undo.clone(), true);
}

fn stage(s: &mut State, restore: bool) {
    let ids = s.library.selected();
    if !ids.is_empty() {
        mutate(s, move |api| {
            api.post(
                if restore { "/delete/undo" } else { "/delete" },
                json!({ "trackIds": ids }),
            )
        });
        s.library.table.clear_selection();
    }
}

fn table(s: &State, k: &Kit) -> El {
    let mut style = TableStyle::from_kit(k);
    style.row_height = 64.0;
    style.header_height = 40.0;
    let mut table = Table::new(
        |s: &State| &s.library.table,
        |s: &mut State| &mut s.library.table,
        |s: &State| s.library.rows.len(),
        |s: &State, i| Cow::Borrowed(s.library.rows[i].1.as_str()),
    )
    .name("Tracks")
    .style(style)
    .scroll_wide(true)
    .column(TableColumn::new("play", " ").width(58.0).resizable(false))
    .column(
        TableColumn::new("title", "Track")
            .flex(1.5)
            .min(136.0)
            .sortable(),
    )
    .column(
        TableColumn::new("artist", "Artist")
            .flex(1.0)
            .min(100.0)
            .sortable(),
    );
    if !matches!(s.library.collection, Collection::Playlist(_)) {
        table = table.column(
            TableColumn::new("playlists", "Playlists")
                .flex(1.0)
                .min(112.0)
                .sortable(),
        );
    }
    let k = k.clone();
    table
        .column(
            TableColumn::new("duration", "Length")
                .width(72.0)
                .sortable(),
        )
        .column(TableColumn::new("key", "Key").width(70.0).sortable())
        .column(TableColumn::new("bpm", "BPM").width(72.0).sortable())
        .column(
            TableColumn::new("favorite", " ")
                .width(54.0)
                .resizable(false),
        )
        .cell({
            let k = k.clone();
            move |s: &State, i, column| {
                let t = track_at(s, i);
                let id = t.id;
                let facts = s.facts.get(&id);
                match column {
                    "play" => {
                        let playing = s.player.is_playing(id);
                        let label = if playing { "Pause" } else { "Play" };
                        Cell::el(
                            button(
                                if playing { "Ⅱ" } else { "▶" },
                                format!("play-{id}"),
                                &k,
                                move |s| s.player.play_or_toggle(id),
                            )
                            .label(format!("{label} {}", t.name()))
                            .size(40.0, 40.0),
                        )
                    }
                    "title" => Cell::text(t.name()),
                    "artist" => Cell::text(t.artist.as_deref().unwrap_or("—")).muted(),
                    "playlists" => {
                        let label = playlist_text(t, &s.library.playlist_names);
                        Cell::text(if label.is_empty() {
                            "—".into()
                        } else {
                            label
                        })
                        .muted()
                    }
                    "duration" => Cell::text(player::time(t.duration.unwrap_or(0.0)))
                        .mono()
                        .muted(),
                    "key" => match facts.and_then(|f| keys::parse(f.key.as_deref())) {
                        Some(key) => Cell::text(key.label()).color(key.color()),
                        None => Cell::text("—").muted(),
                    },
                    "bpm" => Cell::text(
                        facts
                            .and_then(|f| f.bpm)
                            .map_or("—".into(), |v| format!("{v}")),
                    )
                    .mono()
                    .muted(),
                    _ => {
                        let starred = t.favorite != 0;
                        Cell::el(
                            button(
                                if starred { "★" } else { "☆" },
                                format!("favorite-{id}"),
                                &k,
                                move |s| {
                                    mutate(s, move |api| {
                                        api.post(
                                            &format!("/track/{id}/favorite"),
                                            json!({ "on": !starred }),
                                        )
                                    });
                                },
                            )
                            .label(if starred {
                                "Remove favourite"
                            } else {
                                "Favourite"
                            }),
                        )
                    }
                }
            }
        })
        .on_sort(|s: &mut State, _, _, _| s.refresh_rows())
        .on_open(|s: &mut State, id, _| {
            if let Ok(id) = id.parse() {
                s.player.play(id);
            }
        })
        .build(s, &k)
        .grow(1.0)
        .min_h(0.0)
}

fn rail_item(
    s: &State,
    k: &Kit,
    dest: Collection,
    key: impl Into<String>,
    icon: &str,
    label: &str,
    count: usize,
) -> El {
    k.interactive(
        row()
            .key(key)
            .label(label)
            .role("button")
            .focusable(true)
            .h(36.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(6.0)
            .fill(if s.library.collection == dest {
                RAISED
            } else {
                SURFACE
            })
            .child(
                text(icon)
                    .color(if s.library.collection == dest {
                        ACCENT
                    } else {
                        MUTED
                    })
                    .w(18.0),
            )
            .child(text(label).color(INK).truncate().grow(1.0).min_w(0.0))
            .child(text(count.to_string()).font(k.ty.text_small).color(MUTED))
            .on_press(move |s: &mut State| {
                s.library.collection = dest;
                s.library.picker = None;
                s.library.table.clear_selection();
                s.refresh_rows();
            }),
    )
}

fn rail(s: &State, k: &Kit, data: &LibraryState) -> El {
    let n = &data.counts;
    let mut nav = col().padding(10.0).gap(2.0).child(
        text("Collections")
            .font(k.ty.text_small_medium)
            .color(MUTED)
            .px(10.0)
            .py(10.0),
    );
    for (dest, key, icon, title, count) in [
        (Collection::All, "all-tracks", "▤", "All tracks", n.tracks),
        (
            Collection::Favourites,
            "favourites",
            "☆",
            "Favourites",
            n.favorites,
        ),
        (Collection::Unfiled, "unfiled", "◇", "Unfiled", n.unfiled),
        (
            Collection::Pending,
            "pending-deletes",
            "×",
            "Pending deletes",
            n.pending_deletes,
        ),
    ] {
        nav = nav.child(rail_item(s, k, dest, key, icon, title, count));
    }
    nav = nav.child(
        text("Playlists")
            .font(k.ty.text_small_medium)
            .color(MUTED)
            .px(10.0)
            .py(10.0),
    );
    for p in &data.playlists {
        nav = nav.child(rail_item(
            s,
            k,
            Collection::Playlist(p.id),
            format!("playlist-{}", p.id),
            if p.is_manual != 0 { "☆" } else { "≡" },
            &p.name,
            p.count,
        ));
    }
    col()
        .key("playlist-sidebar")
        .w(260.0)
        .min_h(0.0)
        .fill(SURFACE)
        .scroll(ScrollSpec::default())
        .child(nav)
}

fn picker(s: &State, k: &Kit, data: &LibraryState, mode: Picker) -> El {
    let mut items = col().gap(4.0);
    for p in &data.playlists {
        if mode == Picker::Move && s.library.collection == Collection::Playlist(p.id) {
            continue;
        }
        let id = p.id;
        let selected = s.library.targets.contains(&id);
        items = items.child(button(
            format!("{} {}", if selected { "✓" } else { "□" }, p.name),
            format!("target-{id}"),
            k,
            move |s| {
                if !s.library.targets.remove(&id) {
                    s.library.targets.insert(id);
                }
            },
        ));
    }
    let action = match mode {
        Picker::Add => "Add",
        Picker::Copy => "Copy",
        Picker::Move => "Move",
    };
    col()
        .key("playlist-picker")
        .fill(RAISED)
        .padding(12.0)
        .gap(8.0)
        .child(text(format!("{action} to playlist")).color(INK))
        .child(col().h(152.0).scroll(ScrollSpec::default()).child(items))
        .child(
            row()
                .gap(8.0)
                .child(button("Cancel", "cancel-picker", k, |s| {
                    s.library.picker = None
                }))
                .child(button(action, "apply-playlist-picker", k, apply_picker)),
        )
}

fn toolbar(s: &State, k: &Kit, data: &LibraryState, selected: Vec<Id>) -> El {
    let mut tools = row()
        .key("library-tools-row")
        .px(24.0)
        .pb(16.0)
        .center_y()
        .gap(8.0);
    if selected.is_empty() {
        tools = tools.child(
            TextInput::new(&s.library.search)
                .placeholder("Search")
                .label("Search title, artist or folder")
                .width(Some(250.0))
                .on_edit(|s: &mut State| &mut s.library.search)
                .on_change(|s: &mut State, _| s.refresh_rows())
                .on_key(|_: &mut State, e, tx| {
                    if e.key == Key::Escape {
                        tx.blur();
                        true
                    } else {
                        false
                    }
                })
                .build(k)
                .key("library-search"),
        );
        let f = &s.library.filters;
        let duplicates = format!(
            "Duplicates{}",
            if data.counts.duplicates == 0 {
                String::new()
            } else {
                format!("  {}", data.counts.duplicates)
            }
        );
        for (label, key, active, toggle) in [
            (
                duplicates.as_str(),
                "filter-duplicates",
                f.duplicates,
                (|f: &mut Filters| f.duplicates = !f.duplicates) as fn(&mut Filters),
            ),
            ("In 2+ playlists", "filter-shared", f.shared, |f| {
                f.shared = !f.shared
            }),
            ("Deleting", "filter-deleting", f.staged, |f| {
                f.staged = !f.staged
            }),
        ] {
            tools = tools.child(
                button(label, key, k, move |s| {
                    toggle(&mut s.library.filters);
                    s.refresh_rows();
                })
                .fill(if active { RAISED } else { CONTROL }),
            );
        }
        tools = tools.child(button(
            match f.quality {
                None => "Any quality",
                Some(true) => "Lossless only",
                Some(false) => "Compressed only",
            },
            "filter-quality",
            k,
            |s| {
                let f = &mut s.library.filters;
                f.quality = match f.quality {
                    None => Some(true),
                    Some(true) => Some(false),
                    Some(false) => None,
                };
                s.refresh_rows();
            },
        ));
    } else {
        tools = tools
            .child(text(format!("{} selected", selected.len())).color(MUTED))
            .child(button("Add to playlist…", "add-to-playlist", k, |s| {
                s.library.pick(Picker::Add)
            }));
        if let Collection::Playlist(playlist) = s.library.collection {
            tools = tools
                .child(button("Copy to playlist…", "copy-to-playlist", k, |s| {
                    s.library.pick(Picker::Copy)
                }))
                .child(button("Move to playlist…", "move-to-playlist", k, |s| {
                    s.library.pick(Picker::Move)
                }))
                .child(button("Remove", "remove-from-playlist", k, move |s| {
                    membership(
                        s,
                        vec![Membership {
                            ids: selected.clone(),
                            playlist,
                            add: false,
                        }],
                        false,
                    );
                }));
        }
        let restore = s.library.collection == Collection::Pending;
        tools = tools.child(button(
            if restore { "Restore" } else { "Delete" },
            "stage-delete",
            k,
            move |s| stage(s, restore),
        ));
        tools = tools.child(button("Clear", "clear-selection", k, |s| {
            s.library.table.clear_selection()
        }));
    }
    if !s.library.undo.is_empty() {
        tools = tools
            .child(el().grow(1.0))
            .child(button("Undo", "undo-membership", k, undo));
    }
    tools
}

pub fn view(s: &State, k: &Kit) -> El {
    let data = s.data.as_ref().expect("library loaded");
    let (title, total) = match s.library.collection {
        Collection::All => ("All tracks", data.counts.tracks),
        Collection::Favourites => ("Favourites", data.counts.favorites),
        Collection::Unfiled => ("Unfiled", data.counts.unfiled),
        Collection::Pending => ("Pending deletes", data.counts.pending_deletes),
        Collection::Playlist(id) => data
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map_or(("Playlist", 0), |p| (p.name.as_str(), p.count)),
    };
    let shown = s.library.rows.len();
    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .child(
            row()
                .px(24.0)
                .h(66.0)
                .center_y()
                .gap(12.0)
                .child(
                    text(title)
                        .font(rune::TextStyle::new(24.0, 650.0))
                        .color(INK)
                        .truncate(),
                )
                .child(
                    text(if shown == total {
                        format!("{total} tracks")
                    } else {
                        format!("{shown} of {total} tracks")
                    })
                    .font(k.ty.text_small)
                    .color(MUTED),
                ),
        )
        .child(toolbar(s, k, data, s.library.selected()));
    if let Some(mode) = s.library.picker {
        main = main.child(picker(s, k, data, mode));
    }
    let content = if shown == 0 {
        col().center().child(
            text(if total == 0 {
                "No tracks"
            } else {
                "No tracks match"
            })
            .color(MUTED),
        )
    } else {
        table(s, k)
    };
    row()
        .key("library")
        .min_h(0.0)
        .child(rail(s, k, data))
        .child(main.child(content.grow(1.0).min_h(0.0)))
}

pub fn on_escape(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key != Key::Escape {
        return false;
    }
    if s.modal.take().is_some() || std::mem::take(&mut s.menu) || s.library.picker.take().is_some()
    {
        return true;
    }
    if s.tab == Tab::Library && !tx.text_focused() && s.library.table.selected_len() > 0 {
        s.library.table.clear_selection();
        return true;
    }
    false
}

pub fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tab != Tab::Library
        || s.modal.is_some()
        || s.library.picker.is_some()
        || s.library.search.focused
    {
        return false;
    }
    let plain = !event.mods.cmd && !event.mods.ctrl && !event.mods.alt;
    match &event.key {
        Key::Text(key) if key == "/" && plain => {
            s.library.table.clear_selection();
            tx.focus("library-search", true);
        }
        Key::Text(key) if key == " " && plain => {
            if let Some(id) = s.library.selected().first().copied().or(s.player.id) {
                s.player.play_or_toggle(id);
            }
        }
        Key::Delete | Key::Backspace if plain && !s.library.selected().is_empty() => {
            stage(s, false)
        }
        Key::Command('z') if !event.mods.shift && !s.library.undo.is_empty() => undo(s),
        _ => return false,
    }
    true
}
