use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use audio::live::LiveEngineSnapshot;
use backend::practice::{AttemptMode, AttemptRating};
use backend::{Id, PlaylistKind};
use midi::Deck;
use rune::{Color, El, GrowthSpec, ScrollSpec, Shape, TextStyle, canvas_with, col, el, row, text};
use rune_kit::{Kit, TextInput};

use crate::views::{learn, set};
use crate::{State, Tab, clickable, keys, kit};

use super::engine;
use super::layout::{BrowserList, DeckDragTrack, LibMode, PopoverKind, SortCol, SortDir, WaveColor};
use super::sequence;
use super::theme;

pub(super) fn visible_track_ids(s: &State) -> Vec<Id> {
    let Some(data) = &s.data else {
        return Vec::new();
    };
    let browser = &s.practise.browser;
    let known: HashSet<Id> = data.tracks.iter().map(|t| t.id).collect();
    let mut ids: Vec<Id> = match &browser.list {
        BrowserList::YourTakes => Vec::new(),
        BrowserList::Collection => data.tracks.iter().map(|t| t.id).collect(),
        BrowserList::Queue => s
            .practise
            .headphone_cues
            .iter()
            .copied()
            .filter(|id| known.contains(id))
            .collect(),
        BrowserList::Set => set::draft(s)
            .map(|draft| draft.track_ids.clone())
            .unwrap_or_default(),
        BrowserList::Playlist(pid) => data
            .playlists
            .iter()
            .find(|playlist| playlist.id == *pid)
            .map(|playlist| {
                playlist
                    .track_ids
                    .iter()
                    .copied()
                    .filter(|id| known.contains(id))
                    .collect()
            })
            .unwrap_or_default(),
    };
    let query = browser.search.text.trim().to_lowercase();
    if !query.is_empty() {
        ids.retain(|&id| {
            let Some(track) = data.tracks.iter().find(|track| track.id == id) else {
                return false;
            };
            track.name().to_lowercase().contains(&query)
                || track
                    .artist
                    .as_ref()
                    .is_some_and(|artist| artist.to_lowercase().contains(&query))
        });
    }
    let snap = engine::current_snapshot(s);
    let master = engine::master_deck_index(s, &snap);
    if browser.filter_key
        && let Some(master_key) = master.and_then(|index| engine::deck_current_key(s, &snap, index))
    {
        ids.retain(|&id| {
            keys::parse(s.facts.get(&id).and_then(|fact| fact.key.as_deref()))
                .is_some_and(|key| key.compatible(master_key))
        });
    }
    if browser.filter_bpm
        && let Some(master_bpm) = master
            .map(|index| engine::effective_bpm(s, &snap, index))
            .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
    {
        ids.retain(|&id| {
            s.facts
                .get(&id)
                .and_then(|fact| fact.bpm)
                .is_some_and(|bpm| bpm > 0.0 && (bpm / master_bpm - 1.0).abs() <= 0.06)
        });
    }
    if !browser.filter_vibes.is_empty() {
        ids.retain(|&id| {
            s.facts
                .get(&id)
                .and_then(|fact| fact.vibes)
                .is_some_and(|vibes| {
                    let chips = vibes.chips();
                    browser.filter_vibes.iter().all(|chip| chips.contains(chip))
                })
        });
    }
    if let Some(col) = browser.sort_col {
        let dir = browser.sort_dir;
        ids.sort_by(|&a, &b| compare_sort(sort_value(s, a, col), sort_value(s, b, col), dir));
    }
    ids
}

#[derive(PartialEq)]
enum SortValue {
    Text(String),
    Num(f64),
    Rank(i64),
}

fn sort_value(s: &State, id: Id, col: SortCol) -> Option<SortValue> {
    let track = s.data.as_ref()?.tracks.iter().find(|track| track.id == id)?;
    let facts = s.facts.get(&id);
    match col {
        SortCol::Artist => Some(SortValue::Text(
            track.artist.as_deref().unwrap_or("").to_lowercase(),
        )),
        SortCol::Title => Some(SortValue::Text(track.name().to_lowercase())),
        SortCol::Bpm => facts.and_then(|fact| fact.bpm).map(SortValue::Num),
        SortCol::Key => keys::parse(facts.and_then(|fact| fact.key.as_deref()))
            .map(|key| SortValue::Rank(key.rank())),
        SortCol::Energy => facts
            .and_then(|fact| fact.energy_1_10)
            .map(|energy| SortValue::Num(f64::from(energy))),
        SortCol::Time => track.duration.map(SortValue::Num),
    }
}

