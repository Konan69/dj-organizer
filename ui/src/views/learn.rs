use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use analyze::DecomposeOptions;
use backend::analysis::Analysis;
use backend::practice::{Attempt, AttemptEvent, AttemptRating, MixSegment};
use backend::prep::Rehearsal;
use backend::{
    AddedVideo as Added, Backend, Id, LearnKind as Kind, LearnPatch, LearnQueue as Queue,
    LearnStatus as Status, LearnVideo as Video,
};
use midi::Deck;
use rune::{
    Color, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextArea, TextInput};

use crate::agent::{self, LearnContext, TakeContext};
use crate::kit::{Tone, chip};
use crate::views::practise::{
    self, rb_amber, rb_bg, rb_black, rb_blue, rb_ctrl, rb_dim, rb_gap, rb_green, rb_hi, rb_ink,
    rb_line, rb_red, rb_sec, rb_sel, rb_strip, rb_well, srgb_color, zoomed_wave_lane,
};
use crate::views::set;
use crate::{State, Tab, clickable, switch_tab};

#[derive(Clone, PartialEq, Eq)]
enum SelectedItem {
    Video(String),
    Take(i64),
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum AbMode {
    #[default]
    A,
    B,
}

#[derive(Default)]
pub(crate) struct LearnState {
    queue: Option<Queue>,
    loading: bool,
    busy: bool,
    decomposing: bool,
    url: TextEdit,
    selected: Option<SelectedItem>,
    selected_segment: usize,
    ab_mode: AbMode,
    mix_decompositions: HashMap<String, Vec<MixSegment>>,
    attempts: Vec<Attempt>,
    attempts_loading: bool,
    attempt_events: HashMap<i64, Vec<AttemptEvent>>,
    loading_events: HashSet<i64>,
    analyses: HashMap<Id, Arc<Analysis>>,
    loading_analyses: HashSet<Id>,
    video_notes: TextEdit,
    video_notes_id: Option<String>,
    video_position: TextEdit,
    confirm_remove: Option<String>,
    take_notes: TextEdit,
    take_notes_id: Option<i64>,
    wave_width: f32,
}

impl LearnState {
    fn videos(&self) -> &[Video] {
        self.queue.as_ref().map_or(&[], |q| &q.videos)
    }

    fn replace_video(&mut self, video: Video) {
        let videos = &mut self
            .queue
            .get_or_insert_with(|| Queue { videos: Vec::new() })
            .videos;
        if let Some(existing) = videos.iter_mut().find(|v| v.video_id == video.video_id) {
            *existing = video;
        } else {
            videos.push(video);
        }
    }

