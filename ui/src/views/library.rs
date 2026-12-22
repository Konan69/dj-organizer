mod organize;

use organize::{Item, Mark, draggable, editable, transfer, undo};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use rune::{
    Align, Color, El, GrowthSpec, Key, KeyEvent, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row,
    text,
};
use rune_kit::{
    Cell, Kit, ScrollBar, ScrollBarStyle, Select, SelectAppearance, SortDir, Table, TableColumn,
    TableState, TableStyle, TextInput,
};

use crate::views::{modals, set};
use crate::{
    ACCENT, BG, CONTROL, INK, LINE, MUTED, RAISED, SECONDARY, SURFACE, State, Tab,
    WARN, button, clickable, keys, kit, player,
};
use backend::{Id, LibraryState, PlaylistKind, Track, analysis::Source, prep::TrackFacts};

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

#[derive(Clone, Copy, Default, PartialEq)]
enum Mode {
    Compact,
    #[default]
    List,
    Grid,
}

const SORTS: [(&str, &str, SortDir); 10] = [
    ("order", "Playlist order", SortDir::Ascending),
    ("artist", "By artist", SortDir::Ascending),
    ("title", "By title", SortDir::Ascending),
    ("duration", "By length", SortDir::Descending),
    ("energy", "By energy", SortDir::Descending),
    ("key", "By key", SortDir::Ascending),
    ("bpm", "By BPM", SortDir::Ascending),
    ("bitrate", "By quality", SortDir::Descending),
    ("size", "By file size", SortDir::Descending),
    ("added_at", "By date added", SortDir::Descending),
];

const VIBE_CHIPS: [&str; 13] = [
    "Dark",
    "Bright",
    "Driving",
    "Chilled",
    "Hard",
    "Smooth",
    "Vocal",
    "Instr.",
    "Elec.",
    "Organic",
    "Hypnotic",
    "Percussive",
    "Melodic",
];

const QUALITY: [&str; 3] = ["Any quality", "Lossless only", "Compressed only"];

#[derive(Default)]
struct Filters {
    duplicates: bool,
    shared: bool,
    staged: bool,
    headroom: bool,
    unanalyzed: bool,
    no_loudness: bool,
    quality: Option<bool>,
    vibes: HashSet<&'static str>,
}

pub struct Library {
    collection: Collection,
    search: TextEdit,
    playlist_query: TextEdit,
    destination: TextEdit,
    table: TableState,
    grid_selection: HashSet<String>,
    mode: Mode,
    grid_width: f32,
    sort_open: bool,
    quality_open: bool,
    filters_open: bool,
    rows: Vec<(usize, String)>,
    playlist_names: HashMap<Id, String>,
    filters: Filters,
    picker: Option<Picker>,
    targets: HashSet<Id>,
    undo: Vec<Vec<backend::PlaylistChange>>,
    dragging: Option<Item>,
    drop_mark: Option<(Item, Mark)>,
    menu: Option<organize::MenuPosition>,
    rename: Option<TextEdit>,
    pub busy: bool,
}

impl Default for Library {
    fn default() -> Self {
        let mut table = TableState::new().key("tracks").multi_select(true);
        table.set_sort("artist", SortDir::Ascending);
        Self {
            collection: Collection::All,
            search: TextEdit::default(),
            playlist_query: TextEdit::default(),
            destination: TextEdit::default(),
            table,
            grid_selection: HashSet::new(),
            mode: Mode::List,
            grid_width: 960.0,
            sort_open: false,
            quality_open: false,
            filters_open: false,
            rows: Vec::new(),
            playlist_names: HashMap::new(),
            filters: Filters::default(),
            picker: None,
            targets: HashSet::new(),
            undo: Vec::new(),
            dragging: None,
            drop_mark: None,
            menu: None,
            rename: None,
            busy: false,
        }
    }
}