fn compare_sort(a: Option<SortValue>, b: Option<SortValue>, dir: SortDir) -> Ordering {
    match (a, b) {
        (None, None) => Ordering::Equal,
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (Some(a), Some(b)) => {
            let ord = match (&a, &b) {
                (SortValue::Text(a), SortValue::Text(b)) => a.cmp(b),
                (SortValue::Num(a), SortValue::Num(b)) => {
                    a.partial_cmp(b).unwrap_or(Ordering::Equal)
                }
                (SortValue::Rank(a), SortValue::Rank(b)) => a.cmp(b),
                _ => Ordering::Equal,
            };
            match dir {
                SortDir::Asc => ord,
                SortDir::Desc => ord.reverse(),
            }
        }
    }
}

pub(super) fn view(s: &State, snap: &LiveEngineSnapshot, k: &Kit) -> El {
    let visible = Arc::new(visible_track_ids(s));
    let list = s.practise.browser.list.clone();
    let main = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(theme::bg())
        .child(header(s, snap, k, &list, visible.len()))
        .child(if list == BrowserList::YourTakes {
            takes_table(s)
        } else {
            track_table(s, snap, visible, &list)
        });
    row()
        .key("crate-browser")
        .grow(1.0)
        .min_h(0.0)
        .child(sidebar(s, &list))
        .child(main)
}

fn sidebar(s: &State, active: &BrowserList) -> El {
    let data = s.data.as_ref();
    let mut tree = col()
        .padding(6.0)
        .gap(2.0)
        .child(side_item(
            "Collection",
            data.map_or(0, |data| data.tracks.len()),
            *active == BrowserList::Collection,
            "crate-tree-collection",
            |s| select_list(s, BrowserList::Collection),
        ))
        .child(side_item(
            "Queue",
            s.practise.headphone_cues.len(),
            *active == BrowserList::Queue,
            "crate-tree-cues",
            |s| select_list(s, BrowserList::Queue),
        ))
        .child(side_item(
            "Your takes",
            s.practise.attempts.len(),
            *active == BrowserList::YourTakes,
            "crate-tree-takes",
            |s| select_list(s, BrowserList::YourTakes),
        ));
    if s.tab == Tab::Perform
        && let Some(draft) = set::draft(s).filter(|draft| !draft.track_ids.is_empty())
    {
        let name = if draft.name.is_empty() {
            "Set".to_owned()
        } else {
            draft.name.clone()
        };
        tree = tree
            .child(section_header("Set"))
            .child(side_item(
                &name,
                draft.track_ids.len(),
                *active == BrowserList::Set,
                "crate-tree-set",
                |s| select_list(s, BrowserList::Set),
            ));
    }
    if let Some(data) = data {
        for (kind, label) in [
            (PlaylistKind::Playlist, "Playlists"),
            (PlaylistKind::Smart, "Smart lists"),
            (PlaylistKind::History, "History"),
        ] {
            let entries: Vec<_> = data
                .playlists
                .iter()
                .filter(|playlist| playlist.kind == kind && playlist.count > 0)
                .collect();
            if entries.is_empty() {
                continue;
            }
            tree = tree.child(section_header(label));
            for playlist in entries {
                let pid = playlist.id;
                tree = tree.child(side_item(
                    &playlist.name,
                    playlist.count,
                    *active == BrowserList::Playlist(pid),
                    format!("crate-tree-pl-{pid}"),
                    move |s| select_list(s, BrowserList::Playlist(pid)),
                ));
            }
        }
    }
    col()
        .w(184.0)
        .min_h(0.0)
        .fill(theme::bg())
        .border_sides([0.0, 1.0, 0.0, 0.0], theme::line())
        .scroll(ScrollSpec::default())
        .child(tree)
}

fn select_list(s: &mut State, list: BrowserList) {
    if matches!(list, BrowserList::Playlist(_)) {
        s.practise.browser.sort_col = None;
    }
    s.practise.browser.list = list;
    s.practise.browser.selected_row = 0;
    s.practise.browser.selected_id = None;
    s.practise.popover = None;
}

fn section_header(label: &str) -> El {
    text(label)
        .font(TextStyle::new(11.5, 650.0))
        .color(theme::mut_fg())
        .px(8.0)
        .mt(12.0)
}