    fn replace_attempt(&mut self, attempt: Attempt) {
        if let Some(existing) = self.attempts.iter_mut().find(|a| a.id == attempt.id) {
            *existing = attempt;
        } else {
            self.attempts.insert(0, attempt);
        }
    }
}

pub(crate) fn latest_attempt(s: &State) -> Option<&Attempt> {
    s.learn.attempts.iter().find(|attempt| attempt.ended_at.is_some())
}

pub(crate) fn selected_context(s: &State) -> Option<LearnContext> {
    match s.learn.selected.as_ref()? {
        SelectedItem::Video(id) => {
            let video = s.learn.videos().iter().find(|v| v.video_id == *id)?;
            Some(LearnContext::Video {
                video_id: id.clone(),
                title: video.title.clone(),
                channel: video.channel.clone().unwrap_or_default(),
                segments: s.learn.mix_decompositions.get(id).map_or(0, Vec::len),
            })
        }
        SelectedItem::Take(id) => {
            let attempt = s.learn.attempts.iter().find(|a| a.id == *id)?;
            let TakeContext { id, pair, rating, summary } = TakeContext::capture(s, attempt);
            Some(LearnContext::Take { id, pair, rating, summary })
        }
    }
}

pub(crate) fn on_open(s: &mut State) {
    set::ensure_loaded(s);
    refresh_queue(s);
    refresh_decompositions(s);
    refresh_attempts(s);
}

fn refresh_queue(s: &mut State) {
    if s.learn.loading {
        return;
    }
    s.learn.loading = true;
    s.request(Backend::learn_queue, |s, result| {
        s.learn.loading = false;
        match result {
            Ok(queue) => {
                s.learn.queue = Some(queue);
                update_badge(s);
                ensure_selection(s);
            }
            Err(error) => s.notice = Some(error),
        }
    });
}

fn refresh_decompositions(s: &mut State) {
    s.request(Backend::list_mix_decompositions, |s, result| {
        if let Ok(list) = result {
            s.learn.mix_decompositions = list
                .into_iter()
                .map(|m| (m.video_id, m.segments))
                .collect();
            ensure_selected_analyses(s);
        }
    });
}

pub(crate) fn refresh_attempts(s: &mut State) {
    if s.learn.attempts_loading {
        return;
    }
    s.learn.attempts_loading = true;
    s.request(
        |backend| backend.list_attempts(30),
        |s, result| {
            s.learn.attempts_loading = false;
            if let Ok(attempts) = result {
                s.learn.attempts = attempts;
                ensure_selection(s);
                sync_selected_take_notes(s);
                ensure_selected_analyses(s);
            }
        },
    );
}

pub(crate) fn open_take(s: &mut State, attempt_id: i64) {
    switch_tab(s, Tab::Learn);
    select_take(s, attempt_id);
}

fn sync_selected_take_notes(s: &mut State) {
    if let Some(SelectedItem::Take(id)) = s.learn.selected
        && s.learn.take_notes_id != Some(id)
        && let Some(attempt) = s.learn.attempts.iter().find(|a| a.id == id)
    {
        s.learn.take_notes = TextEdit::new(&attempt.notes);
        s.learn.take_notes_id = Some(id);
    }
}

fn ensure_selection(s: &mut State) {
    let valid = match &s.learn.selected {
        Some(SelectedItem::Video(id)) => {
            s.learn.loading || s.learn.videos().iter().any(|v| &v.video_id == id)
        }
        Some(SelectedItem::Take(id)) => {
            s.learn.attempts_loading
                || s.learn.loading_events.contains(id)
                || s.learn.attempts.iter().any(|a| a.id == *id)
        }
        None => false,
    };
    if valid {
        return;
    }
    if let Some(video) = s.learn.videos().first() {
        let id = video.video_id.clone();
        select_video(s, &id);
    } else if let Some(attempt) = s.learn.attempts.first() {
        let id = attempt.id;
        select_take(s, id);
    } else {
        s.learn.selected = None;
    }
}

fn select_video(s: &mut State, video_id: &str) {
    s.learn.selected = Some(SelectedItem::Video(video_id.to_owned()));
    s.learn.selected_segment = 0;
    s.learn.ab_mode = AbMode::A;
    s.learn.confirm_remove = None;
    let found = s
        .learn
        .videos()
        .iter()
        .find(|v| v.video_id == video_id)
        .map(|v| (v.notes.clone(), v.video_id.clone(), v.position));
    if let Some((notes, id, position)) = found {
        s.learn.video_notes = TextEdit::new(&notes);
        s.learn.video_notes_id = Some(id);
        s.learn.video_position = TextEdit::new(clock(position));
    }
    ensure_selected_analyses(s);
}

fn select_take(s: &mut State, attempt_id: i64) {
    s.learn.selected = Some(SelectedItem::Take(attempt_id));
    s.learn.ab_mode = AbMode::A;
    s.learn.confirm_remove = None;
    if let Some(attempt) = s.learn.attempts.iter().find(|a| a.id == attempt_id) {
        s.learn.take_notes = TextEdit::new(&attempt.notes);
        s.learn.take_notes_id = Some(attempt.id);
    }
    ensure_attempt_events(s, attempt_id);
    ensure_selected_analyses(s);
}

fn ensure_attempt_events(s: &mut State, attempt_id: i64) {
    if s.learn.attempt_events.contains_key(&attempt_id)
        || !s.learn.loading_events.insert(attempt_id)
    {
        return;
    }
    s.request(
        move |backend| backend.get_attempt(attempt_id),
        move |s, result| {
            s.learn.loading_events.remove(&attempt_id);
            if let Ok(Some((attempt, events))) = result {
                s.learn.replace_attempt(attempt);
                s.learn.attempt_events.insert(attempt_id, events);
                sync_selected_take_notes(s);
                ensure_selected_analyses(s);
            }
        },
    );
}

fn ensure_analysis(s: &mut State, track_id: Id) {
    if s.learn.analyses.contains_key(&track_id) || !s.learn.loading_analyses.insert(track_id) {
        return;
    }
    s.request(
        move |backend| backend.analysis(track_id),
        move |s, result| {
            s.learn.loading_analyses.remove(&track_id);
            if let Ok(analysis) = result {
                s.learn.analyses.insert(track_id, Arc::new(analysis));
            }
        },
    );
}

fn ensure_selected_analyses(s: &mut State) {
    let ids: Vec<Id> = match &s.learn.selected {
        Some(SelectedItem::Video(vid)) => s
            .learn
            .mix_decompositions
            .get(vid)
            .map(|segs| {
                let first = segs.get(s.learn.selected_segment).and_then(|g| g.matched_track_id);
                let second = segs
                    .get(s.learn.selected_segment + 1)
                    .and_then(|g| g.matched_track_id);
                [first, second].into_iter().flatten().collect()
            })
            .unwrap_or_default(),
        Some(SelectedItem::Take(id)) => s
            .learn
            .attempts
            .iter()
            .find(|a| a.id == *id)
            .map(|a| [a.from_track_id, a.to_track_id].into_iter().flatten().collect())
            .unwrap_or_default(),
        None => Vec::new(),
    };
    for id in ids {
        ensure_analysis(s, id);
    }
}

fn update_badge(s: &mut State) {
    let open = s
        .learn
        .videos()
        .iter()
        .filter(|v| v.status.is_open())
        .count();
    if let Some(data) = &mut s.data {
        data.counts.learn_open = open;
    }
}

fn mutate<T: Send + 'static>(
    s: &mut State,
    work: impl FnOnce(&Backend) -> anyhow::Result<T> + Send + 'static,
    done: impl FnOnce(&mut State, T) + Send + 'static,
) {
    if s.learn.busy {
        return;
    }
    s.learn.busy = true;
    s.request(work, |s, result| {
        s.learn.busy = false;
        match result {
            Ok(value) => done(s, value),
            Err(error) => s.notice = Some(error),
        }
    });
}

fn add_url(s: &mut State) {
    let url = s.learn.url.text.trim().to_owned();
    if url.is_empty() {
        return;
    }
    mutate(
        s,
        move |backend| backend.learn_add(&url, Kind::Set, None),
        |s, added: Added| {
            s.learn.url = TextEdit::default();
            let id = added.video.video_id.clone();
            s.notice = Some(if added.already_had {
                format!("Already saved: {}", added.video.title)
            } else {
                format!("Saved {}", added.video.title)
            });
            s.learn.replace_video(added.video);
            update_badge(s);
            select_video(s, &id);
        },
    );
}

fn patch_video(s: &mut State, id: &str, edit: LearnPatch) {
    let id = id.to_owned();
    mutate(
        s,
        move |backend| backend.learn_update(&id, edit),
        |s, video| {
            let vid = video.video_id.clone();
            let notes = video.notes.clone();
            let position = video.position;
            s.learn.replace_video(video);
            update_badge(s);
            if s.learn.video_notes_id.as_deref() == Some(vid.as_str()) {
                s.learn.video_notes = TextEdit::new(&notes);
                s.learn.video_position = TextEdit::new(clock(position));
            }
        },
    );
}

fn refresh_video(s: &mut State, id: &str) {
    let id = id.to_owned();
    mutate(
        s,
        move |backend| backend.learn_refresh(&id),
        |s, video| {
            s.learn.replace_video(video);
            s.notice = Some("Details updated".into());
        },
    );
}

fn remove_video(s: &mut State, id: String) {
    let vid = id.clone();
    mutate(
        s,
        move |backend| backend.learn_remove(&vid),
        move |s, _| {
            if let Some(queue) = &mut s.learn.queue {
                queue.videos.retain(|v| v.video_id != id);
            }
            s.learn.mix_decompositions.remove(&id);
            s.learn.confirm_remove = None;
            if s.learn.selected == Some(SelectedItem::Video(id)) {
                s.learn.selected = None;
                ensure_selection(s);
            }
            update_badge(s);
            s.notice = Some("Removed".into());
        },
    );
}