impl Library {
    pub fn refresh(&mut self, data: &LibraryState, facts: &HashMap<Id, TrackFacts>) {
        if data.counts.pending_deletes == 0 {
            self.filters.staged = false;
            if self.collection == Collection::Pending {
                self.collection = Collection::All;
            }
        }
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
            Collection::Favourites => t.favorite,
            Collection::Unfiled => t.unfiled,
            Collection::Pending => t.pending_delete,
            Collection::Playlist(id) => t.playlists.contains(&id),
        };
        self.rows = data
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| {
                let fact = facts.get(&t.id);
                let analyzed = fact.is_some_and(|f| f.beat_source.is_some());
                let by_headroom = fact
                    .and_then(|f| f.beat_source.as_ref())
                    .is_some_and(|s| matches!(s, Source::Model(_) | Source::UserEdit));
                let has_loudness = fact
                    .and_then(|f| f.loudness)
                    .and_then(|l| l.integrated_lufs)
                    .is_some();
                relevant(t)
                    && (!self.filters.duplicates || duplicates.contains(&t.id))
                    && (!self.filters.shared || t.playlists.len() > 1)
                    && (!self.filters.staged || t.pending_delete)
                    && (!self.filters.headroom || by_headroom)
                    && (!self.filters.unanalyzed || !analyzed)
                    && (!self.filters.no_loudness || (analyzed && !has_loudness))
                    && self
                        .filters
                        .quality
                        .is_none_or(|lossless| (t.bitrate.unwrap_or(0) > 400) == lossless)
                    && (self.filters.vibes.is_empty()
                        || fact.and_then(|f| f.vibes).is_some_and(|v| {
                            self.filters.vibes.iter().all(|chip| v.matches_chip(chip))
                        }))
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
        if column == "order" && let Collection::Playlist(id) = self.collection
            && let Some(p) = data.playlists.iter().find(|p| p.id == id)
        {
            let order: HashMap<_, _> = p.track_ids.iter().enumerate().map(|(i, &id)| (id, i)).collect();
            self.rows.sort_by_key(|(i, _)| order[&data.tracks[*i].id]);
            return;
        }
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
                "bitrate" => (false, track.bitrate.unwrap_or_default(), String::new()),
                "size" => (false, track.size.unwrap_or_default(), String::new()),
                "added_at" => (false, track.added_at.unwrap_or_default(), String::new()),
                "energy" => {
                    let energy = fact.and_then(|f| f.energy_1_10);
                    (
                        energy.is_none(),
                        (energy.unwrap_or(0.0) * 100.0) as i64,
                        String::new(),
                    )
                }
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
                "analysis" => {
                    let rank = match fact.and_then(|f| f.beat_source.as_ref()) {
                        Some(Source::UserEdit) => 0,
                        Some(Source::Model(_)) => 1,
                        Some(Source::Rekordbox) => 2,
                        None => 3,
                    };
                    let has_lufs = fact
                        .and_then(|f| f.loudness)
                        .and_then(|l| l.integrated_lufs)
                        .is_some();
                    (rank == 3, rank * 2 + i64::from(!has_lufs), String::new())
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
                        "energy" => fact.and_then(|f| f.energy_1_10).is_none(),
                        "key" => fact.and_then(|f| keys::parse(f.key.as_deref())).is_none(),
                        "bpm" => fact.and_then(|f| f.bpm).is_none(),
                        "analysis" => fact.and_then(|f| f.beat_source.as_ref()).is_none(),
                        _ => false,
                    }
                })
                .unwrap_or(self.rows.len());
            self.rows[..known].reverse();
        }
    }

    pub fn select_track(
        &mut self,
        id: Id,
        data: Option<&LibraryState>,
        facts: &HashMap<Id, TrackFacts>,
    ) {
        let key = id.to_string();
        if !self.rows.iter().any(|(_, row_id)| row_id == &key) {
            self.collection = Collection::All;
            if self.table.sort().is_some_and(|(k, _)| k == "order") { self.table.clear_sort(); }
            self.search = TextEdit::default();
            self.filters = Filters::default();
            if let Some(data) = data {
                self.refresh(data, facts);
            }
        }
        self.clear_selection();
        self.table.select(key);
    }

    pub fn step_track(&self, current: Option<Id>, delta: isize, data: &LibraryState) -> Option<Id> {
        if self.rows.is_empty() {
            return None;
        }
        let pos = current
            .and_then(|id| self.rows.iter().position(|(idx, _)| data.tracks[*idx].id == id))
            .unwrap_or(0);
        let next = (pos as isize + delta).rem_euclid(self.rows.len() as isize) as usize;
        Some(data.tracks[self.rows[next].0].id)
    }

    pub fn upcoming_tracks(
        &self,
        current: Option<Id>,
        limit: usize,
        data: &LibraryState,
    ) -> Vec<Id> {
        if self.rows.is_empty() || limit == 0 {
            return Vec::new();
        }
        let start = current
            .and_then(|id| self.rows.iter().position(|(idx, _)| data.tracks[*idx].id == id))
            .map_or(0, |pos| pos + 1);
        self.rows
            .iter()
            .skip(start)
            .take(limit)
            .map(|(idx, _)| data.tracks[*idx].id)
            .collect()
    }

    pub fn shuffled_track(
        &self,
        current: Option<Id>,
        seed: u64,
        data: &LibraryState,
    ) -> Option<Id> {
        if self.rows.is_empty() {
            return None;
        }
        if self.rows.len() == 1 {
            return Some(data.tracks[self.rows[0].0].id);
        }
        let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1);
        x ^= x >> 30;
        x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        x ^= x >> 27;
        let pick = (x as usize) % self.rows.len();
        let candidate = data.tracks[self.rows[pick].0].id;
        if Some(candidate) == current {
            let alt = (pick + 1) % self.rows.len();
            Some(data.tracks[self.rows[alt].0].id)
        } else {
            Some(candidate)
        }
    }

    fn is_selected(&self, id: &str) -> bool {
        self.table.is_selected(id) || self.grid_selection.contains(id)
    }

    fn clear_selection(&mut self) {
        self.table.clear_selection();
        self.grid_selection.clear();
    }

    fn select_card(&mut self, id: Id, mods: rune::Mods) {
        let key = id.to_string();
        if mods.shift && let Some(anchor) = self.table.cursor()
            && let Some(a) = self.rows.iter().position(|(_, k)| k == anchor)
            && let Some(b) = self.rows.iter().position(|(_, k)| *k == key)
        {
            self.table.clear_selection();
            self.grid_selection = self.rows[a.min(b)..=a.max(b)].iter().map(|(_, k)| k.clone()).collect();
        } else if mods.cmd || mods.ctrl {
            self.grid_selection.extend(self.table.selected().map(str::to_owned));
            self.table.select(&key);
            if self.grid_selection.remove(&key) {
                self.table.clear_selection();
            }
        } else {
            self.grid_selection.clear();
            self.table.select(key);
        }
    }

    fn selected(&self) -> Vec<Id> {
        self.rows
            .iter()
            .filter(|(_, id)| self.is_selected(id))
            .filter_map(|(_, id)| id.parse().ok())
            .collect()
    }

    fn pick(&mut self, mode: Picker) {
        self.picker = Some(mode);
        self.destination = TextEdit::default();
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

fn apply_picker(s: &mut State) {
    let targets: Vec<_> = s.library.targets.iter().copied().collect();
    if targets.is_empty() { return; }
    let from = editable(s).filter(|_| s.library.picker == Some(Picker::Move));
    transfer(s, &s.library.selected(), from, &targets);
}

fn stage(s: &mut State, restore: bool) {
    let ids = s.library.selected();
    if ids.is_empty() {
        return;
    }
    s.library.clear_selection();
    if s.library.busy {
        return;
    }
    s.library.busy = true;
    s.request(
        move |backend| {
            if restore {
                backend.unqueue_delete(&ids)?;
            } else {
                backend.queue_delete(&ids, "")?;
            }
            backend.state()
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

fn track_title(s: &State, track: &Track, compact: bool) -> El {
    let color = if s.player.id == Some(track.id) {
        ACCENT
    } else if track.pending_delete && s.library.collection != Collection::Pending {
        MUTED
    } else {
        INK
    };
    let name = text(track.name())
        .font(TextStyle::new(if compact { 14.0 } else { 15.0 }, 600.0))
        .color(color)
        .shrink();
    let mut title = row().shrink().gap(8.0).center_y().child(if s.library.mode == Mode::Grid {
        name.wrap().max_lines(2).help(track.name())
    } else {
        name.truncate().help(&track.filename)
    });
    if track.favorite {
        title = title.child(kit::icon("starFill", 14.0, SECONDARY));
    }
    let mut tags = Vec::new();
    if !track.ext.is_empty() && track.ext != "m4a" {
        tags.push(kit::format_badge(&track.ext));
    }
    if track.pending_delete && s.library.collection != Collection::Pending {
        tags.push(kit::icon("trash", 15.0, WARN).help("Marked for deletion"));
    }
    title.children(tags)
}

fn track_play(s: &State, track: &Track, size: f32, compact: bool) -> El {
    let id = track.id;
    let playing = s.player.is_playing(id);
    let icon = if playing { "pause" } else { "play" };
    let art = if compact {
        el().size(size, size)
            .center()
            .radius(6.0)
            .fill(if playing { ACCENT } else { CONTROL })
            .child(kit::icon(icon, 18.0, INK))
    } else {
        let overlay = el()
            .absolute(0.0, 0.0)
            .size(size, size)
            .radius(6.0)
            .center()
            .fill(BG.alpha(0.55))
            .hover_passes_below()
            .group_opacity(if playing { 1.0 } else { 0.0 }, 1.0)
            .child(kit::icon(icon, 18.0, INK));
        el().size(size, size)
            .hover_group()
            .child(kit::cover(s, id, size))
            .child(overlay)
    };
    art.opacity(if track.pending_delete { 0.45 } else { 1.0 })
        .label(format!("{} {}", if playing { "Pause" } else { "Play" }, track.name()))
        .key(format!("play-{id}")).role("button").focusable(true)
        .on_press_tx(move |s: &mut State, tx| {
            let mods = tx.mods();
            if s.library.mode == Mode::Grid && (mods.ctrl || mods.cmd || mods.shift) {
                s.library.select_card(id, mods);
            } else {
                s.player.play_or_toggle(id, s.backend.as_deref());
            }
        }).drag_payload(Item::Track(id))
        .on_payload_drag_start(move |s: &mut State, _, _| s.library.dragging = Some(Item::Track(id)))
        .on_payload_drag_end(|s: &mut State, _, _| s.library.dragging = None)
}

fn track_add(s: &State, track: &Track) -> El {
    let id = track.id;
    let added = set::contains_track(s, id);
    let ready = set::can_switch(s);
    let button = el()
        .size(32.0, 32.0)
        .center()
        .radius(8.0)
        .fill(if s.library.mode == Mode::Grid {
            BG.alpha(0.86)
        } else if added {
            ACCENT.alpha(0.16)
        } else {
            Color::TRANSPARENT
        })
        .child(kit::icon(
            if added { "check" } else { "plus" },
            18.0,
            if added { ACCENT } else { SECONDARY },
        ));
    if added || !ready {
        button.label(if added { "In your set" } else { "Add to set" })
    } else {
        clickable(
            button.hover_fill(RAISED),
            format!("Add {} to the set", track.name()),
            format!("add-to-set-{id}"),
            move |s| set::add_track(s, id),
        )
    }
}

fn analysis_cell(s: &State, id: Id, facts: Option<&TrackFacts>) -> El {
    let badge = |label: String, fg: Color, bg: Color, border: Color| {
        row()
            .h(22.0)
            .px(8.0)
            .center_y()
            .radius(6.0)
            .fill(bg)
            .border(1.0, border)
            .child(
                text(label)
                    .font(TextStyle::new(11.5, 600.0).features("'tnum' 1"))
                    .color(fg),
            )
    };
    if s.analysis_status.active == Some(id) {
        return badge(
            "Analyzing...".into(),
            ACCENT,
            ACCENT.alpha(0.14),
            ACCENT.alpha(0.45),
        );
    }
    let lufs = facts
        .and_then(|f| f.loudness)
        .and_then(|l| l.integrated_lufs);
    let fmt_with_lufs = |name: &str| match lufs {
        Some(db) => format!("{name} · {db:.1}"),
        None => name.to_owned(),
    };
    let headroom_fg = rune::oklch(0.79, 0.14, 232.0);
    let headroom_bg = headroom_fg.alpha(0.14);
    let headroom_border = headroom_fg.alpha(0.45);
    match facts.and_then(|f| f.beat_source.as_ref()) {
        None => clickable(
            badge(
                "Unanalyzed".into(),
                WARN,
                WARN.alpha(0.14),
                WARN.alpha(0.45),
            ),
            "Analyze track with Headroom",
            format!("analyze-track-{id}"),
            move |s| s.enqueue_analysis(&[id]),
        ),
        Some(Source::Rekordbox) => text(fmt_with_lufs("Rekordbox"))
            .font(TextStyle::new(12.0, 500.0).features("'tnum' 1"))
            .color(if lufs.is_some() { SECONDARY } else { MUTED }),
        Some(Source::Model(_)) => badge(
            fmt_with_lufs("Headroom"),
            headroom_fg,
            headroom_bg,
            headroom_border,
        ),
        Some(Source::UserEdit) => badge(
            fmt_with_lufs("Edited"),
            ACCENT,
            ACCENT.alpha(0.14),
            ACCENT.alpha(0.45),
        ),
    }
}

fn table(s: &State, k: &Kit) -> El {
    let mut style = TableStyle::from_kit(k);
    let compact = s.library.mode == Mode::Compact;
    style.row_height = if compact { 40.0 } else { 64.0 };
    style.header_height = 40.0;
    style.cell_pad = 8.0;
    style.header_font = TextStyle::new(12.0, 550.0);
    style.header_text = MUTED;
    style.rule = Color::TRANSPARENT;
    style.selected = ACCENT.alpha(0.16);
    let ordered = matches!(s.library.collection, Collection::Playlist(_));
    let mut table = Table::new(
        |s: &State| &s.library.table,
        |s: &mut State| &mut s.library.table,
        |s: &State| s.library.rows.len(),
        |s: &State, i| Cow::Borrowed(s.library.rows[i].1.as_str()),
    )
    .name("Tracks")
    .style(style)
    .cursor_outline(false)
    .virtual_overscan(0.5, 0.25)
    .scroll_bar_styled(library_scrollbar(k))
    .scroll_wide(true);
    if ordered {
        table = table.column(TableColumn::new("order", "#").width(46.0).align(Align::End).sortable().resizable(false));
    }
    table = table.column(
        TableColumn::new("play", " ")
            .width(if compact { 48.0 } else { 64.0 })
            .resizable(false),
    )
    .column(
        TableColumn::new("track", " ")
            .flex(1.0)
            .min(136.0)
            .resizable(false),
    );
    if !compact && s.library.collection != Collection::Pending {
        table = table.column(
            TableColumn::new("shape", "Shape")
                .width(148.0)
                .resizable(false),
        );
    }
    if !matches!(s.library.collection, Collection::Playlist(_) | Collection::Unfiled) {
        table = table.column(
            TableColumn::new("playlists", "Playlists")
                .flex(0.35)
                .min(104.0)
                .resizable(false),
        );
    }
    let metric = s
        .library
        .table
        .sort()
        .map_or("duration", |(column, _)| match column {
            "bitrate" => "bitrate",
            "size" => "size",
            _ => "duration",
        });
    table
        .column(
            TableColumn::new(
                metric,
                match metric {
                    "bitrate" => "Quality",
                    "size" => "Size",
                    _ => "Length",
                },
            )
            .width(72.0)
            .align(Align::End)
            .sortable()
            .resizable(false),
        )
        .column(
            TableColumn::new("energy", "Energy")
                .width(if compact { 82.0 } else { 96.0 })
                .align(Align::Center)
                .sortable()
                .resizable(false),
        )
        .column(
            TableColumn::new("key", "Key")
                .width(64.0)
                .align(Align::Center)
                .sortable()
                .resizable(false),
        )
        .column(
            TableColumn::new("bpm", "BPM")
                .width(68.0)
                .align(Align::End)
                .sortable()
                .resizable(false),
        )
        .column(
            TableColumn::new("analysis", "Analysis")
                .width(126.0)
                .align(Align::End)
                .sortable()
                .resizable(false),
        )
        .column(TableColumn::new("add", " ").width(48.0).resizable(false))
        .cell(move |s: &State, i, column| {
            let track = track_at(s, i);
            let facts = s.facts.get(&track.id);
            match column {
                "order" => {
                    let Collection::Playlist(id) = s.library.collection else { return Cell::text("") };
                    let number = s.data.as_ref().and_then(|d| d.playlists.iter().find(|p| p.id == id))
                        .and_then(|p| p.track_ids.iter().position(|t| *t == track.id))
                        .map_or_else(String::new, |n| (n + 1).to_string());
                    Cell::el(text(number).font(TextStyle::new(12.0, 550.0).features("'tnum' 1")).color(MUTED))
                }
                "play" => Cell::el(track_play(
                    s,
                    track,
                    if compact { 28.0 } else { 48.0 },
                    compact,
                )),
                "track" => {
                    let title = track_title(s, track, compact);
                    let artist = track.artist.as_deref().map(|artist| {
                        text(artist)
                            .font(TextStyle::new(13.0, 500.0))
                            .color(MUTED)
                            .min_w(0.0)
                            .truncate()
                    });
                    if compact {
                        Cell::el(
                            row()
                                .grow(1.0).min_w(0.0)
                                .center_y()
                                .gap(12.0)
                                .child(title)
                                .children(artist),
                        )
                    } else {
                        Cell::el(col().grow(1.0).min_w(0.0).gap(2.0).child(title).children(artist))
                    }
                }
                "shape" => match s.overviews.get(&track.id).cloned() {
                    Some(rgb) => Cell::el(
                        el().w_full()
                            .h(26.0)
                            .radius(3.0)
                            .clip_rounded(3.0)
                            .child(kit::waveform_canvas(rgb, None, false).w_full().h_full()),
                    ),
                    None => Cell::el(
                        el().w_full()
                            .h(2.0)
                            .radius(2.0)
                            .fill(CONTROL),
                    ),
                },
                "playlists" => {
                    let label = playlist_text(track, &s.library.playlist_names);
                    Cell::text(if label.is_empty() {
                        "—".into()
                    } else {
                        label
                    })
                    .muted()
                }
                "duration" => Cell::el(
                    text(player::time(track.duration.unwrap_or(0.0)))
                        .font(TextStyle::new(14.0, 500.0))
                        .color(SECONDARY),
                ),
                "bitrate" => {
                    Cell::text(track.bitrate.map_or("—".into(), |v| format!("{v}k"))).muted()
                }
                "size" => Cell::text(track.size.map_or("—".into(), |v| {
                    if v >= 1 << 20 {
                        format!("{:.0} MB", v as f64 / 1048576.0)
                    } else {
                        format!("{:.0} KB", v as f64 / 1024.0)
                    }
                }))
                .muted(),
                "energy" => Cell::el(kit::energy_meter(
                    facts.and_then(|f| f.energy_1_10),
                    compact,
                )),
                "key" => {
                    let mut badge = kit::key_badge(facts.and_then(|f| f.key.as_deref()), compact);
                    if let Some(f) = facts {
                        let mut tip = Vec::new();
                        if let Some(sec) = &f.second_camelot {
                            tip.push(format!("Alt key: {sec}"));
                        }
                        if let Some(cents) = f.a4_cents.filter(|&c| c.abs() >= 10) {
                            tip.push(format!("Tuning: {cents:+}¢"));
                        }
                        if !tip.is_empty() {
                            badge = badge.help(tip.join(" · "));
                        }
                    }
                    Cell::el(badge)
                }
                "bpm" => Cell::el(
                    text(keys::bpm(facts.and_then(|f| f.bpm)))
                        .font(TextStyle::new(14.0, 550.0))
                        .color(INK),
                ),
                "analysis" => Cell::el(analysis_cell(s, track.id, facts)),
                _ => Cell::el(track_add(s, track)),
            }
        })
        .row(|s, i, row| {
            let track = track_at(s, i);
            draggable(s, row, Item::Track(track.id), track.name())
        })
        .on_select(|s, _, _| s.library.grid_selection.clear())
        .on_sort(|s: &mut State, column, _, _| {
            if column == "order" { s.library.table.set_sort("order", SortDir::Ascending); }
            s.refresh_rows();
        })
        .on_open(|s: &mut State, id, _| {
            if let Ok(id) = id.parse() {
                s.player.play(id, s.backend.as_deref());
            }
        })
        .build(s, k)
        .child(
            el().pin(Some(0.0), Some(39.0), Some(0.0), None)
                .h(1.0)
                .fill(LINE)
                .a11y_hidden(),
        )
        .child(
            row()
                .absolute((if compact { 48.0 } else { 64.0 }) + if ordered { 46.0 } else { 0.0 }, 0.0)
                .h(40.0)
                .px(8.0)
                .gap(16.0)
                .center_y()
                .children(
                    [("title", "Title"), ("artist", "Artist")].map(|(key, label)| {
                        let active = s
                            .library
                            .table
                            .sort()
                            .is_some_and(|(column, _)| column == key);
                        clickable(
                            row()
                                .center_y()
                                .gap(4.0)
                                .child(
                                    text(label)
                                        .font(TextStyle::new(
                                            12.0,
                                            if active { 700.0 } else { 550.0 },
                                        ))
                                        .color(if active { INK } else { MUTED }),
                                )
                                .children(active.then(|| {
                                    kit::icon("chevronDown", 14.0, INK).rotate(
                                        if s.library.table.sort() == Some((key, SortDir::Ascending))
                                        {
                                            std::f32::consts::PI
                                        } else {
                                            0.0
                                        },
                                    )
                                })),
                            label,
                            format!("sort-column-{key}"),
                            move |s| {
                                let dir =
                                    if s.library.table.sort() == Some((key, SortDir::Ascending)) {
                                        SortDir::Descending
                                    } else {
                                        SortDir::Ascending
                                    };
                                s.library.table.set_sort(key, dir);
                                s.refresh_rows();
                            },
                        )
                    }),
                ),
        )
        .grow(1.0)
        .min_h(0.0)
}

fn grid(s: &State) -> El {
    let columns = (s.library.grid_width / 192.0).floor().max(1.0) as usize;
    let width = (s.library.grid_width / columns as f32 - 16.0).floor().clamp(142.0, 226.0);
    let cover = width - 20.0;
    let rows = s.library.rows.len().div_ceil(columns);
    col()
        .key("track-grid")
        .min_h(0.0)
        .scroll(ScrollSpec::default())
        .on_layout(|s: &mut State, [_, _, width, _]| s.library.grid_width = width)
        .child(
            col()
                .key("grid-rows")
                .growth(GrowthSpec::default())
                .virtual_overscan(0.5, 0.25)
                .virtual_rows(
                    rows,
                    cover + 134.0,
                    move |_: &State, i| format!("grid-row-{columns}-{i}").into(),
                    move |s: &State, index| {
                        let mut items = row().gap(16.0).padding(8.0);
                        for i in index * columns..((index + 1) * columns).min(s.library.rows.len())
                        {
                            let track = track_at(s, i);
                            let id = track.id;
                            let facts = s.facts.get(&id);
                            let artist = track.artist.as_deref().unwrap_or("");
                            let card = col().w(width).padding(10.0).gap(10.0).radius(10.0)
                                .child(track_play(s, track, cover, false))
                                .child(track_add(s, track).absolute(width - 50.0, 18.0))
                                .child(col().h(58.0).gap(3.0)
                                    .child(track_title(s, track, false))
                                    .child(text(artist).font(TextStyle::new(13.0, 500.0))
                                        .color(SECONDARY).truncate().help(artist)))
                                .child(row().center_y().gap(10.0)
                                    .child(kit::key_badge(facts.and_then(|f| f.key.as_deref()), true))
                                    .child(text(keys::bpm(facts.and_then(|f| f.bpm)))
                                        .font(TextStyle::new(13.0, 600.0)).color(INK))
                                    .child(el().grow(1.0))
                                    .child(text(player::time(track.duration.unwrap_or(0.0)))
                                        .font(TextStyle::new(13.0, 500.0).features("'tnum' 1")).color(SECONDARY)))
                                .key(format!("grid-track-{id}")).label(track.name()).role("button").focusable(true)
                                .on_press_tx(move |s: &mut State, tx| s.library.select_card(id, tx.mods()));
                            items = items.child(draggable(s, card, Item::Track(id), track.name()));
                        }
                        items
                    },
                ),
        )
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
    let active = s.library.collection == dest;
    let color = if active {
        ACCENT
    } else {
        match dest {
            Collection::Pending => rune::oklch(0.78, 0.15, 10.0),
            _ => MUTED,
        }
    };
    let hint = s.library.drop_mark.and_then(|(item, mark)| match item {
        Item::Playlist(id) if dest == Collection::Playlist(id) => match mark {
            Mark::Move => Some("Move"),
            Mark::Copy => Some("Copy"),
            _ => None,
        },
        _ => None,
    });
    k.interactive(clickable(
        row()
            .h(36.0)
            .pl(10.0)
            .pr(8.0)
            .gap(10.0)
            .center_y()
            .radius(8.0)
            .fill(if active { CONTROL } else { Color::TRANSPARENT })
            .child(kit::icon(icon, 16.0, if active { ACCENT } else { MUTED }))
            .child(
                text(label)
                    .font(TextStyle::new(14.0, if active { 650.0 } else { 500.0 }))
                    .color(if active { INK } else { SECONDARY })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .children((hint.is_some() || count > 0 || dest == Collection::All).then(|| {
                text(hint.map_or_else(|| count.to_string(), str::to_owned))
                    .font(TextStyle::new(12.0, 600.0).features("'tnum' 1"))
                    .color(if hint.is_some() { ACCENT } else { color })
            })),
        label,
        key,
        move |s| {
            s.library.collection = dest;
            s.library.rename = None;
            if matches!(dest, Collection::Playlist(_)) {
                s.library.table.set_sort("order", SortDir::Ascending);
            } else if s.library.table.sort().is_some_and(|(k, _)| k == "order") {
                s.library.table.set_sort("artist", SortDir::Ascending);
            }
            s.library.picker = None;
            s.library.clear_selection();
            s.refresh_rows();
        },
    ))
}

fn library_scrollbar(k: &Kit) -> ScrollBarStyle {
    ScrollBarStyle::from_kit(k)
        .always_visible()
        .webkit_parts(12.0, 3.0, 0.0)
        .thumb(rune::oklch(0.415, 0.004, 100.0))
}

fn playlist_search(s: &State, k: &Kit, data: &LibraryState, picking: bool) -> El {
    let field = if picking { &s.library.destination } else { &s.library.playlist_query };
    let name = field.text.trim().to_owned();
    let mut search = col().gap(6.0).child(row().gap(4.0).center_y().child(
        TextInput::new(field).label("Find or create a playlist").placeholder("Find or create playlist")
            .width(None).height(32.0).read_only(s.library.busy)
            .on_edit(move |s: &mut State| if picking { &mut s.library.destination } else { &mut s.library.playlist_query })
            .build(k).grow(1.0).min_w(0.0).key(if picking { "destination-search" } else { "playlist-search" }),
    ).children((!field.text.is_empty()).then(|| clickable(
        el().size(24.0,24.0).center().child(kit::icon("x",14.0,SECONDARY)),
        "Clear search", if picking { "clear-destination" } else { "clear-playlist-search" }, move |s| {
            if picking { s.library.destination = TextEdit::default(); }
            else { s.library.playlist_query = TextEdit::default(); }
        },
    ))));
    if !name.is_empty() && !data.playlists.iter().any(|p| p.name.eq_ignore_ascii_case(&name)) {
        search = search.child(clickable(
            row().center_y().h(30.0).gap(6.0).px(6.0).radius(6.0).hover_fill(CONTROL)
                .child(kit::icon("plus", 14.0, ACCENT))
                .child(text(format!("Create “{name}”")).font(k.ty.text_small).color(INK).truncate()),
            "Create playlist", if picking { "create-destination" } else { "create-playlist" },
            move |s| {
                if s.library.busy { return; }
                s.library.busy = true;
                let name = name.clone();
                s.request(move |db| Ok((db.create_playlist(&name)?, db.state()?)), move |s, result| {
                    s.library.busy = false;
                    match result {
                        Ok((id, data)) => {
                            if picking {
                                s.library.targets.insert(id);
                            } else {
                                s.library.collection = Collection::Playlist(id);
                                s.library.rename = None;
                                s.library.table.set_sort("order", SortDir::Ascending);
                                s.library.picker = None;
                                s.library.clear_selection();
                                s.library.search = TextEdit::default();
                                s.library.filters = Filters::default();
                            }
                            s.install(data);
                        }
                        Err(err) => s.notice = Some(err),
                    }
                });
            },
        ));
    }
    search
}

fn rail(s: &State, k: &Kit, data: &LibraryState) -> El {
    let n = &data.counts;
    let group = |label| {
        row()
            .px(10.0)
            .h(32.0)
            .center_y()
            .child(text(label).font(TextStyle::new(12.0, 600.0)).color(MUTED))
    };
    let mut nav = col()
        .pl(10.0)
        .pr(22.0)
        .pt(12.0)
        .pb(24.0)
        .gap(2.0);
    for (dest, key, icon, title, count) in [
        (
            Collection::All,
            "all-tracks",
            "library",
            "All tracks",
            n.tracks,
        ),
        (
            Collection::Favourites,
            "favourites",
            "star",
            "Favourites",
            n.favorites,
        ),
        (
            Collection::Unfiled,
            "unfiled",
            "folder",
            "No playlist",
            n.unfiled,
        ),
        (
            Collection::Pending,
            "pending-deletes",
            "trash",
            "Files to delete",
            n.pending_deletes,
        ),
    ] {
        if dest == Collection::Pending && count == 0 { continue; }
        let item = rail_item(s, k, dest, key, icon, title, count);
        nav = nav.child(match dest {
            Collection::Unfiled => item.help("Tracks outside your playlists. Smart lists and play history don’t count."),
            Collection::Pending => item.help("Files marked for deletion are still on disk."),
            _ => item,
        });
    }
    let query = s.library.playlist_query.text.trim().to_lowercase();
    nav = nav.child(group("Playlists").mt(12.0))
        .child(playlist_search(s, k, data, false).mb(6.0));
    for p in data
        .playlists
        .iter()
        .filter(|p| p.kind == PlaylistKind::Playlist && p.name.to_lowercase().contains(&query))
    {
        let item = rail_item(
            s,
            k,
            Collection::Playlist(p.id),
            format!("playlist-{}", p.id),
            if p.is_manual { "star" } else { "playlist" },
            &p.name,
            p.count,
        ).help("Drop tracks to copy. Hold Shift to move from another playlist.");
        nav = nav.child(draggable(s, item, Item::Playlist(p.id), &p.name));
    }
    let smarts: Vec<_> = data
        .playlists
        .iter()
        .filter(|p| p.kind == PlaylistKind::Smart && p.name.to_lowercase().contains(&query))
        .collect();
    if !smarts.is_empty() {
        nav = nav.child(group("Smart lists").mt(18.0));
        for p in smarts {
            nav = nav.child(rail_item(
                s,
                k,
                Collection::Playlist(p.id),
                format!("playlist-{}", p.id),
                "smart",
                &p.name,
                p.count,
            ));
        }
    }
    let histories: Vec<_> = data
        .playlists
        .iter()
        .filter(|p| p.kind == PlaylistKind::History && p.count > 0 && p.name.to_lowercase().contains(&query))
        .collect();
    if !histories.is_empty() {
        nav = nav.child(group("History").mt(18.0));
        for p in histories {
            nav = nav.child(rail_item(
                s,
                k,
                Collection::Playlist(p.id),
                format!("playlist-{}", p.id),
                "history",
                &p.name,
                p.count,
            ));
        }
    }
    col()
        .key("playlist-sidebar")
        .min_h(0.0)
        .fill(SURFACE.alpha(0.54))
        .border_sides([0.0, 1.0, 0.0, 0.0], LINE)
        .scroll(ScrollSpec::default())
        .child(nav)
        .scroll_bar_styled(library_scrollbar(k))
}

fn picker(s: &State, k: &Kit, data: &LibraryState, mode: Picker) -> El {
    let query = s.library.destination.text.trim().to_lowercase();
    let selected: HashSet<_> = s.library.selected().into_iter().collect();
    let tracks: Vec<_> = data.tracks.iter().filter(|t| selected.contains(&t.id)).collect();
    let mut items = col().gap(2.0);
    let mut destinations: Vec<_> = data.playlists.iter().filter(|p| p.kind == PlaylistKind::Playlist).collect();
    destinations.sort_by_key(|p| std::cmp::Reverse(p.last_added));
    for p in destinations {
        let id = p.id;
        let checked = s.library.targets.contains(&id);
        if s.library.collection == Collection::Playlist(id) || (!checked && !p.name.to_lowercase().contains(&query)) {
            continue;
        }
        let have = tracks.iter().filter(|t| t.playlists.contains(&id)).count();
        let detail = if have == 0 && p.count == 1 { "1 track".into() }
            else if have == 0 { format!("{} tracks", p.count) }
            else if have == tracks.len() { "Already in playlist".into() }
            else { format!("{have} of {} already in playlist", tracks.len()) };
        items = items.child(clickable(
            row().center_y().h(32.0).px(8.0).gap(10.0).radius(6.0)
                .fill(if checked { ACCENT.alpha(0.12) } else { Color::TRANSPARENT }).hover_fill(CONTROL)
                .child(el().size(16.0,16.0).center().radius(4.0).border(1.0, if checked { ACCENT } else { MUTED })
                    .children(checked.then(|| kit::icon("check", 14.0, ACCENT))))
                .child(text(&p.name).grow(1.0).truncate().color(INK))
                .child(text(detail).font(k.ty.text_small).color(SECONDARY)),
            &p.name, format!("target-{id}"), move |s| {
                if !s.library.targets.remove(&id) { s.library.targets.insert(id); }
            },
        ));
    }
    let action = match mode {
        Picker::Add => "Add",
        Picker::Copy => "Copy",
        Picker::Move => "Move",
    };
    let label = match s.library.targets.len() {
        0 => action.into(),
        1 => format!("{action} to 1 playlist"),
        n => format!("{action} to {n} playlists"),
    };
    col()
        .key("playlist-picker")
        .mx(24.0).mb(12.0).radius(8.0)
        .fill(RAISED)
        .padding(12.0)
        .gap(8.0)
        .child(playlist_search(s, k, data, true))
        .child(col().max_h(152.0).scroll(ScrollSpec::default()).child(items))
        .child(
            row()
                .gap(12.0)
                .child(button("Cancel", "cancel-picker", k, |s| {
                    s.library.picker = None
                }).h(32.0).px(14.0))
                .child(button(label, "apply-playlist-picker", k, apply_picker)
                    .h(32.0).px(14.0)
                    .disabled(s.library.targets.is_empty() || s.library.busy)),
        )
}

fn toolbar(s: &State, k: &Kit, data: &LibraryState, selected: Vec<Id>, layer: &mut Vec<El>) -> El {
    let mut tools = row()
        .key("library-tools-row")
        .min_h(36.0)
        .flex_wrap()
        .center_y()
        .gap(8.0);
    let mut filters = None;
    if selected.is_empty() {
        let search = TextInput::new(&s.library.search)
            .placeholder("Search")
            .label("Search title, artist or folder")
            .height(36.0)
            .width(None)
            .text_style(TextStyle::new(14.0, 500.0))
            .plain()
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
            .key("library-search")
            .grow(1.0)
            .min_w(0.0);
        tools = tools.child(
            row()
                .grow(1.0)
                .min_w(150.0)
                .h(36.0)
                .center_y()
                .gap(8.0)
                .px(12.0)
                .radius(8.0)
                .fill(RAISED)
                .border(1.0, LINE)
                .child(kit::icon("search", 16.0, MUTED))
                .child(search)
                .child(
                    el().size(18.0, 18.0)
                        .center()
                        .radius(4.0)
                        .fill(CONTROL)
                        .child(text("/").font(TextStyle::new(11.0, 500.0)).color(MUTED)),
                ),
        );
        let headroom_count = data
            .tracks
            .iter()
            .filter(|t| {
                s.facts
                    .get(&t.id)
                    .and_then(|f| f.beat_source.as_ref())
                    .is_some_and(|src| matches!(src, Source::Model(_) | Source::UserEdit))
            })
            .count();
        let unanalyzed_count = data
            .tracks
            .iter()
            .filter(|t| {
                s.facts
                    .get(&t.id)
                    .is_none_or(|f| f.beat_source.is_none())
            })
            .count();
        let no_loudness_count = data
            .tracks
            .iter()
            .filter(|t| {
                s.facts.get(&t.id).is_some_and(|f| {
                    f.beat_source.is_some()
                        && f.loudness.and_then(|l| l.integrated_lufs).is_none()
                })
            })
            .count();
        let f = &s.library.filters;
        let mut pills = row().gap(6.0).center_y().flex_wrap();
        let mut pill_specs: Vec<(&str, &str, usize, bool, fn(&mut Filters))> = vec![
            (
                "Duplicates",
                "filter-duplicates",
                data.counts.duplicates,
                f.duplicates,
                |f| f.duplicates = !f.duplicates,
            ),
            ("2+ playlists", "filter-shared", 0, f.shared, |f| {
                f.shared = !f.shared
            }),
        ];
        if data.counts.pending_deletes > 0 || f.staged {
            pill_specs.push(("Files to delete", "filter-deleting", data.counts.pending_deletes,
                f.staged, |f| f.staged = !f.staged));
        }
        if headroom_count > 0 || f.headroom {
            pill_specs.push((
                "Headroom",
                "filter-headroom",
                headroom_count,
                f.headroom,
                |f| f.headroom = !f.headroom,
            ));
        }
        if unanalyzed_count > 0 || f.unanalyzed {
            pill_specs.push((
                "Unanalyzed",
                "filter-unanalyzed",
                unanalyzed_count,
                f.unanalyzed,
                |f| f.unanalyzed = !f.unanalyzed,
            ));
        }
        if no_loudness_count > 0 || f.no_loudness {
            pill_specs.push((
                "Missing loudness",
                "filter-no-loudness",
                no_loudness_count,
                f.no_loudness,
                |f| f.no_loudness = !f.no_loudness,
            ));
        }
        for (label, key, count, active, toggle) in pill_specs {
            let fill = if active {
                ACCENT.alpha(0.16)
            } else {
                Color::TRANSPARENT
            };
            let fg = if active { ACCENT } else { SECONDARY };
            pills = pills.child(clickable(
                row()
                    .h(30.0)
                    .px(10.0)
                    .gap(5.0)
                    .center_y()
                    .radius(100.0)
                    .fill(fill)
                    .border(
                        1.0,
                        if active {
                            ACCENT.alpha(0.6)
                        } else {
                            Color::WHITE.alpha(0.15)
                        },
                    )
                    .child(text(label).font(TextStyle::new(13.0, 550.0)).color(fg))
                    .children((count > 0).then(|| {
                        text(count.to_string())
                            .font(TextStyle::new(13.0, 550.0))
                            .color(if active { ACCENT } else { MUTED })
                    })),
                label,
                key,
                move |s| {
                    toggle(&mut s.library.filters);
                    s.refresh_rows();
                },
            ));
        }
        let mut non_m4a = 0usize;
        let mut all_webm = true;
        for (i, _) in &s.library.rows {
            let ext = data.tracks[*i].ext.as_str();
            if ext != "m4a" {
                non_m4a += 1;
                if ext != "webm" {
                    all_webm = false;
                }
            }
        }
        if non_m4a > 0 {
            let label = if all_webm {
                format!("{non_m4a} webm")
            } else {
                format!("{non_m4a} non-M4A")
            };
            pills = pills.child(clickable(
                kit::chip(&label, kit::Tone::Warn),
                "Open duplicates",
                "filter-webm",
                |s| {
                    s.modal = Some(modals::Tool::Duplicates);
                    modals::on_open(s, modals::Tool::Duplicates);
                },
            ));
        }
        let options = SORTS.map(|(_, label, _)| label);
        let options = if matches!(s.library.collection, Collection::Playlist(_)) { &options[..] } else { &options[1..] };
        let (column, dir) = s
            .library
            .table
            .sort()
            .unwrap_or(("artist", SortDir::Ascending));
        let sort = SORTS
            .iter()
            .find(|(key, _, _)| *key == column)
            .map_or(options[0], |(_, label, _)| *label);
        let quality = match f.quality {
            None => QUALITY[0],
            Some(true) => QUALITY[1],
            Some(false) => QUALITY[2],
        };
        let active = f.duplicates
            || f.shared
            || f.staged
            || f.headroom
            || f.unanalyzed
            || f.no_loudness
            || f.quality.is_some()
            || !f.vibes.is_empty();
        if s.library.filters_open {
            let mut vibe_row = row().gap(5.0).center_y().flex_wrap();
            vibe_row = vibe_row.child(
                text("Vibes")
                    .font(TextStyle::new(12.0, 600.0))
                    .color(MUTED)
                    .mr(4.0),
            );
            for &chip_label in &VIBE_CHIPS {
                let on = f.vibes.contains(chip_label);
                vibe_row = vibe_row.child(clickable(
                    el().h(26.0)
                        .px(9.0)
                        .center()
                        .radius(100.0)
                        .fill(if on { ACCENT.alpha(0.18) } else { RAISED })
                        .border(
                            1.0,
                            if on {
                                ACCENT.alpha(0.65)
                            } else {
                                Color::WHITE.alpha(0.12)
                            },
                        )
                        .child(
                            text(chip_label)
                                .font(TextStyle::new(12.0, 550.0))
                                .color(if on { ACCENT } else { SECONDARY }),
                        ),
                    format!("Filter by {chip_label} vibe"),
                    format!("filter-vibe-{chip_label}"),
                    move |s| {
                        if !s.library.filters.vibes.remove(chip_label) {
                            s.library.filters.vibes.insert(chip_label);
                        }
                        s.refresh_rows();
                    },
                ));
            }
            let top_filters = pills.child(
                Select::new("filter-quality", &QUALITY)
                    .current(Some(quality))
                    .label("Quality")
                    .appearance(SelectAppearance::Field)
                    .width(126.0)
                    .open(s.library.quality_open)
                    .step_closed(true)
                    .on_toggle(|s: &mut State| s.library.quality_open = !s.library.quality_open)
                    .on_close(|s: &mut State| s.library.quality_open = false)
                    .on_choose(|s: &mut State, label, _| {
                        s.library.filters.quality = match label {
                            "Lossless only" => Some(true),
                            "Compressed only" => Some(false),
                            _ => None,
                        };
                        s.library.quality_open = false;
                        s.refresh_rows();
                    })
                    .build(k, layer)
                    .h(30.0)
                    .fill(RAISED)
                    .border(1.0, LINE),
            );
            filters = Some(col().gap(8.0).child(top_filters).child(vibe_row));
        }
        tools = tools
            .child(clickable(
                row().h(36.0).px(12.0).gap(8.0).center_y().radius(8.0)
                    .fill(if active { ACCENT.alpha(0.16) } else { RAISED })
                    .hover_fill(CONTROL)
                    .child(text("Filters").font(TextStyle::new(13.0, 550.0)).color(if active { ACCENT } else { INK }))
                    .child(kit::icon(if s.library.filters_open { "collapse" } else { "chevronRight" }, 14.0, SECONDARY)),
                "Show or hide filters",
                "library-filters",
                |s| {
                    s.library.filters_open = !s.library.filters_open;
                    s.library.quality_open = false;
                },
            ))
            .children(
                active.then(|| {
                    clickable(
                        row()
                            .h(30.0)
                            .gap(5.0)
                            .center_y()
                            .child(kit::icon("x", 14.0, MUTED))
                            .child(text("Clear").font(TextStyle::new(13.0, 550.0)).color(MUTED)),
                        "Clear filters",
                        "clear-library-filters",
                        |s| {
                            s.library.filters = Filters::default();
                            s.refresh_rows();
                        },
                    )
                }),
            )
            .child(
                Select::new("library-sort", options)
                    .current(Some(sort))
                    .label("Sort by")
                    .appearance(SelectAppearance::Field)
                    .width(136.0)
                    .open(s.library.sort_open)
                    .step_closed(true)
                    .on_toggle(|s: &mut State| s.library.sort_open = !s.library.sort_open)
                    .on_close(|s: &mut State| s.library.sort_open = false)
                    .on_choose(|s: &mut State, label, _| {
                        if let Some(&(key, _, dir)) =
                            SORTS.iter().find(|(_, option, _)| *option == label)
                        {
                            s.library.table.set_sort(key, dir);
                            s.refresh_rows();
                        }
                        s.library.sort_open = false;
                    })
                    .build(k, layer)
                    .h(36.0)
                    .fill(RAISED)
                    .border(1.0, LINE),
            )
            .children((column != "order").then(|| clickable(
                el().size(28.0, 28.0)
                    .center()
                    .child(kit::icon("chevronDown", 16.0, MUTED).rotate(
                        if dir == SortDir::Ascending {
                            std::f32::consts::PI
                        } else {
                            0.0
                        },
                    )),
                if dir == SortDir::Ascending {
                    "Ascending — switch to descending"
                } else {
                    "Descending — switch to ascending"
                },
                "flip-library-sort",
                |s| {
                    let (column, dir) = s
                        .library
                        .table
                        .sort()
                        .unwrap_or(("artist", SortDir::Ascending));
                    s.library.table.set_sort(
                        column.to_owned(),
                        if dir == SortDir::Ascending {
                            SortDir::Descending
                        } else {
                            SortDir::Ascending
                        },
                    );
                    s.refresh_rows();
                },
            )));
    } else {
        let ready = set::can_switch(s);
        let added = ready && selected.iter().all(|&id| set::contains_track(s, id));
        tools = tools.gap(12.0)
            .child(row().center_y().gap(2.0).mr(6.0)
                .child(text(format!("{} selected", selected.len())).color(SECONDARY))
                .child(clickable(el().size(30.0, 34.0).center().radius(6.0).hover_fill(CONTROL)
                    .help("Clear selection (Esc)").child(kit::icon("x", 15.0, SECONDARY)),
                    "Clear selection", "clear-selection", |s| {
                        s.library.picker = None;
                        s.library.clear_selection()
                    })))
            .children((s.library.collection == Collection::Pending).then(|| {
                button("Keep files", "keep-files", k, |s| stage(s, true)).h(34.0).px(14.0)
                    .help("Remove the selected files from the deletion list")
            }))
            .child(button(if added { "In set" } else { "Add to set" }, "set-selected", k,
                |s| set::add_tracks(s, s.library.selected()))
                .size(96.0, 34.0).fill(if added { RAISED } else { ACCENT.alpha(0.19) })
                .disabled(!ready || added))
            .child(button("Queue in player", "queue-selected", k, |s| s.player.enqueue(&s.library.selected()))
                .h(34.0).px(14.0).mr(8.0));
        if editable(s).is_some() {
            tools = tools
                .child(button("Copy to…", "copy-to-playlist", k, |s| s.library.pick(Picker::Copy))
                    .h(34.0).px(14.0))
                .child(button("Move to…", "move-to-playlist", k, |s| s.library.pick(Picker::Move))
                    .h(34.0).px(14.0));
        } else {
            tools = tools.child(button("Add to playlist…", "add-to-playlist", k, |s| {
                s.library.pick(Picker::Add)
            }).h(34.0).px(14.0));
        }
        tools = tools.child(organize::actions(s, k, layer, &selected));
    }
    if s.library.busy {
        tools = tools.child(text("Saving…").color(MUTED));
    } else if !s.library.undo.is_empty() {
        tools = tools.child(button("Undo", "undo-membership", k, undo).h(34.0).px(14.0));
    }
    col().px(24.0).pb(12.0).gap(12.0).child(tools).children(filters)
}

pub fn view(s: &State, k: &Kit, layer: &mut Vec<El>, width: f32) -> El {
    let data = s.data.as_ref().expect("library loaded");
    let (title, total) = match s.library.collection {
        Collection::All => ("All tracks", data.counts.tracks),
        Collection::Favourites => ("Favourites", data.counts.favorites),
        Collection::Unfiled => ("Not in a playlist", data.counts.unfiled),
        Collection::Pending => ("Files to delete", data.counts.pending_deletes),
        Collection::Playlist(id) => data
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map_or(("Playlist", 0), |p| (p.name.as_str(), p.count)),
    };
    let shown = s.library.rows.len();
    let seconds = s
        .library
        .rows
        .iter()
        .filter_map(|(i, _)| data.tracks[*i].duration)
        .sum::<f64>();
    let count = if shown == 1 && total == 1 {
        "1 track".into()
    } else if shown == total {
        format!("{total} tracks")
    } else {
        format!("{shown} of {total} tracks")
    };
    let meta = if seconds > 0.0 {
        format!("{count} · {}", crate::duration(seconds))
    } else {
        count
    };
    let mut modes = row()
        .h(36.0)
        .padding(3.0)
        .gap(2.0)
        .center_y()
        .radius(8.0)
        .fill(RAISED);
    for (mode, label, icon) in [
        (Mode::Compact, "Compact", "list"),
        (Mode::List, "List", "rows"),
        (Mode::Grid, "Grid", "grid"),
    ] {
        let active = s.library.mode == mode;
        let fg = if active { INK } else { SECONDARY };
        modes = modes.child(clickable(
            row()
                .h(30.0)
                .w(36.0)
                .center()
                .help(label)
                .radius(6.0)
                .fill(if active { CONTROL } else { Color::TRANSPARENT })
                .border(if active { 1.0 } else { 0.0 }, Color::WHITE.alpha(0.15))
                .child(kit::icon(icon, 16.0, fg)),
            label,
            format!("library-mode-{label}"),
            move |s| s.library.mode = mode,
        ));
    }
    let progress = if s.analysis_status.pending > 0 {
        let label = if s.analysis_status.loudness_only {
            format!("Measuring loudness · {} left", s.analysis_status.pending)
        } else {
            format!("Analyzing · {} left", s.analysis_status.pending)
        };
        Some(
            row()
                .center_y()
                .gap(6.0)
                .child(kit::chip(&label, kit::Tone::Accent))
                .child(button("Stop", "stop-analysis", k, |s| s.cancel_analysis())),
        )
    } else {
        None
    };
    let name = if let Some(field) = &s.library.rename && editable(s).is_some() {
        row().center_y().gap(6.0).grow(1.0).min_w(0.0)
            .child(TextInput::new(field).label("Playlist name").width(None).height(32.0)
                .on_edit(|s: &mut State| s.library.rename.as_mut().unwrap())
                .on_submit(|s, _| organize::rename(s)).build(k).key("playlist-name").grow(1.0).min_w(0.0))
            .child(button("Save", "save-playlist-name", k, organize::rename)
                .disabled(s.library.busy || field.text.trim().is_empty()))
            .child(button("Cancel", "cancel-playlist-name", k, |s| s.library.rename = None))
    } else {
        row().center_y().gap(8.0).shrink()
            .child(text(title).font(TextStyle::new(24.0, 650.0)).color(INK).shrink().help(title).truncate())
            .children(editable(s).map(|_| {
                let title = title.to_owned();
                el().size(26.0, 28.0).radius(5.0).center().hover_fill(CONTROL)
                    .key("rename-playlist").label("Rename playlist").help("Rename playlist").role("button").focusable(true)
                    .child(kit::icon("edit", 15.0, SECONDARY))
                    .on_press_tx(move |s: &mut State, tx| {
                        let mut field = TextEdit::new(&title);
                        field.anchor = 0;
                        s.library.rename = Some(field);
                        tx.focus_when_shown("playlist-name", true);
                    })
            }))
            .child(text(meta).font(TextStyle::new(14.0, 500.0)).color(MUTED))
    };
    let mut main = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .child(
            row()
                .px(24.0)
                .h(72.0)
                .center_y()
                .gap(12.0)
                .child(name)
                .child(el().grow(1.0))
                .children(progress)
                .children(match s.library.collection {
                    Collection::Playlist(id) if total > 0 => Some(
                        button("Browse in Practice", "playlist-decks", k, move |s| {
                            crate::views::practise::open_playlist(s, id);
                        }).h(32.0).help("Show this playlist below the decks. Loaded tracks stay in place.")
                    ),
                    _ => None,
                })
                .child(modes),
        )
        .children((s.library.collection == Collection::Pending && total > 0).then(|| {
            text("These files are still on disk. Applying changes moves them to the Recycle Bin.")
                .font(k.ty.text_small).color(SECONDARY).px(24.0).pb(12.0).wrap()
        }))
        .child(toolbar(s, k, data, s.library.selected(), layer));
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
    } else if s.library.mode == Mode::Grid {
        grid(s)
    } else {
        table(s, k)
    };
    row()
        .key("library")
        .min_h(0.0)
        .child(rail(s, k, data).w(if width < 1140.0 { 196.0 } else { 260.0 }))
        .child(main.child(
            col().grow(1.0).min_h(0.0).px(16.0)
                .child(content.grow(1.0).min_h(0.0)),
        ))
}

pub fn on_escape(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key != Key::Escape {
        return false;
    }
    if s.player.close_expanded()
        || s.set_picker.take().is_some()
        || s.modal.take().is_some()
        || std::mem::take(&mut s.menu)
        || (s.tab == Tab::Library && s.library.menu.take().is_some())
        || s.library.picker.take().is_some()
    {
        return true;
    }
    if s.tab == Tab::Library && s.library.rename.take().is_some() { return true; }
    if s.tab == Tab::Library && !tx.text_focused() && !s.library.selected().is_empty() {
        s.library.clear_selection();
        return true;
    }
    false
}

pub fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.tab != Tab::Library
        || s.modal.is_some()
        || s.agent.open
        || s.library.picker.is_some()
        || s.library.menu.is_some()
        || tx.text_focused()
    {
        return false;
    }
    let plain = !event.mods.cmd && !event.mods.ctrl && !event.mods.alt;
    match &event.key {
        Key::Text(key) if key == "/" && plain => {
            s.library.clear_selection();
            tx.focus("library-search", true);
        }
        Key::Text(key) if key == " " && plain => {
            if let Some(id) = s.library.selected().first().copied().or(s.player.id) {
                s.player.play_or_toggle(id, s.backend.as_deref());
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