fn side_item(
    name: &str,
    count: usize,
    active: bool,
    key: impl Into<String>,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let name = name.to_owned();
    let label = name.clone();
    clickable(
        row()
            .h(32.0)
            .px(8.0)
            .radius(6.0)
            .justify_between()
            .center_y()
            .fill(if active {
                theme::raised()
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(theme::raised())
            .focus_ring(2.0, 1.0, theme::ink())
            .child(
                text(name)
                    .font(TextStyle::new(12.0, if active { 650.0 } else { 500.0 }))
                    .color(if active { theme::ink() } else { theme::sec() })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                text(count.to_string())
                    .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                    .color(theme::mut_fg()),
            ),
        label,
        key,
        action,
    )
}

fn header(
    s: &State,
    snap: &LiveEngineSnapshot,
    k: &Kit,
    list: &BrowserList,
    visible_count: usize,
) -> El {
    let title = list_title(s, list);
    let count_text = if *list == BrowserList::YourTakes {
        let count = s.practise.attempts.len();
        format!("{count} {}", if count == 1 { "take" } else { "takes" })
    } else {
        format!(
            "{visible_count} {}",
            if visible_count == 1 { "track" } else { "tracks" }
        )
    };
    let mut bar = row()
        .h(44.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .fill(theme::bg())
        .child(
            text(title)
                .font(TextStyle::new(14.0, 650.0))
                .color(theme::ink())
                .truncate(),
        )
        .child(
            text(count_text)
                .font(TextStyle::new(12.0, 500.0).features("'tnum' 1"))
                .color(theme::mut_fg()),
        )
        .child(el().grow(1.0));
    if *list != BrowserList::YourTakes {
        let master = engine::master_deck_index(s, snap);
        let master_key = master.and_then(|index| engine::deck_current_key(s, snap, index));
        let key_label = master_key.map_or_else(
            || "Key".to_owned(),
            |key| format!("Key {}", engine::format_key(key, s.practise.prefs.key_fmt)),
        );
        let key_btn = theme::btn(
            key_label,
            "browser-filter-key",
            s.practise.browser.filter_key,
            master_key.is_none(),
            |s: &mut State| {
                s.practise.browser.filter_key = !s.practise.browser.filter_key;
                s.practise.browser.selected_row = 0;
                s.practise.browser.selected_id = None;
            },
        );
        let key_btn = match master {
            Some(index) => key_btn.help(format!("Only keys that mix with deck {}", index + 1)),
            None => key_btn.help("Load a deck to filter by key"),
        };
        let master_bpm = master
            .map(|index| engine::effective_bpm(s, snap, index))
            .filter(|bpm| bpm.is_finite() && *bpm > 0.0);
        let bpm_label = master_bpm.map_or_else(
            || "BPM".to_owned(),
            |bpm| format!("BPM {}", bpm.round() as i64),
        );
        let bpm_btn = theme::btn(
            bpm_label,
            "browser-filter-bpm",
            s.practise.browser.filter_bpm,
            master_bpm.is_none(),
            |s: &mut State| {
                s.practise.browser.filter_bpm = !s.practise.browser.filter_bpm;
                s.practise.browser.selected_row = 0;
                s.practise.browser.selected_id = None;
            },
        );
        let bpm_btn = match master {
            Some(index) => bpm_btn.help(format!("Only tempos within 6% of deck {}", index + 1)),
            None => bpm_btn.help("Load a deck to filter by tempo"),
        };
        let vibes_active = !s.practise.browser.filter_vibes.is_empty()
            || matches!(s.practise.popover, Some(PopoverKind::VibesFilter));
        let vibes_label = match s.practise.browser.filter_vibes.len() {
            0 => "Vibes".to_owned(),
            count => format!("Vibes ({count})"),
        };
        let vibes_btn = theme::btn(
            vibes_label,
            "browser-filter-vibes",
            vibes_active,
            false,
            |s: &mut State| engine::toggle_popover(s, PopoverKind::VibesFilter),
        );
        let search = TextInput::new(&s.practise.browser.search)
            .placeholder("Search title or artist")
            .label("Search title or artist")
            .height(30.0)
            .width(None)
            .text_style(TextStyle::new(13.0, 500.0))
            .plain()
            .on_edit(|s: &mut State| &mut s.practise.browser.search)
            .on_change(|s: &mut State, _| {
                s.practise.browser.selected_row = 0;
                s.practise.browser.selected_id = None;
            })
            .build(k)
            .key("crate-search")
            .grow(1.0)
            .min_w(0.0);
        let mut search_box = row()
            .h(32.0)
            .w(224.0)
            .radius(6.0)
            .fill(theme::well())
            .border(1.0, theme::line())
            .center_y()
            .gap(4.0)
            .focus_within_ring(2.0, 1.0, theme::ink())
            .child(search);
        if !s.practise.browser.search.text.is_empty() {
            search_box = search_box.child(clickable(
                el()
                    .size(24.0, 24.0)
                    .center()
                    .radius(6.0)
                    .hover_fill(theme::ctl())
                    .focus_ring(2.0, 1.0, theme::ink())
                    .child(kit::icon("x", 14.0, theme::sec())),
                "Clear search",
                "clear-crate-search",
                |s: &mut State| {
                    s.practise.browser.search = rune::TextEdit::default();
                    s.practise.browser.selected_row = 0;
                    s.practise.browser.selected_id = None;
                },
            ));
        }
        bar = bar
            .child(key_btn)
            .child(bpm_btn)
            .child(vibes_btn)
            .child(search_box);
    }
    let expanded = s.practise.prefs.layout.lib == LibMode::Expanded;
    bar.child(theme::icon_btn(
        if expanded { "libDown" } else { "libUp" },
        if expanded {
            "Show decks"
        } else {
            "Expand library"
        },
        "toggle-lib-expand",
        false,
        false,
        |s: &mut State| {
            s.practise.prefs.layout.lib = match s.practise.prefs.layout.lib {
                LibMode::Expanded => LibMode::Split,
                LibMode::Split => LibMode::Expanded,
            };
            engine::save_prefs(s);
        },
    ))
}

fn list_title(s: &State, list: &BrowserList) -> String {
    match list {
        BrowserList::Collection => "Collection".into(),
        BrowserList::Queue => "Queue".into(),
        BrowserList::YourTakes => "Your takes".into(),
        BrowserList::Set => set::draft(s)
            .map(|draft| {
                if draft.name.is_empty() {
                    "Set".to_owned()
                } else {
                    draft.name.clone()
                }
            })
            .unwrap_or_else(|| "Set".to_owned()),
        BrowserList::Playlist(id) => s
            .data
            .as_ref()
            .and_then(|data| data.playlists.iter().find(|playlist| playlist.id == *id))
            .map_or_else(|| "Playlist".to_owned(), |playlist| playlist.name.clone()),
    }
}

fn takes_table(s: &State) -> El {
    let header = row()
        .h(26.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(theme::bg())
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::line())
        .child(header_text("Pair").grow(1.3).min_w(0.0))
        .child(header_text("Mode").w(86.0))
        .child(header_text("Note").grow(1.8).min_w(0.0))
        .child(header_text("Actions").w(164.0));
    let mut rows = col().min_h(0.0);
    if s.practise.attempts.is_empty() {
        rows = rows.child(
            row().px(12.0).py(18.0).child(
                text("Choose Record to save a take.")
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme::mut_fg()),
            ),
        );
    } else {
        for attempt in &s.practise.attempts {
            let from_name = engine::track_meta(s, attempt.from_track_id).0;
            let to_name = engine::track_meta(s, attempt.to_track_id).0;
            let pair = if attempt.to_track_id.is_some() {
                format!("{from_name} to {to_name}")
            } else {
                from_name
            };
            let mode = match attempt.mode {
                AttemptMode::Drill => "Drill",
                AttemptMode::RunThrough => "Run-Through",
                AttemptMode::Free => "Free",
            };
            let note = if attempt.summary.is_empty() {
                match attempt.rating {
                    AttemptRating::Landed => "Landed".to_owned(),
                    AttemptRating::NeedsWork => "Needs work".to_owned(),
                    AttemptRating::Clash => "Clash".to_owned(),
                    AttemptRating::Unrated => "Recorded".to_owned(),
                }
            } else {
                attempt.summary.clone()
            };
            let note_color = match attempt.rating {
                AttemptRating::Landed => theme::play_green(),
                AttemptRating::NeedsWork => theme::cue_amber(),
                AttemptRating::Clash => theme::rec_red(),
                AttemptRating::Unrated => theme::sec(),
            };
            let attempt_id = attempt.id;
            rows = rows.child(
                row()
                    .h(36.0)
                    .px(12.0)
                    .gap(12.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .child(
                        text(pair)
                            .font(TextStyle::new(12.0, 600.0))
                            .color(theme::ink())
                            .truncate()
                            .grow(1.3)
                            .min_w(0.0),
                    )
                    .child(
                        text(mode)
                            .font(TextStyle::new(11.5, 500.0))
                            .color(theme::sec())
                            .w(86.0),
                    )
                    .child(
                        text(note)
                            .font(TextStyle::new(11.5, 600.0))
                            .color(note_color)
                            .truncate()
                            .grow(1.8)
                            .min_w(0.0),
                    )
                    .child(
                        row()
                            .w(164.0)
                            .gap(6.0)
                            .justify_end()
                            .child(take_button(
                                "Open in Learn",
                                format!("take-learn-{attempt_id}"),
                                move |s: &mut State| learn::open_take(s, attempt_id),
                            ))
                            .child(take_button(
                                "Load tracks",
                                format!("take-retry-{attempt_id}"),
                                move |s: &mut State| load_take(s, attempt_id),
                            )),
                    ),
            );
        }
    }
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(rows),
        )
}

fn take_button(
    label: &str,
    key: String,
    action: impl Fn(&mut State) + 'static,
) -> El {
    clickable(
        el()
            .h(24.0)
            .px(8.0)
            .center()
            .radius(6.0)
            .fill(theme::ctl())
            .border(1.0, theme::line2())
            .hover_fill(theme::ctl_h())
            .focus_ring(2.0, 1.0, theme::ink())
            .child(
                text(label)
                    .font(TextStyle::new(11.0, 600.0))
                    .color(theme::ink()),
            ),
        label,
        key,
        action,
    )
}

fn load_take(s: &mut State, attempt_id: i64) {
    s.request(
        move |backend| backend.get_attempt(attempt_id),
        |s, result| match result {
            Ok(Some((take, events))) => {
                for deck in [Deck::One, Deck::Two] {
                    engine::ensure_engine(s).set_playing(deck, false);
                }
                engine::publish_live_state(s);
                sequence::replay(s, &take, &events, false);
            }
            Ok(None) => s.notice = Some("Take unavailable".into()),
            Err(err) => s.notice = Some(err),
        },
    );
}

fn header_text(label: &str) -> El {
    text(label)
        .font(TextStyle::new(12.0, 500.0))
        .color(theme::mut_fg())
}

fn sort_key(col: SortCol) -> &'static str {
    match col {
        SortCol::Artist => "artist",
        SortCol::Title => "title",
        SortCol::Bpm => "bpm",
        SortCol::Key => "key",
        SortCol::Energy => "energy",
        SortCol::Time => "time",
    }
}

fn cycle_sort(s: &mut State, col: SortCol) {
    let browser = &mut s.practise.browser;
    if browser.sort_col == Some(col) {
        match browser.sort_dir {
            SortDir::Asc => browser.sort_dir = SortDir::Desc,
            SortDir::Desc => {
                browser.sort_col = None;
                browser.sort_dir = SortDir::Asc;
            }
        }
    } else {
        browser.sort_col = Some(col);
        browser.sort_dir = SortDir::Asc;
    }
}

fn track_table(
    s: &State,
    snap: &LiveEngineSnapshot,
    visible: Arc<Vec<Id>>,
    list: &BrowserList,
) -> El {
    let perform = s.tab == Tab::Perform;
    let row_height = if perform { 50.0 } else { 36.0 };
    let header = track_header(s);
    let count = visible.len();
    let body = if count == 0 {
        let base_count = match list {
            BrowserList::YourTakes => 0,
            BrowserList::Collection => s.data.as_ref().map_or(0, |data| data.tracks.len()),
            BrowserList::Queue => s.practise.headphone_cues.len(),
            BrowserList::Set => set::draft(s).map_or(0, |draft| draft.track_ids.len()),
            BrowserList::Playlist(id) => s
                .data
                .as_ref()
                .and_then(|data| data.playlists.iter().find(|playlist| playlist.id == *id))
                .map_or(0, |playlist| playlist.track_ids.len()),
        };
        let message = if base_count > 0 {
            "No tracks match."
        } else if *list == BrowserList::Queue {
            "Queue is empty."
        } else {
            "No tracks in this crate."
        };
        col()
            .grow(1.0)
            .min_h(0.0)
            .px(12.0)
            .py(18.0)
            .child(
                text(message)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(theme::mut_fg()),
            )
    } else {
        let selected_index = visible
            .iter()
            .position(|&id| Some(id) == s.practise.browser.selected_id)
            .unwrap_or_else(|| s.practise.browser.selected_row.min(count - 1));
        let next_id = if perform {
            engine::next_set_track(s, snap).map(|(id, _)| id)
        } else {
            None
        };
        let ids = Arc::clone(&visible);
        col()
            .key("crate-scroll")
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(
                col()
                    .key("crate-rows")
                    .growth(GrowthSpec::default())
                    .virtual_overscan(0.5, 0.25)
                    .virtual_rows(
                        count,
                        row_height,
                        move |_: &State, i| format!("crate-row-{i}").into(),
                        move |s: &State, i| {
                            track_row(
                                s,
                                i,
                                ids[i],
                                perform,
                                row_height,
                                selected_index == i,
                                next_id,
                            )
                        },
                    ),
            )
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .fill(theme::bg())
        .child(header)
        .child(body)
}

fn track_header(s: &State) -> El {
    let mut head = row()
        .h(26.0)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(theme::bg())
        .border_sides([0.0, 0.0, 1.0, 0.0], theme::line())
        .child(header_text("Deck").w(44.0))
        .child(header_text("Preview").w(140.0));
    for (col, label, width, grow) in [
        (SortCol::Artist, "Artist", None, Some(1.0)),
        (SortCol::Title, "Track Title", None, Some(1.4)),
        (SortCol::Bpm, "BPM", Some(64.0), None),
        (SortCol::Key, "Key", Some(48.0), None),
        (SortCol::Energy, "Energy", Some(52.0), None),
        (SortCol::Time, "Time", Some(52.0), None),
    ] {
        let active = s.practise.browser.sort_col == Some(col);
        let mut cell = clickable(
            row()
                .h(22.0)
                .radius(4.0)
                .center_y()
                .hover_fill(theme::ctl())
                .focus_ring(2.0, 1.0, theme::ink())
                .child(
                    text(label)
                        .font(TextStyle::new(12.0, if active { 600.0 } else { 500.0 }))
                        .color(if active { theme::ink() } else { theme::mut_fg() }),
                ),
            format!("Sort by {label}"),
            format!("browser-sort-{}", sort_key(col)),
            move |s: &mut State| cycle_sort(s, col),
        );
        if let Some(width) = width {
            cell = cell.w(width);
        }
        if let Some(grow) = grow {
            cell = cell.grow(grow).min_w(0.0);
        }
        head = head.child(cell);
    }
    head.child(header_text("Load").w(84.0))
}

fn track_row(
    s: &State,
    i: usize,
    id: Id,
    perform: bool,
    row_height: f32,
    selected: bool,
    next_id: Option<Id>,
) -> El {
    let (title, artist, _, _, duration) = engine::track_meta(s, Some(id));
    let facts = s.facts.get(&id);
    let analyzed = facts.and_then(|fact| fact.bpm).is_some();
    let bpm_text = facts
        .and_then(|fact| fact.bpm)
        .map(|bpm| format!("{bpm:.2}"))
        .unwrap_or_default();
    let key = keys::parse(facts.and_then(|fact| fact.key.as_deref()));
    let key_text = key.map_or_else(
        || "—".to_owned(),
        |key| engine::format_key(key, s.practise.prefs.key_fmt),
    );
    let key_color = key.map_or_else(theme::mut_fg, keys::Camelot::color);
    let energy = facts.and_then(|fact| fact.energy_1_10);
    let energy_text = energy.map_or_else(|| "—".to_owned(), |energy| format!("{energy:.1}"));
    let energy_color = energy.map_or_else(theme::mut_fg, kit::energy_color);
    let time_text = if duration > 0.0 {
        theme::format_mmss(duration)
    } else {
        String::new()
    };
    let on_one = s.practise.deck_tracks[0] == Some(id);
    let on_two = s.practise.deck_tracks[1] == Some(id);
    let cued = s.practise.headphone_cues.contains(&id);
    let is_next = next_id == Some(id) && !on_one && !on_two;
    let deck_label = if on_one && on_two {
        Some("1 2")
    } else if on_one {
        Some("1")
    } else if on_two {
        Some("2")
    } else if is_next {
        Some("Next")
    } else {
        None
    };
    let deck_content = if let Some(label) = deck_label {
        text(label)
            .font(
                TextStyle::new(if perform { 12.5 } else { 11.5 }, if is_next { 700.0 } else { 750.0 })
                    .features("'tnum' 1"),
            )
            .color(if is_next {
                theme::cue_amber()
            } else {
                theme::ink()
            })
    } else if cued {
        kit::icon("queue", 14.0, theme::sec())
    } else {
        el()
    };
    let deck_cell = clickable(
        row()
            .w(44.0)
            .h(row_height)
            .center_y()
            .focus_ring(2.0, 1.0, theme::ink())
            .child(deck_content),
        if cued {
            format!("Remove {title} from queue")
        } else {
            format!("Add {title} to queue")
        },
        format!("crate-cue-{id}"),
        move |s: &mut State| engine::toggle_queue(s, id),
    );
    let playing = s.player.is_playing(id);
    let played = preview_played(id, s.player.id == Some(id), playing, duration);
    let overview = s.overviews.get(&id).cloned();
    let analysis = s.practise.deck_analyses.get(&id).cloned();
    let wave = preview_wave(
        overview,
        played,
        s.practise.prefs.wave.color,
        analysis,
        duration,
    );
    let preview_cell = clickable(
        el().w(140.0).h(22.0).center_y().child(wave),
        format!("Preview {title}"),
        format!("crate-preview-{id}"),
        move |s: &mut State| s.player.play_or_toggle(id, s.backend.as_deref()),
    );
    let cover_size = if perform { 34.0 } else { 24.0 };
    let artist_cell = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(kit::cover(s, id, cover_size))
        .child(
            text(artist)
                .font(TextStyle::new(if perform { 14.0 } else { 12.0 }, 500.0))
                .color(if analyzed {
                    theme::sec()
                } else {
                    theme::mut_fg()
                })
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        );
    let title_cell = text(title)
        .font(TextStyle::new(if perform { 15.0 } else { 13.0 }, 650.0))
        .color(if analyzed {
            theme::ink()
        } else {
            theme::mut_fg()
        })
        .truncate()
        .grow(1.4)
        .min_w(0.0);
    let bpm_cell = text(bpm_text)
        .font(TextStyle::new(12.0, 500.0).features("'tnum' 1"))
        .color(theme::sec())
        .w(64.0)
        .truncate();
    let key_cell = text(key_text)
        .font(TextStyle::new(12.0, 700.0))
        .color(key_color)
        .w(48.0)
        .truncate();
    let energy_cell = text(energy_text)
        .font(TextStyle::new(12.0, 600.0).features("'tnum' 1"))
        .color(energy_color)
        .w(52.0)
        .truncate();
    let time_cell = text(time_text)
        .font(TextStyle::new(12.0, 500.0).features("'tnum' 1"))
        .color(theme::sec())
        .w(52.0)
        .truncate();
    let load_one = load_button(
        "1",
        format!("crate-load1-{id}"),
        on_one,
        "Load on deck 1",
        move |s: &mut State| {
            engine::load_deck(s, Deck::One, id, None);
        },
    );
    let load_two = load_button(
        "2",
        format!("crate-load2-{id}"),
        on_two,
        "Load on deck 2",
        move |s: &mut State| {
            engine::load_deck(s, Deck::Two, id, None);
        },
    );
    let mut load_cell = row()
        .w(84.0)
        .gap(4.0)
        .center_y()
        .child(load_one)
        .child(load_two);
    if !analyzed {
        load_cell = load_cell.child(clickable(
            el()
                .size(20.0, 24.0)
                .center()
                .radius(6.0)
                .fill(theme::ctl())
                .hover_fill(theme::ctl_h())
                .focus_ring(2.0, 1.0, theme::ink())
                .help("Analyze track")
                .child(kit::icon("wand", 14.0, theme::sec())),
            "Analyze track",
            format!("crate-analyze-{id}"),
            move |s: &mut State| s.enqueue_analysis(&[id]),
        ));
    }
    row()
        .key(format!("crate-row-{i}"))
        .h(row_height)
        .px(12.0)
        .gap(10.0)
        .center_y()
        .fill(if selected {
            theme::sel_bg()
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if selected {
            theme::sel_bg()
        } else {
            theme::ctl().alpha(0.55)
        })
        .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
        .on_press(move |s: &mut State| {
            s.practise.browser.selected_id = Some(id);
            s.practise.browser.selected_row = i;
        })
        .on_secondary_press(move |s: &mut State, _, _| {
            s.practise.browser.selected_id = Some(id);
            s.practise.browser.selected_row = i;
            s.practise.popover = Some(PopoverKind::RowContext {
                track_id: id,
                anchor_key: format!("crate-row-{i}"),
            });
        })
        .drag_payload(DeckDragTrack(id))
        .child(deck_cell)
        .child(preview_cell)
        .child(artist_cell)
        .child(title_cell)
        .child(bpm_cell)
        .child(key_cell)
        .child(energy_cell)
        .child(time_cell)
        .child(load_cell)
}

fn load_button(
    label: &str,
    key: String,
    loaded: bool,
    tooltip: &str,
    action: impl Fn(&mut State) + 'static,
) -> El {
    clickable(
        row()
            .size(28.0, 24.0)
            .center()
            .radius(6.0)
            .fill(if loaded {
                theme::ink()
            } else {
                Color::TRANSPARENT
            })
            .border(
                1.0,
                if loaded {
                    Color::TRANSPARENT
                } else {
                    theme::line2()
                },
            )
            .hover_fill(if loaded {
                theme::ink()
            } else {
                theme::ctl_h()
            })
            .focus_ring(2.0, 1.0, theme::ink())
            .help(tooltip.to_owned())
            .child(
                text(label)
                    .font(TextStyle::new(11.0, 750.0))
                    .color(if loaded {
                        theme::inv_ink()
                    } else {
                        theme::sec()
                    }),
            ),
        tooltip.to_owned(),
        key,
        action,
    )
}

struct PreviewClock {
    id: Id,
    playing: bool,
    started: Instant,
    base: f64,
}

thread_local! {
    static PREVIEW_CLOCK: RefCell<Option<PreviewClock>> = const { RefCell::new(None) };
}

fn preview_played(id: Id, active: bool, playing: bool, duration: f64) -> Option<f32> {
    let now = Instant::now();
    PREVIEW_CLOCK.with(|cell| {
        let mut slot = cell.borrow_mut();
        if !active {
            if slot.as_ref().is_some_and(|clock| clock.id == id) {
                *slot = None;
            }
            return None;
        }
        let elapsed = match slot.as_mut() {
            Some(clock) if clock.id == id => {
                let started = clock.started;
                if clock.playing && !playing {
                    clock.base += now.duration_since(started).as_secs_f64();
                    clock.playing = false;
                } else if !clock.playing && playing {
                    clock.started = now;
                    clock.playing = true;
                }
                if clock.playing {
                    clock.base + now.duration_since(clock.started).as_secs_f64()
                } else {
                    clock.base
                }
            }
            _ => {
                *slot = Some(PreviewClock {
                    id,
                    playing,
                    started: now,
                    base: 0.0,
                });
                0.0
            }
        };
        if !playing {
            return None;
        }
        if duration <= 0.0 {
            return Some(0.0);
        }
        Some((elapsed / duration).clamp(0.0, 1.0) as f32)
    })
}

fn preview_wave(
    overview: Option<Arc<Vec<[u8; 3]>>>,
    played: Option<f32>,
    mode: WaveColor,
    analysis: Option<Arc<backend::analysis::Analysis>>,
    duration: f64,
) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], theme::well());
        if w <= 2.0 || h <= 2.0 {
            return shape;
        }
        let mid = h * 0.5;
        let rgb = overview.as_deref().filter(|rgb| !rgb.is_empty());
        if let Some(rgb) = rgb {
            let n = rgb.len();
            for x in 0..w.ceil() as usize {
                let idx = (x * n / w.ceil() as usize).min(n - 1);
                let [low, midrange, high] = rgb[idx];
                let low = f32::from(low) / 255.0;
                let midrange = f32::from(midrange) / 255.0;
                let high = f32::from(high) / 255.0;
                let amp = low.max(midrange).max(high).min(1.0);
                let hh = (amp * (mid - 1.0)).max(0.5);
                let color = match mode {
                    WaveColor::Sections => {
                        let t = f64::from(x as f32 + 0.5) / f64::from(w) * duration;
                        analysis
                            .as_deref()
                            .filter(|analysis| analysis.duration > 0.0)
                            .and_then(|analysis| {
                                analysis
                                    .phrases
                                    .iter()
                                    .find(|phrase| t >= phrase.start && t < phrase.end)
                                    .or_else(|| analysis.phrases.last())
                            })
                            .map_or_else(
                                || kit::spectrum_color([low, midrange, high]).0,
                                |phrase| theme::section_tone(&phrase.label).base,
                            )
                    }
                    WaveColor::Bands => {
                        if low >= midrange && low >= high {
                            theme::srgb_color(22, 96, 255)
                        } else if midrange >= high {
                            theme::srgb_color(255, 150, 38)
                        } else {
                            theme::srgb_color(246, 247, 250)
                        }
                    }
                    WaveColor::Spectrum => kit::spectrum_color([low, midrange, high]).0,
                };
                shape = shape.rect([x as f32, mid - hh, 1.0, hh * 2.0], color.alpha(0.95));
            }
        } else {
            shape = shape.rect([0.0, mid - 0.5, w, 1.0], theme::line2());
        }
        if let Some(progress) = played {
            let px = (w * progress.clamp(0.0, 1.0)).clamp(1.0, (w - 1.0).max(1.0));
            shape = shape
                .rect([0.0, 0.0, px, h], Color::BLACK.alpha(0.32))
                .rect([px - 0.8, 0.0, 1.6, h], Color::WHITE);
        }
        shape
    })
    .w(132.0)
    .h(22.0)
    .clip_rounded(2.0)
}
