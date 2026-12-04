use std::collections::HashMap;
use std::sync::Arc;

use rune::{
    El, Image, ImageCache, Key, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, SegmentedControl, TextArea, TextInput};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{Api, Result};
use crate::{ACCENT, CONTROL, INK, MUTED, RAISED, SURFACE, State, button};

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    Tutorial,
    Set,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
enum Status {
    Queued,
    Watching,
    Done,
    Skipped,
}

impl Status {
    const OPTIONS: [Self; 4] = [Self::Queued, Self::Watching, Self::Done, Self::Skipped];

    fn is_open(self) -> bool {
        matches!(self, Self::Queued | Self::Watching)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Video {
    video_id: String,
    title: String,
    channel: Option<String>,
    duration: Option<u64>,
    kind: Kind,
    topic: Option<String>,
    status: Status,
    notes: String,
    chapters: Vec<Chapter>,
    position: u64,
}

impl Video {
    fn channel(&self) -> &str {
        self.channel.as_deref().unwrap_or("Unknown channel")
    }

    fn progress(&self) -> u64 {
        match self.duration {
            Some(n) if n > 0 => ((self.position as f64 / n as f64 * 100.0).round() as u64).min(100),
            _ => 0,
        }
    }
}

#[derive(Deserialize)]
struct Chapter {
    start: u64,
    title: String,
}

#[derive(Deserialize)]
struct Queue {
    videos: Vec<Video>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Added {
    video: Video,
    already_had: bool,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Show {
    #[default]
    Open,
    Done,
    Skipped,
}

impl Show {
    const OPTIONS: [Self; 3] = [Self::Open, Self::Done, Self::Skipped];

    fn matches(self, status: Status) -> bool {
        match self {
            Self::Open => status.is_open(),
            Self::Done => status == Status::Done,
            Self::Skipped => status == Status::Skipped,
        }
    }
}

#[derive(Default, PartialEq)]
enum Actions {
    #[default]
    Closed,
    Menu,
    ConfirmRemove,
}

struct Detail {
    id: String,
    notes: TextEdit,
    position: TextEdit,
    actions: Actions,
}

impl Detail {
    fn new(video: &Video) -> Self {
        Self {
            id: video.video_id.clone(),
            notes: TextEdit::new(&video.notes),
            position: TextEdit::new(clock(video.position)),
            actions: Actions::Closed,
        }
    }
}

#[derive(Default)]
pub(crate) struct LearnState {
    queue: Option<Queue>,
    loading: bool,
    busy: bool,
    kind: Option<Kind>,
    show: Show,
    search: TextEdit,
    url: TextEdit,
    detail: Option<Detail>,
    narrow: bool,
    images: Option<Arc<ImageCache>>,
    thumbs: HashMap<String, Option<Image>>,
}

impl LearnState {
    fn videos(&self) -> &[Video] {
        self.queue.as_ref().map_or(&[], |q| &q.videos)
    }

    fn replace(&mut self, video: Video) {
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
}

pub(crate) fn on_open(s: &mut State) {
    if s.learn.loading || s.learn.busy {
        return;
    }
    s.learn.loading = true;
    s.request(
        |api| api.get::<Queue>("/learn"),
        |s, result| {
            s.learn.loading = false;
            match result {
                Ok(queue) => {
                    s.learn.queue = Some(queue);
                    update_badge(s);
                }
                Err(error) => s.notice = Some(error),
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
    work: impl FnOnce(&Api) -> Result<T> + Send + 'static,
    done: impl FnOnce(&mut State, T) + Send + 'static,
) {
    if s.learn.busy || s.learn.loading {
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

fn add(s: &mut State) {
    let url = s.learn.url.text.trim().to_owned();
    if url.is_empty() {
        return;
    }
    let kind = s.learn.kind.unwrap_or(Kind::Tutorial);
    mutate(
        s,
        move |api| api.post("/learn", json!({ "url": url, "kind": kind })),
        |s, added: Added| {
            s.learn.url = TextEdit::default();
            s.learn.detail = Some(Detail::new(&added.video));
            s.notice = Some(if added.already_had {
                format!("Already in your list: {}", added.video.title)
            } else {
                format!("Added {}", added.video.title)
            });
            s.learn.replace(added.video);
            update_badge(s);
        },
    );
}

fn patch(s: &mut State, id: &str, body: Value) {
    let path = format!("/learn/{id}");
    mutate(
        s,
        move |api| api.patch(&path, body),
        |s, video| {
            s.learn.replace(video);
            update_badge(s);
        },
    );
}

fn refresh(s: &mut State, id: &str) {
    let path = format!("/learn/{id}/refresh");
    mutate(
        s,
        move |api| api.post(&path, json!(null)),
        |s, video| {
            s.learn.replace(video);
            s.notice = Some("Details updated".into());
        },
    );
}

fn remove(s: &mut State, id: String) {
    let path = format!("/learn/{id}");
    mutate(
        s,
        move |api| api.delete::<Value>(&path),
        move |s, _| {
            if let Some(queue) = &mut s.learn.queue {
                queue.videos.retain(|video| video.video_id != id);
            }
            if s.learn
                .detail
                .as_ref()
                .is_some_and(|detail| detail.id == id)
            {
                s.learn.detail = None;
            }
            update_badge(s);
            s.notice = Some("Removed".into());
        },
    );
}

fn select(s: &mut State, id: &str) {
    if s.learn
        .detail
        .as_ref()
        .is_some_and(|detail| detail.id == id)
    {
        return;
    }
    if let Some(video) = s.learn.videos().iter().find(|v| v.video_id == id) {
        s.learn.detail = Some(Detail::new(video));
    }
}

fn close(s: &mut State, tx: &mut Tx) {
    if let Some(detail) = s.learn.detail.take() {
        tx.focus(format!("learn-video-{}", detail.id), true);
    }
}

fn open_url(s: &mut State, tx: &mut Tx, id: &str, seconds: u64) {
    let mut url = format!("https://youtu.be/{id}");
    if seconds > 0 {
        url.push_str(&format!("?t={seconds}"));
    }
    if let Err(error) = tx.open_url(&url) {
        s.notice = Some(error.to_string());
    }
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

fn fetch_thumb(s: &mut State, id: String) {
    if s.learn.thumbs.contains_key(&id) {
        return;
    }
    let Some(waker) = s.player.waker.clone() else {
        return;
    };
    let images = s
        .learn
        .images
        .get_or_insert_with(|| Arc::new(ImageCache::new(waker)))
        .clone();
    s.learn.thumbs.insert(id.clone(), None);
    let path = format!("/learn/{id}/thumb");
    s.request(
        move |api| {
            let image = images.load_scaled(api.get_bytes(&path)?, 640.0, 1.0);
            image.wait().map_err(|error| error.to_string())?;
            Ok(image)
        },
        move |s, result| {
            s.learn.thumbs.insert(id, result.ok());
        },
    );
}

fn thumb(s: &State, v: &Video, stage: bool, active: bool, k: &Kit) -> El {
    let id = v.video_id.clone();
    let mut frame = el()
        .key(if stage {
            format!("learn-stage-{id}")
        } else {
            format!("learn-thumb-{id}")
        })
        .on_visible(move |s: &mut State, visible, _| {
            if visible {
                fetch_thumb(s, id.clone());
            }
        })
        .w_full()
        .aspect_ratio(16.0 / 9.0)
        .radius(8.0)
        .fill(CONTROL)
        .border(
            if active { 2.0 } else { 1.0 },
            if active { ACCENT } else { RAISED },
        )
        .center();
    if let Some(Some(image)) = s.learn.thumbs.get(&v.video_id) {
        frame = frame.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(8.0)
                .pixels_fit(image.pixels(), SurfaceFit::Fill)
                .opacity(if v.status == Status::Skipped {
                    0.45
                } else {
                    1.0
                }),
        );
    }
    if stage {
        let id = v.video_id.clone();
        let position = v.position.saturating_sub(3);
        frame.child(
            Button::new(if v.position > 0 {
                format!("Resume at {} on YouTube", clock(v.position))
            } else {
                "Open on YouTube".to_owned()
            })
            .on_press_tx(move |s, tx| open_url(s, tx, &id, position))
            .build(k)
            .key("learn-open-youtube"),
        )
    } else {
        if let Some(duration) = v.duration.filter(|n| *n > 0) {
            frame = frame.child(
                text(clock(duration))
                    .font(k.ty.text_small)
                    .color(INK)
                    .fill(SURFACE)
                    .radius(4.0)
                    .px(6.0)
                    .pin(None, None, Some(6.0), Some(7.0)),
            );
        }
        let progress = v.progress();
        if progress > 0 {
            frame = frame.child(
                el().h(3.0)
                    .w_frac(progress as f32 / 100.0)
                    .fill(ACCENT)
                    .pin(Some(0.0), None, None, Some(0.0)),
            );
        }
        frame
    }
}

fn card(s: &State, v: &Video, compact: bool, k: &Kit) -> El {
    let id = v.video_id.clone();
    let active = s.learn.detail.as_ref().is_some_and(|d| d.id == id);
    let subtitle = match &v.topic {
        Some(topic) if !topic.is_empty() => format!("{} · {topic}", v.channel()),
        _ => v.channel().to_owned(),
    };
    let title = col()
        .gap(4.0)
        .min_w(0.0)
        .child(
            text(&v.title)
                .font(TextStyle::new(15.0, 600.0))
                .color(INK)
                .wrap()
                .max_lines(2),
        )
        .child(text(subtitle).font(k.ty.text_small).color(MUTED).truncate());
    let status = match v.status {
        Status::Queued => String::new(),
        Status::Watching if v.progress() > 0 => format!("{}% watched", v.progress()),
        Status::Watching => "Watching".into(),
        Status::Done => "Done".into(),
        Status::Skipped => "Skipped".into(),
    };
    let mut tags = row().gap(6.0);
    for tag in [
        status.as_str(),
        if v.notes.trim().is_empty() {
            ""
        } else {
            "Has notes"
        },
    ] {
        if !tag.is_empty() {
            tags = tags.child(
                text(tag)
                    .font(k.ty.text_small)
                    .color(MUTED)
                    .fill(CONTROL)
                    .radius(4.0)
                    .px(6.0),
            );
        }
    }
    let title = title.child(tags);
    let preview = thumb(s, v, false, active, k);
    let card = if compact {
        row()
            .gap(12.0)
            .child(preview.w(136.0).h(76.5))
            .child(title.grow(1.0))
    } else {
        col().gap(10.0).child(preview).child(title)
    };
    card.key(format!("learn-video-{id}"))
        .label(&v.title)
        .min_w(0.0)
        .px(8.0)
        .py(8.0)
        .radius(16.0)
        .hover_fill(RAISED)
        .fill(if active {
            RAISED
        } else {
            rune::Color::TRANSPARENT
        })
        .focus_ring(2.0, -2.0, ACCENT)
        .on_press_tx(move |s, tx| {
            select(s, &id);
            tx.focus("learn-open-youtube", true);
            tx.scroll_to_y("learn-detail-scroll", 0.0);
        })
}

fn filters(s: &State, k: &Kit) -> El {
    const KINDS: [Option<Kind>; 3] = [Some(Kind::Tutorial), Some(Kind::Set), None];
    row()
        .px(24.0)
        .pb(16.0)
        .gap(12.0)
        .center_y()
        .flex_wrap()
        .child(
            SegmentedControl::new(
                &["Tutorials", "Sets & mixes", "All"],
                KINDS.iter().position(|kind| *kind == s.learn.kind),
            )
            .label("Type")
            .fit()
            .on_pick(|s: &mut State, i, _| s.learn.kind = KINDS[i])
            .build(k)
            .key("learn-type"),
        )
        .child(
            SegmentedControl::new(
                &["To watch", "Done", "Skipped"],
                Show::OPTIONS.iter().position(|show| *show == s.learn.show),
            )
            .label("Show")
            .fit()
            .on_pick(|s: &mut State, i, _| s.learn.show = Show::OPTIONS[i])
            .build(k)
            .key("learn-show"),
        )
        .child(el().grow(1.0))
        .child(
            TextInput::new(&s.learn.search)
                .placeholder("Search")
                .label("Search videos")
                .width(Some(220.0))
                .on_edit(|s: &mut State| &mut s.learn.search)
                .build(k)
                .key("learn-search"),
        )
}

fn queue(s: &State, compact: bool, k: &Kit) -> El {
    let learn = &s.learn;
    let terms: Vec<_> = learn
        .search
        .text
        .split_whitespace()
        .map(str::to_lowercase)
        .collect();
    let shown: Vec<_> = learn
        .videos()
        .iter()
        .filter(|v| {
            learn.kind.is_none_or(|kind| v.kind == kind)
                && learn.show.matches(v.status)
                && (terms.is_empty() || {
                    let hay = format!(
                        "{} {} {} {}",
                        v.title,
                        v.channel(),
                        v.topic.as_deref().unwrap_or(""),
                        v.notes
                    )
                    .to_lowercase();
                    terms.iter().all(|term| hay.contains(term))
                })
        })
        .collect();

    let content = if shown.is_empty() {
        let filtered = learn.kind.is_some() || learn.show != Show::Open || !terms.is_empty();
        let has_videos = !learn.videos().is_empty();
        let title = if learn.queue.is_none() {
            if learn.loading {
                "Loading…"
            } else {
                "Couldn't load videos"
            }
        } else if !has_videos {
            "No videos yet"
        } else if filtered {
            "No matches"
        } else {
            "Nothing to watch"
        };
        let mut empty = col()
            .h(180.0)
            .center()
            .gap(12.0)
            .child(text(title).color(MUTED));
        if learn.queue.is_none() && !learn.loading {
            empty = empty.child(button("Try again", "learn-retry", k, on_open));
        } else if has_videos && filtered {
            empty = empty.child(button("Clear filters", "learn-clear", k, |s| {
                s.learn.kind = None;
                s.learn.show = Show::Open;
                s.learn.search = TextEdit::default();
            }));
        }
        empty
    } else {
        let mut cards = if compact {
            col().gap(2.0)
        } else {
            el().auto_fill_columns(248.0).gap(8.0)
        };
        for v in shown {
            cards = cards.child(card(s, v, compact, k));
        }
        cards.w_full()
    };

    col()
        .key("learn-queue-scroll")
        .min_h(0.0)
        .min_w(0.0)
        .pl(16.0)
        .pr(if compact { 4.0 } else { 16.0 })
        .pt(4.0)
        .pb(24.0)
        .scroll(ScrollSpec::default())
        .child(content)
}

fn detail(s: &State, draft: &Detail, v: &Video, k: &Kit) -> El {
    let busy = s.learn.busy || s.learn.loading;
    let id = v.video_id.clone();
    let mut header = col().gap(8.0).child(
        row()
            .gap(4.0)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        text(&v.title)
                            .font(TextStyle::new(20.0, 650.0))
                            .color(INK)
                            .wrap(),
                    )
                    .child(
                        text(format!(
                            "{} · {}",
                            v.channel(),
                            v.duration.filter(|d| *d > 0).map_or("—".into(), clock)
                        ))
                        .font(k.ty.text_small)
                        .color(MUTED),
                    ),
            )
            .child(
                button("⋯", "learn-actions", k, |s| {
                    if let Some(draft) = &mut s.learn.detail {
                        draft.actions = if draft.actions == Actions::Closed {
                            Actions::Menu
                        } else {
                            Actions::Closed
                        };
                    }
                })
                .label("More actions"),
            )
            .child(
                Button::new("×")
                    .variant(ButtonVariant::Ghost)
                    .on_press_tx(close)
                    .build(k)
                    .key("learn-close")
                    .label("Close video"),
            ),
    );
    if draft.actions == Actions::Menu {
        header = header.child(
            row()
                .gap(8.0)
                .flex_wrap()
                .child(
                    Button::new("Refresh details")
                        .disabled(busy)
                        .on_press({
                            let id = id.clone();
                            move |s: &mut State| {
                                if let Some(draft) = &mut s.learn.detail {
                                    draft.actions = Actions::Closed;
                                }
                                refresh(s, &id);
                            }
                        })
                        .build(k)
                        .key("learn-refresh"),
                )
                .child(button("Remove", "learn-remove", k, |s| {
                    if let Some(draft) = &mut s.learn.detail {
                        draft.actions = Actions::ConfirmRemove;
                    }
                })),
        );
    } else if draft.actions == Actions::ConfirmRemove {
        header = header.child(
            col()
                .gap(8.0)
                .child(
                    text(format!("Remove “{}”? Its notes are deleted too.", v.title))
                        .color(INK)
                        .wrap(),
                )
                .child(
                    row()
                        .gap(8.0)
                        .child(button("Cancel", "learn-cancel-remove", k, |s| {
                            if let Some(draft) = &mut s.learn.detail {
                                draft.actions = Actions::Closed;
                            }
                        }))
                        .child(
                            Button::new("Remove")
                                .variant(ButtonVariant::Danger)
                                .disabled(busy)
                                .on_press({
                                    let id = id.clone();
                                    move |s| remove(s, id.clone())
                                })
                                .build(k)
                                .key("learn-confirm-remove"),
                        ),
                ),
        );
    }

    let mut status = SegmentedControl::new(
        &["To watch", "Watching", "Done", "Skipped"],
        Status::OPTIONS
            .iter()
            .position(|status| *status == v.status),
    )
    .label("Status")
    .fit()
    .on_pick({
        let id = id.clone();
        move |s, i, _| patch(s, &id, json!({ "status": Status::OPTIONS[i] }))
    });
    if busy {
        for i in 0..Status::OPTIONS.len() {
            status = status.segment_state(i, rune_kit::State::Disabled);
        }
    }

    let mut chapters = col().gap(4.0);
    if v.chapters.is_empty() {
        chapters = chapters.child(
            Button::new("Find chapters")
                .variant(ButtonVariant::Ghost)
                .disabled(busy)
                .on_press({
                    let id = id.clone();
                    move |s| refresh(s, &id)
                })
                .build(k)
                .key("learn-find-chapters"),
        );
    } else {
        for (i, chapter) in v.chapters.iter().enumerate() {
            let start = chapter.start;
            let id = id.clone();
            chapters = chapters.child(
                row()
                    .key(format!("learn-chapter-{i}"))
                    .gap(12.0)
                    .center_y()
                    .min_h(36.0)
                    .px(8.0)
                    .radius(8.0)
                    .hover_fill(RAISED)
                    .focus_ring(2.0, -2.0, ACCENT)
                    .child(text(clock(start)).w(56.0).color(MUTED))
                    .child(text(&chapter.title).color(INK).min_w(0.0).wrap())
                    .on_press_tx(move |s, tx| open_url(s, tx, &id, start)),
            );
        }
        chapters = chapters
            .max_h(300.0)
            .scroll(ScrollSpec::default())
            .key("learn-chapters");
    }

    let position = parse_position(&draft.position.text);
    let save_position = Button::new("Save position")
        .disabled(busy || position.is_none_or(|n| n == v.position))
        .on_press({
            let id = id.clone();
            move |s| {
                if let Some(n) = position {
                    patch(s, &id, json!({ "position": n }));
                }
            }
        })
        .build(k)
        .key("learn-save-position");

    let notes_dirty = draft.notes.text != v.notes;
    col()
        .key("learn-detail-scroll")
        .min_w(0.0)
        .min_h(0.0)
        .grow(1.0)
        .mb(24.0)
        .mr(24.0)
        .ml(if s.learn.narrow { 24.0 } else { 4.0 })
        .px(8.0)
        .py(8.0)
        .radius(16.0)
        .fill(SURFACE)
        .scroll(ScrollSpec::default())
        .child(thumb(s, v, true, false, k))
        .child(
            col()
                .gap(20.0)
                .px(8.0)
                .py(8.0)
                .child(header)
                .child(status.build(k).key("learn-status"))
                .child(
                    col()
                        .gap(8.0)
                        .child(text("Saved position").color(INK))
                        .child(
                            row()
                                .gap(8.0)
                                .center_y()
                                .child(
                                    TextInput::new(&draft.position)
                                        .label("Saved position")
                                        .placeholder("Minutes:seconds")
                                        .width(Some(132.0))
                                        .invalid(position.is_none())
                                        .on_edit(|s: &mut State| {
                                            &mut s
                                                .learn
                                                .detail
                                                .as_mut()
                                                .expect("open video")
                                                .position
                                        })
                                        .build(k)
                                        .key(format!("learn-position-{id}")),
                                )
                                .child(save_position),
                        ),
                )
                .child(
                    col()
                        .gap(8.0)
                        .child(text("Chapters").color(INK))
                        .child(chapters),
                )
                .child(
                    col()
                        .gap(8.0)
                        .child(text("Notes").color(INK))
                        .child(
                            TextArea::new(&draft.notes)
                                .rows(6)
                                .width(None)
                                .label("Notes")
                                .placeholder("What to try on the controller…")
                                .on_edit(|s: &mut State| {
                                    &mut s.learn.detail.as_mut().expect("open video").notes
                                })
                                .build(k)
                                .key(format!("learn-notes-{id}")),
                        )
                        .child(
                            Button::new("Save notes")
                                .disabled(busy || !notes_dirty)
                                .on_press(move |s: &mut State| {
                                    if let Some(draft) = &s.learn.detail {
                                        patch(s, &id, json!({ "notes": draft.notes.text }));
                                    }
                                })
                                .build(k)
                                .key("learn-save-notes"),
                        ),
                ),
        )
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let learn = &s.learn;
    let busy = learn.busy || learn.loading;
    let opened = learn.detail.as_ref().and_then(|draft| {
        learn
            .videos()
            .iter()
            .find(|v| v.video_id == draft.id)
            .map(|v| (draft, v))
    });
    let mut heading = col()
        .gap(4.0)
        .child(text("Learn").font(TextStyle::new(24.0, 650.0)).color(INK));
    if learn.queue.is_some() {
        let open = learn.videos().iter().filter(|v| v.status.is_open()).count();
        let done = learn
            .videos()
            .iter()
            .filter(|v| v.status == Status::Done)
            .count();
        heading = heading.child(
            text(format!("{open} to watch · {done} done"))
                .font(k.ty.text_small)
                .color(MUTED),
        );
    }
    let mut body = row().grow(1.0).min_h(0.0);
    if let Some((draft, v)) = opened {
        if !learn.narrow {
            body = body.child(queue(s, true, k).w(380.0));
        }
        body = body.child(detail(s, draft, v, k));
    } else {
        body = body.child(queue(s, false, k).grow(1.0));
    }
    col()
        .key("learn")
        .on_layout(|s: &mut State, rect| s.learn.narrow = rect[2] <= 1080.0)
        .on_key(|s: &mut State, event, tx| {
            if event.key != Key::Escape {
                return false;
            }
            if let Some(draft) = &mut s.learn.detail {
                if draft.actions == Actions::Closed {
                    close(s, tx);
                } else {
                    draft.actions = Actions::Closed;
                    tx.focus("learn-actions", true);
                }
                return true;
            }
            false
        })
        .child(
            row()
                .px(24.0)
                .pt(24.0)
                .pb(16.0)
                .gap(16.0)
                .justify_between()
                .items_end()
                .flex_wrap()
                .child(heading)
                .child(
                    row()
                        .w(440.0)
                        .shrink()
                        .gap(8.0)
                        .center_y()
                        .child(
                            TextInput::new(&learn.url)
                                .placeholder("Paste a YouTube link")
                                .label("YouTube link")
                                .on_edit(|s: &mut State| &mut s.learn.url)
                                .on_submit(|s, _| add(s))
                                .build(k)
                                .key("learn-url")
                                .grow(1.0)
                                .min_w(0.0),
                        )
                        .child(
                            Button::new("Add video")
                                .variant(ButtonVariant::Submit)
                                .disabled(busy || learn.url.text.trim().is_empty())
                                .on_press(add)
                                .build(k)
                                .key("learn-add"),
                        ),
                ),
        )
        .child(filters(s, k))
        .child(body)
}
