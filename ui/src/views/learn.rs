pub(crate) mod challenge;
mod video;

use std::collections::{HashMap, HashSet};
use audio::{ClipPlan, MixPlan, StudioEngine};

use analyze::DecomposeOptions;
use backend::practice::{Attempt, AttemptEvent, AttemptRating, MixSegment};
use backend::prep::Rehearsal;
use backend::{
    AddedVideo as Added, Backend, Id, LearnKind as Kind, LearnPatch, LearnQueue as Queue,
    LearnStatus as Status, LearnVideo as Video,
};
use midi::Deck;
use rune::{
    Color, El, Shape, canvas_with, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextArea, TextInput};

use crate::agent::{self, LearnContext, TakeContext};
use crate::views::practise::{
    self, rb_amber, rb_bg, rb_black, rb_ctrl, rb_dim, rb_gap, rb_green, rb_hi, rb_ink,
    rb_line, rb_sec, rb_sel, rb_strip, rb_well, srgb_color, control,
};
use crate::views::set;
use crate::{State, Tab, clickable, switch_tab};

#[derive(Clone, PartialEq, Eq)]
enum SelectedItem {
    Video(String),
    Take(i64),
}

#[derive(Default)]
pub(crate) struct LearnState {
    game: challenge::Challenge,
    lessons: Vec<backend::lessons::Lesson>,
    techniques: bool,
    images: HashMap<String,Option<rune::Image>>,
    video: video::Player,
    details: bool,
    queue: Option<Queue>,
    loading: bool,
    busy: bool,
    decomposing: bool,
    url: TextEdit,
    selected: Option<SelectedItem>,
    pub(crate) playback: Option<StudioEngine>,
    takes: bool,
    waveform: Option<(f64, std::sync::Arc<Vec<f32>>)>,
    mix_decompositions: HashMap<String, Vec<MixSegment>>,
    attempts: Vec<Attempt>,
    attempts_loading: bool,
    attempt_events: HashMap<i64, Vec<AttemptEvent>>,
    loading_events: HashSet<i64>,
    video_notes: TextEdit,
    video_notes_id: Option<String>,
    video_position: TextEdit,
    confirm_remove: Option<String>,
    take_notes: TextEdit,
    take_notes_id: Option<i64>,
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
    if !s.learn.game.study {
        return challenge::context(s).map(LearnContext::Lesson);
    }
    match s.learn.selected.as_ref()? {
        SelectedItem::Video(id) => {
            let video = s.learn.videos().iter().find(|v| v.video_id == *id)?;
            Some(LearnContext::Video {
                video_id: id.clone(),
                title: video.title.clone(),
                channel: video.channel.clone().unwrap_or_default(),
                moment: parse_position(&s.learn.video_position.text).unwrap_or(video.position),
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

pub(crate) fn generated(s: &mut State, key: String) {
    s.request(Backend::lessons, move |s, result| {
        let Ok(lessons) = result else { return };
        let Some(lesson) = lessons.iter().find(|l| l.key == key).cloned() else { return };
        s.learn.lessons = lessons;
        if s.tab == Tab::Learn && s.learn.game.study
            && s.learn.selected == lesson.video_id.clone().map(SelectedItem::Video)
        {
            s.learn.techniques = false;
            s.agent.open = false;
            challenge::choose(s, lesson);
        } else {
            s.notice = Some("Lesson saved in Learn.".into());
        }
    });
}

pub(crate) fn on_open(s: &mut State) {
    set::ensure_loaded(s);
    challenge::open(s);
    s.request(Backend::lessons, |s, result| match result {
        Ok(lessons) => { s.learn.lessons=lessons; challenge::resume(s); }
        Err(e) => s.notice=Some(e),
    });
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
                s.learn.attempts = attempts.into_iter().filter(|a| a.ended_at.is_some()).collect();
                ensure_selection(s);
                sync_selected_take_notes(s);
            }
        },
    );
}

pub(crate) fn open_take(s: &mut State, attempt_id: i64) {
    switch_tab(s, Tab::Learn);
    s.learn.game.study = true;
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
    if s.learn.takes {
        let id = s.learn.attempts.first().map(|a| a.id);
        if let Some(id) = id { select_take(s, id); } else { s.learn.selected = None; }
    } else if let Some(video) = s.learn.videos().first() {
        let id = video.video_id.clone();
        select_video(s, &id);
    } else if !s.learn.loading && s.learn.queue.is_some() && let Some(attempt) = s.learn.attempts.first() {
        let id = attempt.id;
        select_take(s, id);
    } else {
        s.learn.selected = None;
    }
}

fn select_video(s: &mut State, video_id: &str) {
    s.learn.selected = Some(SelectedItem::Video(video_id.to_owned()));
    s.learn.details=false;
    s.learn.techniques=false;
    if s.learn.game.study { video::cancel(s); }
    s.learn.takes = false;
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
}

fn select_take(s: &mut State, attempt_id: i64) {
    s.learn.selected = Some(SelectedItem::Take(attempt_id));
    if s.learn.game.study { video::cancel(s); }
    s.learn.waveform = None;
    s.learn.takes = true;
    s.learn.confirm_remove = None;
    if let Some(attempt) = s.learn.attempts.iter().find(|a| a.id == attempt_id) {
        s.learn.take_notes = TextEdit::new(&attempt.notes);
        s.learn.take_notes_id = Some(attempt.id);
    }
    ensure_attempt_events(s, attempt_id);
}

fn ensure_attempt_events(s: &mut State, attempt_id: i64) {
    if !s.learn.loading_events.insert(attempt_id) {
        return;
    }
    s.request(
        move |backend| {
            let take = backend.get_attempt(attempt_id)?;
            let waveform = take.as_ref().and_then(|(a,_)| a.wav_path.as_deref())
                .and_then(|path| audio::live::take_peaks(std::path::Path::new(path)).ok());
            Ok((take, waveform))
        },
        move |s, result| {
            s.learn.loading_events.remove(&attempt_id);
            if let Ok((Some((attempt, events)), waveform)) = result {
                if s.learn.selected == Some(SelectedItem::Take(attempt_id)) {
                    s.learn.waveform = waveform.map(|(secs, points)| (secs, std::sync::Arc::new(points)));
                }
                s.learn.replace_attempt(attempt);
                s.learn.attempt_events.insert(attempt_id, events);
                sync_selected_take_notes(s);
            }
        },
    );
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
            s.learn.lessons.retain(|l| l.video_id.as_ref()!=Some(&id));
            challenge::removed(s,&id);
            s.learn.confirm_remove = None;
            if s.learn.selected == Some(SelectedItem::Video(id)) {
                video::cancel(s);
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
        move |backend| {
            let v = backend.learn_queue()?.videos.into_iter().find(|v|v.video_id==vid);
            if v.is_some_and(|v|v.chapters.is_empty() && v.notes.trim().is_empty()) {
                backend.learn_refresh(&vid)?;
            }
            analyze::decompose_mix(backend, &vid, &DecomposeOptions::default())
        },
        move |s, result| {
            s.learn.decomposing = false;
            match result {
                Ok(segments) => {
                    refresh_queue(s);
                    let count = segments.len();
                    s.learn.mix_decompositions.insert(video_id.clone(), segments);
                    s.notice = Some(if count == 0 {
                        "No timestamped tracks found in chapters or notes.".into()
                    } else {
                        let matched = s.learn.mix_decompositions[&video_id].iter().filter(|s| s.matched_track_id.is_some()).count();
                        format!("{count} timestamps   ·   {matched} library matches")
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
            if let (Some(a), Some(b)) = (attempt.from_track_id, attempt.to_track_id)
                && set::draft(s).map(|d| &d.set_id) == attempt.set_id.as_ref()
            {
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
    let fill = if primary { crate::ACCENT } else { rb_ctrl() };
    let border = if primary { crate::ACCENT } else { rb_hi() };
    let fg = if primary { rb_black() } else { rb_ink() };
    let body = el()
        .h(29.0)
        .px(10.0)
        .center()
        .radius(4.0)
        .fill(fill)
        .border(1.0, border)
        .opacity(if disabled { 0.45 } else { 1.0 })
        .child(
            text(label)
                .font(TextStyle::new(12.0, if primary { 700.0 } else { 600.0 }))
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
    let url_box = col().px(12.0).pb(12.0)
        .child(row().gap(6.0).center_y().child(
                    TextInput::new(&s.learn.url)
                        .placeholder("Paste a YouTube link")
                        .label("Save a mix or video")
                        .height(29.0)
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
    if !s.learn.takes {
        if s.learn.videos().is_empty() {
            feed=feed.child(text(if s.learn.loading {"Loading…"} else {"Paste a link above to save a video."}).color(rb_sec()).px(12.0).py(18.0));
        } else {
            feed=feed.growth(rune::GrowthSpec::default()).virtual_rows(s.learn.videos().len(), 82.0,
                |s:&State,i| format!("learn-mix-{}",s.learn.videos()[i].video_id).into(),
                |s:&State,i| {
                    let v=&s.learn.videos()[i];
                    let vid=v.video_id.clone();
                    let active=s.learn.selected==Some(SelectedItem::Video(vid.clone()));
                    let meta = match v.duration.filter(|d|*d>0) {
                        Some(d)=>format!("{}   ·   {}",clock(d),v.channel()),None=>v.channel().to_owned()
                    };
                    clickable(row().h(82.0).px(12.0).gap(12.0).center_y()
                        .fill(if active {crate::CONTROL} else {Color::TRANSPARENT})
                        .hover_fill(crate::RAISED)
                        .child(video::poster(s,&vid,96.0,54.0))
                        .child(col().grow(1.0).min_w(0.0).gap(4.0)
                            .child(text(&v.title).font(TextStyle::new(13.0,650.0)).color(if active {crate::ACCENT} else {rb_ink()}).truncate())
                            .child(text(meta).font(TextStyle::new(11.5,500.0)).color(rb_sec()).truncate())),
                        &v.title,format!("video-{vid}"),move |s|select_video(s,&vid))
                });
        }
    } else {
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
            let summary = if attempt.rating == AttemptRating::Landed {
                format!("Take {id}    /    Kept")
            } else {
                format!("Take {id}")
            };
            feed = feed.child(clickable(
                col()
                    .px(12.0)
                    .py(12.0)
                    .gap(4.0)
                    .fill(if active { crate::ACCENT.alpha(0.12) } else { Color::TRANSPARENT })
                    .border_sides([0.0, 0.0, 0.0, 3.0], if active { crate::ACCENT } else { Color::TRANSPARENT })
                    .hover_fill(rb_ctrl())
                    .child(
                        text(title.clone())
                            .font(TextStyle::new(12.0, 600.0))
                            .color(rb_ink())
                            .truncate(),
                    )
                    .child(
                        text(summary)
                            .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                            .color(rb_dim())
                            .truncate(),
                    ),
                title,
                format!("learn-take-{id}"),
                move |s| select_take(s, id),
            ));
        }
    }

    }
    let mut sidebar = col().w(326.0).pt(12.0).min_h(0.0).fill(crate::SURFACE);
    if !s.learn.takes { sidebar = sidebar.child(url_box); }
    sidebar.child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(feed))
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

fn mix_study_pane(s: &State, v: &Video, k: &Kit, width: f32) -> El {
    let busy = s.learn.busy || s.learn.loading || s.learn.decomposing;
    let vid = v.video_id.clone();
    let segments = s
        .learn
        .mix_decompositions
        .get(&vid)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let yt_pos = parse_position(&s.learn.video_position.text).unwrap_or(v.position);
    let seg_idx = segments.partition_point(|seg| seg.start_sec <= yt_pos as f64).saturating_sub(1);
    let cur_seg = segments.get(seg_idx).filter(|seg| seg.start_sec <= yt_pos as f64);
    let near_change = seg_idx > 0 && cur_seg.is_some_and(|seg| yt_pos as f64 - seg.start_sec <= 8.0);
    let first = if near_change { seg_idx - 1 } else { seg_idx };
    let next_seg = segments.get(first + 1);

    let pair = segments.get(first).zip(next_seg).and_then(|(a,b)| {
        Some((a.matched_track_id?, b.matched_track_id?, [a.match_offset_sec, b.match_offset_sec]))
    });
    let pair_bars = next_seg.and_then(|seg| seg.transition_bars).unwrap_or(16);
    let pair_preset = next_seg.map(|seg| seg.transition_kind.clone());
    let vid_break = vid.clone();
    let vid_send = vid.clone();
    let title_send = v.title.clone();
    let vid_yt = vid.clone();
    let vid_rem = vid.clone();
    let confirming = s.learn.confirm_remove.as_deref() == Some(vid.as_str());
    let working = s.agent.running;
    let mut hdr_actions = row().gap(6.0).center_y().flex_wrap()
        .child(compact_btn(if working {"OpenCode is working…"} else {"Make a lesson"}, true, working,
            "make-lesson".into(),move |s|challenge::generate(s,None)))
        .child(control("Choose move", "list", s.learn.techniques, "choose-technique",
            |s|s.learn.techniques = !s.learn.techniques))
        .child(control("Ask agent","sparkle",false,"learn-mix-ask-agent",move |s| {
            if let Some(clip)=s.learn.playback.as_mut() {clip.pause();}
            agent::open_with_prompt(s,&format!("What can I learn from the part around {}? Make me a drill.",clock(yt_pos)));
        }));
    if segments.is_empty() {
        hdr_actions=hdr_actions.child(compact_btn(if s.learn.decomposing {"Matching…"} else {"Match tracks"},
            false,busy,"learn-breakdown".into(),move |s|break_down_mix(s,vid_break.clone())));
    }
    if !segments.is_empty() {
        hdr_actions = hdr_actions.child(compact_btn("Send to set", false, busy || segments.iter().all(|s|s.matched_track_id.is_none()), "learn-send-set".into(),
            move |s| send_mix_to_set(s, vid_send.clone(), title_send.clone())));
        if let Some((a,b,cues)) = pair {
            hdr_actions = hdr_actions.child(control("Practice pair", "practise", false, "learn-open-flx4",
                move |s| { practise::open_pair_on_flx4(s, a, Some(b), pair_preset.clone(), pair_bars, cues); }));
        }
    }
    let mut manage = row().center_y().gap(8.0).flex_wrap();
    if confirming {
        let vid_confirm = vid.clone();
        manage = manage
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
        manage = manage.child(compact_btn(
            "Remove",
            false,
            busy,
            "learn-rm".into(),
            move |s| s.learn.confirm_remove = Some(vid_rem.clone()),
        ));
    }

    let mut info = col().grow(1.0).min_w(0.0).gap(12.0)
        .child(text(&v.title).font(TextStyle::new(22.0,700.0).tracking(-0.5)).color(rb_ink()).wrap())
        .child(text(v.channel()).font(TextStyle::new(13.0,550.0)).color(rb_sec()));
    let current = cur_seg.map(|seg|seg.title.as_str()).or_else(|| v.chapters.iter().rev().find(|c|c.start<=yt_pos).map(|c|c.title.as_str()));
    if let Some(section)=current {
        info=info.child(text(format!("{}    {}",clock(yt_pos),section)).font(TextStyle::new(14.0,600.0)).color(crate::ACCENT).wrap());
    }
    info=info.child(hdr_actions)
        .child(row().gap(6.0).center_y().flex_wrap()
            .child(row().h(28.0).role("button").focusable(true).label("Full video on YouTube").key("learn-open-yt").center_y().gap(6.0)
                .on_press_tx(move |s,tx|open_youtube(s,tx,&vid_yt,yt_pos))
                .child(crate::kit::icon("export",14.0,rb_sec()))
                .child(text("Open YouTube").font(TextStyle::new(12.0,600.0)).color(rb_sec())))
            .child(control(if s.learn.details {"Close notes"} else {"Notes"},"notes",false,"video-details",|s|s.learn.details=!s.learn.details)));
    let mut study_hdr=col().px(20.0).py(18.0).gap(12.0).fill(rb_bg())
        .child(row().center_y().gap(20.0).child(video::watch(s,&vid,yt_pos, (width - 680.0).clamp(260.0, 448.0))).child(info));
    if s.learn.techniques {
        let mut choices = row().center_y().gap(8.0).flex_wrap()
            .child(text(format!("Practice at {}", clock(yt_pos))).color(rb_sec()));
        for (skill, label) in backend::lessons::Exercise::PATH.into_iter()
            .zip(["Cue", "Loop", "Cut", "Blend", "Bass swap", "Echo out"]) {
            choices = choices.child(compact_btn(label, false, working,
                format!("make-{}", skill.key()), move |s| challenge::generate(s,Some(skill))));
        }
        study_hdr = study_hdr.child(choices);
    }
    if let Some(duration) = v.duration.filter(|&d| d > 0) {
        let marks: Vec<_> = if segments.is_empty() {
            v.chapters.iter().map(|c| c.start).collect()
        } else {
            segments.iter().map(|seg| seg.start_sec as u64).collect()
        };
        let progress = yt_pos.min(duration) as f32 / duration as f32;
        study_hdr = study_hdr.child(row().gap(12.0).center_y()
            .child(text(clock(yt_pos)).font(TextStyle::new(13.0, 650.0).features("'tnum' 1")).color(crate::ACCENT))
            .child(canvas_with(move |[w,h], _| {
                let mut shape = Shape::new().view_box(w,h)
                    .rect([0.0,h*0.5-2.0,w,4.0], crate::HIGHLIGHT)
                    .rect([0.0,h*0.5-2.0,w*progress,4.0], crate::ACCENT);
                for &mark in &marks {
                    let x = w * mark as f32 / duration as f32;
                    shape = shape.rect([x, 4.0, 1.5, h-8.0], rb_sec());
                }
                shape.rect([w*progress,2.0,3.0,h-4.0], rb_ink())
            }).h(22.0).grow(1.0).key("learn-position")
                .on_drag(move |s: &mut State, drag, _| {
                    if !drag.cancelled() && drag.w > 0.0 {
                        let sec = (drag.x / drag.w).clamp(0.0,1.0) * duration as f32;
                        video::select_moment(s,(sec as u64).min(duration.saturating_sub(1)));
                    }
                }))
            .child(text(clock(duration)).font(TextStyle::new(13.0, 550.0).features("'tnum' 1")).color(rb_sec())));
    }

    let mut lower = col().min_w(0.0).pb(24.0);
    if !segments.is_empty() {
        let has_transitions=segments.iter().any(|s|!s.transition_kind.is_empty());
        let th = row()
            .h(28.0)
            .px(14.0)
            .gap(12.0)
            .center_y()
            .fill(srgb_color(0x15, 0x15, 0x19))
            .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
            .child(text("Time").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(52.0))
            .child(text("Track").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.5).min_w(0.0))
            .children(has_transitions.then(||text("Suggested mix").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(136.0)))
            .child(text("Library").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(86.0))
            .child(el().w(220.0));
        lower = lower.child(th);

        for (i, seg) in segments.iter().enumerate() {
            let selected = cur_seg.is_some() && i == seg_idx;
            let start = seg.start_sec as u64;
            let offset = seg.match_offset_sec;
            let matched_id = seg.matched_track_id;
            let transition = seg.transition_kind.clone();
            let lib_label = if matched_id.is_some() {
                if offset.is_some() { "Audio match" } else { "Title match" }
            } else {
                "No match"
            };
            let lib_col = if matched_id.is_some() {
                rb_green()
            } else {
                rb_dim()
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
                        move |s| practise::load_and_open(s, Deck::One, track_id, offset),
                    ))
                    .child(compact_btn(
                        "Load 2",
                        false,
                        false,
                        format!("seg-l2-{i}"),
                        move |s| practise::load_and_open(s, Deck::Two, track_id, offset),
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
                        .hover_fill(rb_ctrl())
                        .role("button").focusable(true)
                        .label("Find on YouTube Music")
                        .key(format!("seg-get-{i}"))
                        .on_press_tx(move |s, tx| {
                            open_ytm_search(s, tx, &artist_search, &title_search)
                        })
                        .child(
                            text("Find on YouTube Music")
                                .font(TextStyle::new(12.0, 550.0))
                                .color(rb_sec()),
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
                    .key(format!("learn-segment-{i}")).role("button").label(&seg.title).focusable(true)
                    .on_press(move |s: &mut State| {
                        video::select_moment(s,start);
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
                    .children(has_transitions.then(|| text(transition)
                            .font(TextStyle::new(12.0, 500.0)).color(rb_sec()).w(136.0).truncate()))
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
        let vid_ref = vid.clone();
        lower = lower.child(row().px(24.0).py(16.0).gap(12.0).center_y()
            .child(text(if v.chapters.is_empty() {
                "Choose a moment to turn it into a drill with your own music."
            } else { "Select a chapter to practice that part." })
                .font(TextStyle::new(13.0, 500.0)).color(rb_sec()).grow(1.0).min_w(0.0))
            .child(compact_btn("Refresh chapters", false, busy, "learn-refresh-ch".into(),
                move |s| refresh_video(s, &vid_ref))));
        if !v.chapters.is_empty() {
            let mut ch_col = col().px(14.0).pt(12.0).gap(4.0).child(
                text("Chapters")
                    .font(TextStyle::new(11.5, 650.0))
                    .color(rb_dim()),
            );
            for (i, ch) in v.chapters.iter().enumerate() {
                let start = ch.start;

                ch_col = ch_col.child(
                    row()
                        .key(format!("learn-ch-{i}"))
                        .gap(12.0)
                        .center_y()
                        .py(6.0)
                        .px(8.0)
                        .radius(4.0)
                        .hover_fill(rb_ctrl())
                        .role("button").focusable(true).label(&ch.title).on_press(move |s:&mut State| video::select_moment(s,start))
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

    let mut details = col();
    if s.learn.details {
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

    manage = manage.child(el().grow(1.0)).child(status_ctrl);
    let parsed_pos = parse_position(&s.learn.video_position.text);
    let vid_pos = vid.clone();
    let vid_notes = vid.clone();
    let notes_dirty = s.learn.video_notes.text != v.notes;

    details = details.child(
        col()
            .px(24.0)
            .pt(16.0)
            .gap(10.0)
            .border_sides([1.0, 0.0, 0.0, 0.0], rb_line())
            .child(
                row()
                    .gap(12.0)
                    .center_y()
                    .flex_wrap()
                    .child(
                        row()
                            .gap(6.0)
                            .center_y()
                            .child(
                                TextInput::new(&s.learn.video_position)
                                    .label("Position")
                                    .placeholder("0:00")
                                    .height(29.0)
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
                            .rows(5)
                            .width(None)
                            .label("Notes")
                            .placeholder("0:00 Artist - Track")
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

    details=details.child(manage.px(24.0).py(14.0));
    }
    col().grow(1.0).min_w(0.0).min_h(0.0).fill(rb_bg()).scroll(ScrollSpec::default())
        .child(study_hdr).child(details).child(lower)
}

fn listen(s: &mut State, path: &str, start: Option<f64>) {
    if practise::decks_context(s).iter().flatten().any(|d| d.playing) {
        s.notice = Some("Pause the decks before listening to a take.".into());
        return;
    }
    let Some((duration, _)) = &s.learn.waveform else { return };
    let duration = *duration;
    let Some(SelectedItem::Take(id)) = s.learn.selected else { return };
    s.player.pause();
    let clip = s.learn.playback.get_or_insert_with(|| {
        let mut engine = StudioEngine::new();
        engine.load(MixPlan {
            clips: vec![ClipPlan {
                track: id,
                path: path.into(),
                start: 0.0,
                end: duration,
                source_start: 0.0,
                rate: 1.0,
                bpm: None,
                gain: backend::loudness_gain::AutoGain::UNITY,
            }],
            ..MixPlan::default()
        });
        engine
    });
    if let Some(sec) = start {
        clip.play(sec);
    } else if clip.playing() {
        clip.pause();
    } else {
        let pos = clip.position();
        clip.play(if pos >= duration - 0.001 { 0.0 } else { pos });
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

    let events = s.learn.attempt_events.get(&id).map(Vec::as_slice).unwrap_or(&[]);
    let run = practise::sequence::Run::recorded(events);
    let mut actions = row().center_y().gap(10.0).flex_wrap();
    let clip = s.learn.playback.as_ref();
    let playing = clip.is_some_and(StudioEngine::playing);
    let elapsed = clip.map_or(0.0, StudioEngine::position);
    let duration = s.learn.waveform.as_ref().map(|(d,_)| *d).filter(|d| *d > 0.0)
        .unwrap_or_else(|| events.last().map_or(0.0, |e| e.time_sec)
            .max((attempt.ended_at.unwrap_or(attempt.started_at) - attempt.started_at) as f64)).max(0.1);
    if let Some(path) = attempt.wav_path.clone().filter(|_| s.learn.waveform.is_some()) {
        actions = actions.child(control(if playing { "Pause" } else { "Play take" },
            if playing { "pause" } else { "play" }, true, "take-play", move |s| listen(s, &path, None)))
            .child(text(format!("{}  /  {}", clock(elapsed as u64), clock(duration as u64)))
                .font(TextStyle::new(13.0, 600.0).features("'tnum' 1")).color(rb_sec()));
    } else {
        let label = if s.learn.loading_events.contains(&id) { "Opening take…" }
            else if attempt.wav_path.is_some() { "Recording unavailable. Check the take file." }
            else { "No audio saved" };
        actions = actions.child(text(label).color(rb_sec()));
    }
    actions = actions.child(el().grow(1.0))
        .child(control("Ask agent", "sparkle", false, "learn-take-ask-agent",
            |s| agent::open_with_prompt(s, "What should I adjust on my next try?")))
        .child(compact_btn("Practice again", false, d1.is_none() || !s.learn.attempt_events.contains_key(&id),
            "take-open-flx4".into(), move |s| {
                if let Some(take) = s.learn.attempts.iter().find(|a| a.id == id).cloned()
                    && let Some(events) = s.learn.attempt_events.get(&id).cloned()
                {
                    practise::sequence::replay(s, &take, &events, true);
                }
            }));
    let mut study_hdr = col().px(24.0).py(18.0).gap(16.0).fill(crate::SURFACE)
        .child(row().gap(12.0).center_y()
            .children(d1.map(|track| crate::kit::cover(s, track, 42.0)))
            .children(d2.map(|track| crate::kit::cover(s, track, 42.0)))
            .child(text(title).font(TextStyle::new(21.0, 700.0)).color(rb_ink()).truncate().shrink())
            .child(text(format!("Take {id}")).color(rb_sec())))
        .child(actions);
    if let Some(error) = clip.and_then(StudioEngine::issue) {
        study_hdr = study_hdr.child(text(format!("Check the take file and audio output. {error}")).color(rb_amber()));
    }
    let note_text = run.as_ref().map_or_else(|| "How did the second track come in?".to_owned(), |run| run.label());
    let meta = track_pair_bpm_key(s, d1, d2);

    let kept = attempt.rating == AttemptRating::Landed;
    let rating_row = row().child(control(if kept { "Kept" } else { "Keep this take" },
        if kept { "starFill" } else { "star" }, false, "take-keep", move |s| {
            let rating = if kept { AttemptRating::Unrated } else { AttemptRating::Landed };
            update_take(s, id, Some(rating), None);
        }));

    let mut timeline = col().px(24.0).py(16.0).gap(10.0).fill(rb_well());
    if events.is_empty() && s.learn.waveform.is_none() {
        timeline = timeline.child(text("No deck moves saved.").color(rb_sec()));
    } else {
        let flags: Vec<_> = events.iter().filter(|e| e.kind == "mark").map(|e| e.time_sec).collect();
        let mut legend = row().center_y().gap(18.0);
        let mut traces = Vec::new();
        for (deck, tint) in [(1, srgb_color(93,190,255)), (2, srgb_color(255,133,98))] {
            let points: Vec<_> = events.iter().filter(|e| e.kind == "eq_low" && e.deck == deck)
                .map(|e| ((e.time_sec / duration) as f32, e.value.clamp(0.0,1.0) as f32)).collect();
            if !points.is_empty() {
                legend = legend.child(text(format!("Deck {deck}   Low EQ")).font(TextStyle::new(12.0,650.0)).color(tint));
                traces.push((deck, points, tint));
            }
        }
        let peaks = s.learn.waveform.as_ref().map(|(_, peaks)| peaks.clone());
        let marks = flags.clone();
        let mut chart = canvas_with(move |[w,h], _| {
            let mut shape = Shape::new().view_box(w,h);
            if let Some(peaks) = &peaks {
                let step = w / peaks.len().max(1) as f32;
                for (i, &amp) in peaks.iter().enumerate() {
                    let half = amp.sqrt() * 34.0;
                    let x = i as f32 * step;
                    let color = if x <= w*(elapsed/duration) as f32 { crate::ACCENT } else { rb_sec() };
                    shape = shape.rect([x, 36.0-half, step.max(1.0), half*2.0], color);
                }
            }
            for (deck, points, color) in &traces {
                let y0 = 76.0 + f32::from(*deck-1)*44.0;
                shape = shape.rect([0.0,y0,w,40.0], color.alpha(0.055));
                let mut path: Vec<[f32; 2]> = Vec::new();
                for &(x,y) in points {
                    let x = x.clamp(0.0,1.0)*w;
                    if let Some(&[_,prev]) = path.last() { path.push([x,prev]); }
                    path.push([x, y0+3.0+(1.0-y)*34.0]);
                }
                if let Some(&[_,last]) = path.last() { path.push([w,last]); }
                shape = shape.stroke(path, 2.0, *color);
            }
            for &sec in &marks {
                shape = shape.rect([w*(sec/duration) as f32,0.0,2.0,h],rb_amber());
            }
            shape.rect([w*(elapsed/duration) as f32,0.0,2.0,h],rb_ink())
        }).h(162.0).w_full().key("take-timeline");
        if let Some(path) = attempt.wav_path.clone().filter(|_| s.learn.waveform.is_some()) {
            chart = chart.on_drag(move |s: &mut State, drag, _| {
                if !drag.cancelled() && drag.w > 0.0 {
                    listen(s, &path, Some(duration * f64::from((drag.x/drag.w).clamp(0.0,1.0))));
                }
            });
        }
        timeline = timeline.child(legend).child(chart);
        let mut markers = row().flex_wrap().gap(8.0);
        for (i, sec) in flags.into_iter().enumerate() {
            if let Some(path) = attempt.wav_path.clone().filter(|_| s.learn.waveform.is_some()) {
                markers = markers.child(compact_btn(&format!("Flag  {}", clock(sec as u64)), false, false,
                    format!("flag-{i}"), move |s| listen(s, &path, Some((sec-3.0).max(0.0)))));
            }
        }
        timeline = timeline.child(markers);
    }

    let notes_dirty = s.learn.take_notes.text != attempt.notes;
    let notes_box = col()
        .px(24.0)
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
        .child(note_strip(note_text, meta))
        .children(run.map(|run| text(run.detail()).px(24.0).py(8.0).color(rb_sec()).wrap()))
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(timeline)
                .child(notes_box),
        )
}

pub(crate) fn view(s: &State, k: &Kit, width:f32) -> El {
    let study = s.learn.game.study;
    let tabs = row().px(24.0).h(54.0).gap(8.0).center_y().fill(crate::SURFACE)
        .child(control("Lessons", "transition", !study, "learn-game", |s| {
            if s.learn.game.study {
                video::cancel(s);
                s.learn.game.study = false;
                challenge::open(s);
                challenge::resume(s);
            }
        }))
        .child(control("Videos", "learn", study && !s.learn.takes, "learn-references", |s| {
            if s.learn.game.study && !s.learn.takes { return; }
            video::cancel(s);
            s.learn.game.study = true;
            if s.learn.takes {
                s.learn.takes = false;
                s.learn.selected = None;
                if let Some(v) = s.learn.videos().first() {
                    let id = v.video_id.clone();
                    select_video(s, &id);
                }
            }
        }))
        .child(control("Your takes", "history", study && s.learn.takes, "learn-takes", |s| {
            if s.learn.game.study && s.learn.takes { return; }
            video::cancel(s);
            s.learn.game.study = true;
            s.learn.takes = true;
            s.learn.selected = None;
            ensure_selection(s);
        }));
    let page = col().grow(1.0).min_h(0.0).child(tabs);
    if !study { return page.child(challenge::view(s,width)); }

    let right = match &s.learn.selected {
        Some(SelectedItem::Video(id)) => {
            if let Some(video) = s.learn.videos().iter().find(|v| v.video_id == *id) {
                mix_study_pane(s, video, k, width)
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

    page.child(row()
        .key("learn-view")
        .grow(1.0)
        .min_h(0.0)
        .gap(1.0)
        .fill(rb_gap())
        .child(left_sidebar(s, k))
        .child(right))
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
            text("Paste a YouTube link on the left, or record in Practice.")
                .font(TextStyle::new(12.5, 500.0))
                .color(rb_dim()),
        )
}