fn break_down_mix(s: &mut State, video_id: String) {
    if s.learn.decomposing {
        return;
    }
    s.learn.decomposing = true;
    let vid = video_id.clone();
    s.request(
        move |backend| analyze::decompose_mix(backend, &vid, &DecomposeOptions::default()),
        move |s, result| {
            s.learn.decomposing = false;
            match result {
                Ok(segments) => {
                    let count = segments.len();
                    s.learn.mix_decompositions.insert(video_id, segments);
                    s.learn.selected_segment = 0;
                    ensure_selected_analyses(s);
                    s.notice = Some(if count == 0 {
                        "No timestamped tracks found in chapters or notes.".into()
                    } else {
                        format!("Found {count} tracks in this mix.")
                    });
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn send_mix_to_set(s: &mut State, video_id: String, title: String) {
    let Some(segments) = s.learn.mix_decompositions.get(&video_id) else {
        s.notice = Some("Break down this mix first.".into());
        return;
    };
    let mut seen = HashSet::new();
    let track_ids: Vec<Id> = segments
        .iter()
        .filter_map(|seg| seg.matched_track_id)
        .filter(|id| seen.insert(*id))
        .collect();
    if track_ids.is_empty() {
        s.notice = Some("No tracks in this mix match your library yet.".into());
        return;
    }
    let set_name: String = title.chars().take(80).collect();
    let count = track_ids.len();
    mutate(
        s,
        move |backend| {
            let active = backend.draft(None)?;
            let mut draft = backend
                .create_set(&set_name, false, (&active.set_id, active.revision))?
                .draft;
            draft.track_ids = track_ids;
            backend.save_draft(draft)
        },
        move |s, draft| {
            set::on_open(s);
            s.notice = Some(format!("Created set {} with {count} tracks.", draft.name));
        },
    );
}

fn update_take(s: &mut State, attempt_id: i64, rating: Option<AttemptRating>, notes: Option<String>) {
    mutate(
        s,
        move |backend| backend.update_attempt_notes(attempt_id, rating, notes.as_deref()),
        |s, attempt| {
            let id = attempt.id;
            let notes = attempt.notes.clone();
            if let (Some(a), Some(b)) = (attempt.from_track_id, attempt.to_track_id) {
                let rehearsal = match attempt.rating {
                    AttemptRating::Landed => Some(Rehearsal::Works),
                    AttemptRating::NeedsWork | AttemptRating::Clash => Some(Rehearsal::NeedsWork),
                    AttemptRating::Unrated => None,
                };
                if let Some(rehearsal) = rehearsal {
                    set::set_rehearsal(s, format!("{a}:{b}"), rehearsal);
                }
            }
            s.learn.replace_attempt(attempt);
            if s.learn.take_notes_id == Some(id) {
                s.learn.take_notes = TextEdit::new(&notes);
            }
            practise::refresh_attempts(s);
        },
    );
}

fn open_youtube(s: &mut State, tx: &mut Tx, id: &str, seconds: u64) {
    let mut url = format!("https://youtu.be/{id}");
    if seconds > 0 {
        url.push_str(&format!("?t={seconds}"));
    }
    if let Err(error) = tx.open_url(&url) {
        s.notice = Some(error.to_string());
    }
}

fn open_ytm_search(s: &mut State, tx: &mut Tx, artist: &str, title: &str) {
    let query = format!("{artist} {title}").trim().to_owned();
    let encoded = encode_query(&query);
    let url = format!("https://music.youtube.com/search?q={encoded}");
    if let Err(error) = tx.open_url(&url) {
        s.notice = Some(error.to_string());
    }
}

fn encode_query(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn clock(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

fn parse_position(value: &str) -> Option<u64> {
    let mut parts = value.trim().split(':');
    let first = parts.next()?.parse::<u64>().ok()?;
    parts.enumerate().try_fold(first, |total, (i, part)| {
        let part = part.parse::<u64>().ok()?;
        if i >= 2 || part >= 60 {
            return None;
        }
        total.checked_mul(60)?.checked_add(part)
    })
}

fn track_title(s: &State, id: Option<Id>) -> String {
    let Some(id) = id else {
        return "Track".into();
    };
    s.data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == id))
        .map_or_else(|| format!("Track {id}"), |t| t.name().to_owned())
}

fn track_pair_bpm_key(s: &State, a: Option<Id>, b: Option<Id>) -> String {
    let fa = a.and_then(|id| s.facts.get(&id));
    let fb = b.and_then(|id| s.facts.get(&id));
    let keys = match (
        fa.and_then(|f| f.key.as_deref()),
        fb.and_then(|f| f.key.as_deref()),
    ) {
        (Some(ka), Some(kb)) => Some(format!("{ka} to {kb}")),
        (Some(k), None) | (None, Some(k)) => Some(k.to_owned()),
        (None, None) => None,
    };
    let bpm = fa
        .and_then(|f| f.bpm)
        .or_else(|| fb.and_then(|f| f.bpm))
        .map(|b| format!("{b:.0} BPM"));
    match (keys, bpm) {
        (Some(k), Some(b)) => format!("{k}, {b}"),
        (Some(k), None) => k,
        (None, Some(b)) => b,
        (None, None) => String::new(),
    }
}

fn compact_btn(
    label: &str,
    primary: bool,
    disabled: bool,
    key: String,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let fill = if primary { rb_blue() } else { rb_ctrl() };
    let border = if primary { rb_blue() } else { rb_hi() };
    let fg = if primary { Color::WHITE } else { rb_ink() };
    let body = el()
        .h(24.0)
        .px(10.0)
        .center()
        .radius(4.0)
        .fill(fill)
        .border(1.0, border)
        .opacity(if disabled { 0.45 } else { 1.0 })
        .child(
            text(label)
                .font(TextStyle::new(11.0, if primary { 700.0 } else { 600.0 }))
                .color(fg),
        );
    if disabled {
        body.key(key)
    } else {
        clickable(body, label, key, action)
    }
}

fn left_sidebar(s: &State, k: &Kit) -> El {
    let busy = s.learn.busy || s.learn.loading;
    let url_box = col()
        .padding(10.0)
        .gap(6.0)
        .fill(srgb_color(0x14, 0x14, 0x18))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(
            text("Save a mix or video")
                .font(TextStyle::new(11.0, 600.0))
                .color(rb_dim()),
        )
        .child(
            row()
                .gap(6.0)
                .center_y()
                .child(
                    TextInput::new(&s.learn.url)
                        .placeholder("youtu.be/...")
                        .label("Save a mix or video")
                        .height(26.0)
                        .width(None)
                        .text_style(TextStyle::new(11.0, 500.0))
                        .on_edit(|s: &mut State| &mut s.learn.url)
                        .on_submit(|s, _| add_url(s))
                        .build(k)
                        .key("learn-url")
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(compact_btn(
                    "Save",
                    true,
                    busy || s.learn.url.text.trim().is_empty(),
                    "learn-save-url".into(),
                    add_url,
                )),
        );

    let mut feed = col().min_w(0.0).pb(16.0);
    feed = feed.child(
        text("Saved mixes")
            .font(TextStyle::new(11.0, 600.0))
            .color(rb_dim())
            .px(12.0)
            .pt(10.0)
            .pb(4.0),
    );
    if s.learn.videos().is_empty() {
        feed = feed.child(
            text(if s.learn.loading {
                "Loading..."
            } else {
                "No saved mixes yet"
            })
            .font(TextStyle::new(11.5, 500.0))
            .color(rb_dim())
            .px(12.0)
            .py(6.0),
        );
    } else {
        for v in s.learn.videos() {
            let vid = v.video_id.clone();
            let active = s.learn.selected == Some(SelectedItem::Video(vid.clone()));
            let meta = match v.duration.filter(|d| *d > 0) {
                Some(d) => format!("{} · {}", clock(d), v.channel()),
                None => v.channel().to_owned(),
            };
            feed = feed.child(clickable(
                col()
                    .px(12.0)
                    .py(8.0)
                    .gap(3.0)
                    .fill(if active { rb_ctrl() } else { Color::TRANSPARENT })
                    .hover_fill(rb_ctrl())
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .child(
                        text(&v.title)
                            .font(TextStyle::new(12.0, 600.0))
                            .color(rb_ink())
                            .truncate(),
                    )
                    .child(
                        text(meta)
                            .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                            .color(rb_dim())
                            .truncate(),
                    ),
                &v.title,
                format!("learn-mix-{vid}"),
                move |s| select_video(s, &vid),
            ));
        }
    }

    feed = feed.child(
        text("Your takes")
            .font(TextStyle::new(11.0, 600.0))
            .color(rb_dim())
            .px(12.0)
            .pt(12.0)
            .pb(4.0),
    );
    if s.learn.attempts.is_empty() {
        feed = feed.child(
            text("No recorded takes yet")
                .font(TextStyle::new(11.5, 500.0))
                .color(rb_dim())
                .px(12.0)
                .py(6.0),
        );
    } else {
        for attempt in &s.learn.attempts {
            let id = attempt.id;
            let active = s.learn.selected == Some(SelectedItem::Take(id));
            let title = match (attempt.from_track_id, attempt.to_track_id) {
                (Some(a), Some(b)) => format!("{} to {}", track_title(s, Some(a)), track_title(s, Some(b))),
                (Some(a), None) => track_title(s, Some(a)),
                _ => format!("Take #{id}"),
            };
            let (summary, col_status) = match attempt.rating {
                AttemptRating::Clash => (
                    if attempt.summary.is_empty() { "Low clash" } else { &attempt.summary },
                    rb_red(),
                ),
                AttemptRating::NeedsWork => (
                    if attempt.summary.is_empty() { "Needs work" } else { &attempt.summary },
                    rb_amber(),
                ),
                AttemptRating::Landed => (
                    if attempt.summary.is_empty() { "Landed" } else { &attempt.summary },
                    rb_green(),
                ),
                AttemptRating::Unrated => (
                    if attempt.summary.is_empty() { "Recorded" } else { &attempt.summary },
                    rb_dim(),
                ),
            };
            feed = feed.child(clickable(
                col()
                    .px(12.0)
                    .py(8.0)
                    .gap(3.0)
                    .fill(if active { rb_ctrl() } else { Color::TRANSPARENT })
                    .hover_fill(rb_ctrl())
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .child(
                        text(title.clone())
                            .font(TextStyle::new(12.0, 600.0))
                            .color(rb_ink())
                            .truncate(),
                    )
                    .child(
                        text(summary)
                            .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                            .color(col_status)
                            .truncate(),
                    ),
                title,
                format!("learn-take-{id}"),
                move |s| select_take(s, id),
            ));
        }
    }

    col()
        .w(244.0)
        .min_h(0.0)
        .fill(rb_bg())
        .child(url_box)
        .child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(feed))
}

fn ab_toggle(label_a: &str, label_b: &str, current: AbMode) -> El {
    row()
        .h(24.0)
        .padding(2.0)
        .gap(2.0)
        .radius(6.0)
        .fill(rb_bg())
        .border(1.0, rb_line())
        .child(clickable(
            el().h(20.0)
                .px(9.0)
                .center()
                .radius(4.0)
                .fill(if current == AbMode::A {
                    rb_ctrl()
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(label_a)
                        .font(TextStyle::new(11.0, 600.0))
                        .color(if current == AbMode::A { rb_ink() } else { rb_dim() }),
                ),
            label_a,
            "learn-ab-a",
            |s| s.learn.ab_mode = AbMode::A,
        ))
        .child(clickable(
            el().h(20.0)
                .px(9.0)
                .center()
                .radius(4.0)
                .fill(if current == AbMode::B {
                    rb_ctrl()
                } else {
                    Color::TRANSPARENT
                })
                .child(
                    text(label_b)
                        .font(TextStyle::new(11.0, 600.0))
                        .color(if current == AbMode::B { rb_ink() } else { rb_dim() }),
                ),
            label_b,
            "learn-ab-b",
            |s| s.learn.ab_mode = AbMode::B,
        ))
}

fn dual_study_waves(
    s: &State,
    lane1_label: String,
    lane2_label: String,
    track1: Option<Id>,
    track2: Option<Id>,
    ab: AbMode,
) -> El {
    let a1 = track1.and_then(|id| s.learn.analyses.get(&id).cloned());
    let a2 = track2.and_then(|id| s.learn.analyses.get(&id).cloned());
    let ov1 = track1.and_then(|id| s.overviews.get(&id).cloned());
    let ov2 = track2.and_then(|id| s.overviews.get(&id).cloned());
    let bpm1 = track1
        .and_then(|id| s.facts.get(&id))
        .and_then(|f| f.bpm)
        .unwrap_or(128.0);
    let bpm2 = track2
        .and_then(|id| s.facts.get(&id))
        .and_then(|f| f.bpm)
        .unwrap_or(bpm1);
    let dur1 = track1
        .and_then(|id| s.data.as_ref()?.tracks.iter().find(|t| t.id == id))
        .and_then(|t| t.duration)
        .unwrap_or(180.0);
    let dur2 = track2
        .and_then(|id| s.data.as_ref()?.tracks.iter().find(|t| t.id == id))
        .and_then(|t| t.duration)
        .unwrap_or(180.0);
    let pos1 = (dur1 * 0.44).clamp(16.0, dur1.max(16.0));
    let pos2 = (dur2 * 0.16).clamp(8.0, dur2.max(8.0));

    let curve1 = match ab {
        AbMode::A => (
            vec![[0.0, 0.88], [0.54, 0.88], [0.59, 0.10], [1.0, 0.10]],
            rb_red(),
        ),
        AbMode::B => (
            vec![[0.0, 0.88], [0.30, 0.88], [0.34, 0.08], [1.0, 0.08]],
            rb_green(),
        ),
    };
    let target1 = vec![[0.0, 0.88], [0.30, 0.88], [0.34, 0.08], [1.0, 0.08]];
    let curve2 = (
        vec![[0.0, 0.12], [0.26, 0.86], [0.56, 0.90], [1.0, 0.90]],
        rb_blue(),
    );

    let lane_badge = |label: String| {
        el().px(6.0)
            .py(2.0)
            .radius(3.0)
            .fill(Color::BLACK.alpha(0.75))
            .pin(Some(10.0), Some(5.0), None, None)
            .child(
                text(label)
                    .font(TextStyle::new(11.0, 700.0))
                    .color(rb_ink()),
            )
    };

    let lane_w = if s.learn.wave_width > 100.0 {
        s.learn.wave_width
    } else {
        960.0
    };
    col()
        .w_full()
        .fill(rb_black())
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .on_layout(|s: &mut State, rect| {
            if rect[2] > 100.0 {
                s.learn.wave_width = rect[2];
            }
        })
        .child(
            el().w_full()
                .h(78.0)
                .child(zoomed_wave_lane(
                    a1,
                    ov1,
                    pos1,
                    dur1,
                    bpm1,
                    78.0,
                    lane_w,
                    Some(curve1),
                    Some(target1),
                ))
                .child(lane_badge(lane1_label)),
        )
        .child(
            el().w_full()
                .h(78.0)
                .border_sides([1.0, 0.0, 0.0, 0.0], Color::WHITE.alpha(0.08))
                .child(zoomed_wave_lane(
                    a2,
                    ov2,
                    pos2,
                    dur2,
                    bpm2,
                    78.0,
                    lane_w,
                    Some(curve2),
                    None,
                ))
                .child(lane_badge(lane2_label)),
        )
}

fn note_strip(note: String, meta: String) -> El {
    row()
        .h(32.0)
        .px(14.0)
        .fill(rb_strip())
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            text(note)
                .font(TextStyle::new(11.5, 600.0))
                .color(rb_sec())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(
            text(meta)
                .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                .color(rb_dim()),
        )
}

fn mix_study_pane(s: &State, v: &Video, k: &Kit) -> El {
    let busy = s.learn.busy || s.learn.loading || s.learn.decomposing;
    let vid = v.video_id.clone();
    let segments = s
        .learn
        .mix_decompositions
        .get(&vid)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let seg_idx = s.learn.selected_segment.min(segments.len().saturating_sub(1));
    let cur_seg = segments.get(seg_idx);
    let next_seg = segments.get(seg_idx + 1);

    let first_pair = cur_seg
        .and_then(|a| a.matched_track_id)
        .map(|d1| (d1, next_seg.and_then(|b| b.matched_track_id)))
        .or_else(|| {
            let mut matched = segments.iter().filter_map(|seg| seg.matched_track_id);
            let d1 = matched.next()?;
            Some((d1, matched.next()))
        });
    let pair_bars = cur_seg
        .and_then(|seg| seg.transition_bars)
        .or_else(|| next_seg.and_then(|seg| seg.transition_bars))
        .unwrap_or(16);
    let pair_preset = cur_seg
        .map(|seg| seg.transition_kind.clone())
        .filter(|t| !t.is_empty())
        .or_else(|| {
            next_seg
                .map(|seg| seg.transition_kind.clone())
                .filter(|t| !t.is_empty())
        });

    let vid_break = vid.clone();
    let vid_send = vid.clone();
    let title_send = v.title.clone();
    let vid_yt = vid.clone();
    let yt_pos = v.position.saturating_sub(3);
    let vid_rem = vid.clone();
    let confirming = s.learn.confirm_remove.as_deref() == Some(vid.as_str());
    let ask_prompt = if segments.is_empty() {
        "Decompose selected mix and match tracks to my library"
    } else {
        "Analyze the transitions in this mix and suggest which pair to drill first"
    };

    let mut hdr_actions = row()
        .center_y()
        .gap(6.0)
        .child(ab_toggle("Original", "Your library", s.learn.ab_mode))
        .child(compact_btn(
            "Ask Agent",
            false,
            false,
            "learn-mix-ask-agent".into(),
            move |s| agent::open_with_prompt(s, ask_prompt, None),
        ))
        .child(compact_btn(
            if s.learn.decomposing {
                "Breaking down..."
            } else {
                "Break Down"
            },
            false,
            busy,
            "learn-breakdown".into(),
            move |s| break_down_mix(s, vid_break.clone()),
        ))
        .child(compact_btn(
            "Send to Set",
            false,
            busy || segments.is_empty(),
            "learn-send-set".into(),
            move |s| send_mix_to_set(s, vid_send.clone(), title_send.clone()),
        ))
        .child(compact_btn(
            "Open on FLX4",
            true,
            first_pair.is_none(),
            "learn-open-flx4".into(),
            move |s| {
                if let Some((d1, d2)) = first_pair {
                    practise::open_pair_on_flx4(s, d1, d2, pair_preset.clone(), pair_bars);
                }
            },
        ))
        .child(
            el().h(24.0)
                .px(8.0)
                .center()
                .radius(4.0)
                .fill(rb_well())
                .border(1.0, rb_line())
                .hover_fill(rb_ctrl())
                .label("Open on YouTube")
                .key("learn-open-yt")
                .on_press_tx(move |s, tx| open_youtube(s, tx, &vid_yt, yt_pos))
                .child(
                    text("YouTube")
                        .font(TextStyle::new(10.5, 600.0))
                        .color(rb_sec()),
                ),
        );

    if confirming {
        let vid_confirm = vid.clone();
        hdr_actions = hdr_actions
            .child(compact_btn(
                "Confirm remove",
                false,
                busy,
                "learn-confirm-rm".into(),
                move |s| remove_video(s, vid_confirm.clone()),
            ))
            .child(compact_btn(
                "Cancel",
                false,
                false,
                "learn-cancel-rm".into(),
                |s| s.learn.confirm_remove = None,
            ));
    } else {
        hdr_actions = hdr_actions.child(compact_btn(
            "Remove",
            false,
            busy,
            "learn-rm".into(),
            move |s| s.learn.confirm_remove = Some(vid_rem.clone()),
        ));
    }

    let study_hdr = row()
        .min_h(40.0)
        .px(14.0)
        .py(6.0)
        .fill(srgb_color(0x16, 0x16, 0x1b))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            text(&v.title)
                .font(TextStyle::new(13.0, 700.0))
                .color(rb_ink())
                .truncate()
                .grow(1.0)
                .min_w(0.0),
        )
        .child(hdr_actions);

    let lane1_label = cur_seg
        .map(|seg| seg.title.clone())
        .unwrap_or_else(|| v.title.clone());
    let lane2_label = next_seg
        .map(|seg| seg.title.clone())
        .unwrap_or_else(|| "Next track".into());
    let lane1_id = cur_seg.and_then(|seg| seg.matched_track_id);
    let lane2_id = next_seg.and_then(|seg| seg.matched_track_id);

    let note_text = cur_seg
        .filter(|seg| !seg.coaching_note.is_empty())
        .map(|seg| seg.coaching_note.clone())
        .or_else(|| {
            next_seg
                .filter(|seg| !seg.coaching_note.is_empty())
                .map(|seg| seg.coaching_note.clone())
        })
        .unwrap_or_else(|| {
            if segments.is_empty() {
                "Click Break Down to pull timestamped tracks and match them to your library.".into()
            } else {
                "Pick any track below to load it onto Deck 1 or Deck 2.".into()
            }
        });
    let pair_meta = track_pair_bpm_key(s, lane1_id, lane2_id);

    let mut lower = col().min_w(0.0).pb(24.0);
    if !segments.is_empty() {
        let th = row()
            .h(28.0)
            .px(14.0)
            .gap(12.0)
            .center_y()
            .fill(srgb_color(0x15, 0x15, 0x19))
            .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
            .child(text("Time").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(52.0))
            .child(text("Track").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.5).min_w(0.0))
            .child(text("Transition").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(144.0))
            .child(text("Library").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(86.0))
            .child(el().w(220.0));
        lower = lower.child(th);

        for (i, seg) in segments.iter().enumerate() {
            let selected = i == seg_idx;
            let matched_id = seg.matched_track_id;
            let transition = if seg.transition_kind.is_empty() {
                "—".into()
            } else {
                seg.transition_kind.clone()
            };
            let lib_label = if matched_id.is_some() {
                "In library"
            } else {
                "Missing"
            };
            let lib_col = if matched_id.is_some() {
                rb_green()
            } else {
                rb_amber()
            };
            let artist_search = seg.artist.clone();
            let title_search = seg.title.clone();
            let action_el = if let Some(track_id) = matched_id {
                let in_set = set::contains_track(s, track_id);
                row()
                    .w(220.0)
                    .gap(4.0)
                    .justify_end()
                    .child(compact_btn(
                        "Load 1",
                        false,
                        false,
                        format!("seg-l1-{i}"),
                        move |s| practise::load_and_open(s, Deck::One, track_id, None),
                    ))
                    .child(compact_btn(
                        "Load 2",
                        false,
                        false,
                        format!("seg-l2-{i}"),
                        move |s| practise::load_and_open(s, Deck::Two, track_id, None),
                    ))
                    .child(compact_btn(
                        if in_set { "In Set" } else { "Add to Set" },
                        false,
                        in_set,
                        format!("seg-set-{i}"),
                        move |s| {
                            set::add_track(s, track_id);
                            s.notice = Some("Added to active set".into());
                        },
                    ))
            } else {
                row().w(220.0).justify_end().child(
                    el().h(24.0)
                        .px(10.0)
                        .center()
                        .radius(4.0)
                        .fill(rb_blue())
                        .label("Get Track")
                        .key(format!("seg-get-{i}"))
                        .on_press_tx(move |s, tx| {
                            open_ytm_search(s, tx, &artist_search, &title_search)
                        })
                        .child(
                            text("Get Track")
                                .font(TextStyle::new(11.0, 700.0))
                                .color(Color::WHITE),
                        ),
                )
            };

            lower = lower.child(
                row()
                    .px(14.0)
                    .py(8.0)
                    .gap(12.0)
                    .center_y()
                    .fill(if selected { rb_sel() } else { Color::TRANSPARENT })
                    .hover_fill(if selected { rb_sel() } else { rb_ctrl().alpha(0.5) })
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .on_press(move |s: &mut State| {
                        s.learn.selected_segment = i;
                        ensure_selected_analyses(s);
                    })
                    .child(
                        text(clock(seg.start_sec.max(0.0) as u64))
                            .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                            .color(rb_sec())
                            .w(52.0),
                    )
                    .child(
                        col()
                            .grow(1.5)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(&seg.title)
                                    .font(TextStyle::new(12.0, 650.0))
                                    .color(rb_ink())
                                    .truncate(),
                            )
                            .child(
                                text(&seg.artist)
                                    .font(TextStyle::new(11.0, 500.0))
                                    .color(rb_sec())
                                    .truncate(),
                            ),
                    )
                    .child(
                        text(transition)
                            .font(TextStyle::new(11.5, 500.0))
                            .color(rb_sec())
                            .w(144.0)
                            .truncate(),
                    )
                    .child(
                        text(lib_label)
                            .font(TextStyle::new(11.5, 650.0))
                            .color(lib_col)
                            .w(86.0),
                    )
                    .child(action_el),
            );
        }
    } else {
        let vid_bd = vid.clone();
        let vid_ref = vid.clone();
        lower = lower.child(
            row()
                .px(14.0)
                .py(12.0)
                .gap(10.0)
                .center_y()
                .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
                .child(
                    text("No tracklist breakdown yet.")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(rb_sec())
                        .grow(1.0),
                )
                .child(compact_btn(
                    "Refresh chapters",
                    false,
                    busy,
                    "learn-refresh-ch".into(),
                    move |s| refresh_video(s, &vid_ref),
                ))
                .child(compact_btn(
                    "Break Down",
                    true,
                    busy,
                    "learn-empty-bd".into(),
                    move |s| break_down_mix(s, vid_bd.clone()),
                )),
        );

        if !v.chapters.is_empty() {
            let mut ch_col = col().px(14.0).pt(12.0).gap(4.0).child(
                text("Chapters")
                    .font(TextStyle::new(11.5, 650.0))
                    .color(rb_dim()),
            );
            for (i, ch) in v.chapters.iter().enumerate() {
                let start = ch.start;
                let vid_ch = vid.clone();
                ch_col = ch_col.child(
                    row()
                        .key(format!("learn-ch-{i}"))
                        .gap(12.0)
                        .center_y()
                        .py(6.0)
                        .px(8.0)
                        .radius(4.0)
                        .hover_fill(rb_ctrl())
                        .on_press_tx(move |s, tx| open_youtube(s, tx, &vid_ch, start))
                        .child(
                            text(clock(start))
                                .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                                .color(rb_dim())
                                .w(52.0),
                        )
                        .child(
                            text(&ch.title)
                                .font(TextStyle::new(12.0, 500.0))
                                .color(rb_ink())
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                );
            }
            lower = lower.child(ch_col);
        }
    }

    let vid_status = vid.clone();
    let status_ctrl = SegmentedControl::new(
        &["To watch", "Watching", "Done", "Skipped"],
        Status::OPTIONS.iter().position(|st| *st == v.status),
    )
    .label("Status")
    .fit()
    .on_pick(move |s: &mut State, i, _| {
        patch_video(
            s,
            &vid_status,
            LearnPatch {
                status: Some(Status::OPTIONS[i]),
                ..LearnPatch::default()
            },
        );
    })
    .build(k)
    .key("learn-video-status");

    let parsed_pos = parse_position(&s.learn.video_position.text);
    let vid_pos = vid.clone();
    let vid_notes = vid.clone();
    let notes_dirty = s.learn.video_notes.text != v.notes;

    lower = lower.child(
        col()
            .px(14.0)
            .pt(14.0)
            .gap(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], rb_line())
            .child(
                row()
                    .gap(12.0)
                    .center_y()
                    .flex_wrap()
                    .child(status_ctrl)
                    .child(
                        row()
                            .gap(6.0)
                            .center_y()
                            .child(
                                TextInput::new(&s.learn.video_position)
                                    .label("Position")
                                    .placeholder("0:00")
                                    .height(26.0)
                                    .width(Some(88.0))
                                    .invalid(parsed_pos.is_none())
                                    .on_edit(|s: &mut State| &mut s.learn.video_position)
                                    .build(k)
                                    .key(format!("learn-pos-{vid}")),
                            )
                            .child(compact_btn(
                                "Save time",
                                false,
                                busy || parsed_pos.is_none_or(|p| p == v.position),
                                "learn-save-pos".into(),
                                move |s| {
                                    if let Some(p) = parsed_pos {
                                        patch_video(
                                            s,
                                            &vid_pos,
                                            LearnPatch {
                                                position: Some(p),
                                                ..LearnPatch::default()
                                            },
                                        );
                                    }
                                },
                            )),
                    ),
            )
            .child(
                col()
                    .gap(6.0)
                    .child(
                        text("Notes")
                            .font(TextStyle::new(11.5, 600.0))
                            .color(rb_dim()),
                    )
                    .child(
                        TextArea::new(&s.learn.video_notes)
                            .rows(4)
                            .width(None)
                            .label("Notes")
                            .placeholder("Paste timestamps or transition notes...")
                            .on_edit(|s: &mut State| &mut s.learn.video_notes)
                            .build(k)
                            .key(format!("learn-vnotes-{vid}")),
                    )
                    .child(
                        row().child(
                            Button::new("Save notes")
                                .variant(ButtonVariant::Neutral)
                                .disabled(busy || !notes_dirty)
                                .on_press(move |s: &mut State| {
                                    let text = s.learn.video_notes.text.clone();
                                    patch_video(
                                        s,
                                        &vid_notes,
                                        LearnPatch {
                                            notes: Some(text),
                                            ..LearnPatch::default()
                                        },
                                    );
                                })
                                .build(k)
                                .key("learn-save-vnotes"),
                        ),
                    ),
            ),
    );

    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(rb_bg())
        .child(study_hdr)
        .child(dual_study_waves(
            s,
            lane1_label,
            lane2_label,
            lane1_id,
            lane2_id,
            s.learn.ab_mode,
        ))
        .child(note_strip(note_text, pair_meta))
        .child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(lower))
}

fn format_event_kind(kind: &str) -> &'static str {
    match kind {
        "play" => "Play",
        "pause" | "stop" => "Pause",
        "eq_low" => "Low EQ",
        "fader" | "channel_fader" => "Fader",
        "crossfader" | "xfade" => "Crossfader",
        "mark" => "Flagged bar",
        _ => "Control",
    }
}

fn take_study_pane(s: &State, attempt: &Attempt, k: &Kit) -> El {
    let id = attempt.id;
    let d1 = attempt.from_track_id;
    let d2 = attempt.to_track_id;
    let t1 = track_title(s, d1);
    let t2 = track_title(s, d2);
    let title = if d2.is_some() {
        format!("{t1} to {t2}")
    } else {
        t1.clone()
    };

    let (badge_label, badge_tone) = match attempt.rating {
        AttemptRating::Landed => ("Landed", Tone::Ok),
        AttemptRating::NeedsWork => ("Needs work", Tone::Accent),
        AttemptRating::Clash => ("Clash", Tone::Danger),
        AttemptRating::Unrated => ("Recorded", Tone::Neutral),
    };
    let study_hdr = row()
        .min_h(40.0)
        .px(14.0)
        .py(6.0)
        .fill(srgb_color(0x16, 0x16, 0x1b))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(title)
                        .font(TextStyle::new(13.0, 700.0))
                        .color(rb_ink())
                        .truncate()
                        .shrink(),
                )
                .child(chip(badge_label, badge_tone)),
        )
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(ab_toggle("Your take", "Bar-5 cut", s.learn.ab_mode))
                .child(compact_btn(
                    "Ask Agent",
                    false,
                    false,
                    "learn-take-ask-agent".into(),
                    |s| agent::open_with_prompt(
                        s,
                        "Review this practice take and tell me what to adjust on the next run",
                        None,
                    ),
                ))
                .child(compact_btn(
                    "Open on FLX4",
                    true,
                    d1.is_none(),
                    "take-open-flx4".into(),
                    move |s| {
                        if let Some(d1) = d1 {
                            practise::open_pair_on_flx4(s, d1, d2, None, 16);
                        }
                    },
                )),
        );

    let note_text = if attempt.summary.is_empty() {
        "Run this pair again on your decks to refine the swap.".into()
    } else {
        attempt.summary.clone()
    };
    let meta = track_pair_bpm_key(s, d1, d2);

    let events = s
        .learn
        .attempt_events
        .get(&id)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let ratings = [
        (AttemptRating::Landed, "Landed", rb_green()),
        (AttemptRating::NeedsWork, "Needs work", rb_amber()),
        (AttemptRating::Clash, "Clash", rb_red()),
    ];
    let mut rating_row = row().gap(6.0).center_y().child(
        text("Rating")
            .font(TextStyle::new(11.5, 600.0))
            .color(rb_dim()),
    );
    for (r, label, accent) in ratings {
        let active = attempt.rating == r;
        rating_row = rating_row.child(clickable(
            el().h(24.0)
                .px(10.0)
                .center()
                .radius(4.0)
                .fill(if active { accent.alpha(0.22) } else { rb_ctrl() })
                .border(1.0, if active { accent } else { rb_line() })
                .child(
                    text(label)
                        .font(TextStyle::new(11.0, 650.0))
                        .color(if active { accent } else { rb_sec() }),
                ),
            label,
            format!("take-rate-{id}-{}", r.as_str()),
            move |s| update_take(s, id, Some(r), None),
        ));
    }

    let mut timeline = col().min_w(0.0);
    timeline = timeline.child(
        row()
            .h(28.0)
            .px(14.0)
            .gap(12.0)
            .center_y()
            .fill(srgb_color(0x15, 0x15, 0x19))
            .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
            .child(text("Bar").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(56.0))
            .child(text("Deck").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(64.0))
            .child(text("Move").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.0))
            .child(text("Level").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(72.0)),
    );
    if events.is_empty() {
        timeline = timeline.child(
            text("No deck moves saved on this take.")
                .font(TextStyle::new(12.0, 500.0))
                .color(rb_dim())
                .px(14.0)
                .py(12.0),
        );
    } else {
        for ev in events.iter().take(48) {
            let bar_lbl = ev
                .bar
                .map_or_else(|| format!("{:.1}s", ev.time_sec), |b| format!("Bar {:.1}", b));
            let deck_lbl = match ev.deck {
                1 => "Deck 1",
                2 => "Deck 2",
                _ => "Mixer",
            };
            let val_lbl = format!("{}%", (ev.value * 100.0).round() as i32);
            timeline = timeline.child(
                row()
                    .px(14.0)
                    .py(6.0)
                    .gap(12.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .child(
                        text(bar_lbl)
                            .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                            .color(rb_sec())
                            .w(56.0),
                    )
                    .child(
                        text(deck_lbl)
                            .font(TextStyle::new(11.5, 600.0))
                            .color(rb_ink())
                            .w(64.0),
                    )
                    .child(
                        text(format_event_kind(&ev.kind))
                            .font(TextStyle::new(11.5, 500.0))
                            .color(rb_sec())
                            .grow(1.0),
                    )
                    .child(
                        text(val_lbl)
                            .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                            .color(rb_dim())
                            .w(72.0),
                    ),
            );
        }
    }

    let notes_dirty = s.learn.take_notes.text != attempt.notes;
    let notes_box = col()
        .px(14.0)
        .py(14.0)
        .gap(10.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], rb_line())
        .child(rating_row)
        .child(
            TextArea::new(&s.learn.take_notes)
                .rows(4)
                .width(None)
                .label("Take notes")
                .placeholder("What to adjust on the next run...")
                .on_edit(|s: &mut State| &mut s.learn.take_notes)
                .build(k)
                .key(format!("take-notes-{id}")),
        )
        .child(
            row().child(
                Button::new("Save notes")
                    .variant(ButtonVariant::Neutral)
                    .disabled(s.learn.busy || !notes_dirty)
                    .on_press(move |s: &mut State| {
                        let notes = s.learn.take_notes.text.clone();
                        update_take(s, id, None, Some(notes));
                    })
                    .build(k)
                    .key("take-save-notes"),
            ),
        );

    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(rb_bg())
        .child(study_hdr)
        .child(dual_study_waves(
            s,
            format!("Deck 1: {t1}"),
            format!("Deck 2: {t2}"),
            d1,
            d2,
            s.learn.ab_mode,
        ))
        .child(note_strip(note_text, meta))
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(timeline)
                .child(notes_box),
        )
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let right = match &s.learn.selected {
        Some(SelectedItem::Video(id)) => {
            if let Some(video) = s.learn.videos().iter().find(|v| v.video_id == *id) {
                mix_study_pane(s, video, k)
            } else {
                empty_study_pane()
            }
        }
        Some(SelectedItem::Take(id)) => {
            if let Some(attempt) = s.learn.attempts.iter().find(|a| a.id == *id) {
                take_study_pane(s, attempt, k)
            } else {
                empty_study_pane()
            }
        }
        None => empty_study_pane(),
    };

    row()
        .key("learn-view")
        .grow(1.0)
        .min_h(0.0)
        .gap(1.0)
        .fill(rb_gap())
        .child(left_sidebar(s, k))
        .child(right)
}

fn empty_study_pane() -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(rb_bg())
        .center()
        .gap(8.0)
        .child(
            text("Save a mix or record a take")
                .font(TextStyle::new(16.0, 650.0))
                .color(rb_ink()),
        )
        .child(
            text("Paste a YouTube link on the left, or hit Rec Take in Practice.")
                .font(TextStyle::new(12.5, 500.0))
                .color(rb_dim()),
        )
}
