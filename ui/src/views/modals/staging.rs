use std::collections::VecDeque;
use std::time::Instant;

use backend::{
    Backend, JobState, StagedDecision as Mark, StagedGroup, StagedStatus as Status, StagedTrack,
};
use rune_kit::Checkbox;

use super::*;

pub(super) struct Staging {
    groups: Option<Vec<StagedGroup>>,
    selected: HashSet<String>,
    open: HashSet<String>,
    hide_rejected: bool,
    activity: Activity,
}

impl Default for Staging {
    fn default() -> Self {
        Self {
            groups: None,
            selected: HashSet::new(),
            open: HashSet::new(),
            hide_rejected: true,
            activity: Activity::Idle,
        }
    }
}

#[derive(Default)]
enum Activity {
    #[default]
    Idle,
    Discover,
    Mark,
    Download(DownloadQueue),
}

struct DownloadQueue {
    folders: VecDeque<String>,
    total: usize,
    finished: usize,
    current: usize,
    job_id: Option<String>,
    next_poll: Option<Instant>,
    checking: bool,
}

pub(super) fn load(s: &mut State) {
    s.request(Backend::staged, |s, result| match result {
        Ok(groups) => {
            s.tools.staging.groups = Some(groups);
        }
        Err(error) => {
            s.tools.staging.groups.get_or_insert_default();
            s.notice = Some(error);
        }
    });
}

fn discover(s: &mut State) {
    s.tools.staging.activity = Activity::Discover;
    s.request(Backend::stage, |s, result| {
        s.tools.staging.activity = Activity::Idle;
        match result {
            Ok(r) => {
                s.notice = Some(if r.staged == 0 {
                    "Nothing new upstream".into()
                } else {
                    format!("Discovered {}", plural(r.staged, "new track"))
                });
                load(s);
            }
            Err(error) => s.notice = Some(error),
        }
    });
}

fn mark(s: &mut State, ids: Vec<String>, how: Mark) {
    if ids.is_empty() {
        return;
    }
    let requested = ids.clone();
    s.tools.staging.activity = Activity::Mark;
    s.request(
        move |backend| backend.set_staged(&requested, how),
        move |s, result| match result {
            Ok(_) => {
                for id in ids {
                    s.tools.staging.selected.remove(&id);
                }
                s.request(Backend::staged, |s, result| {
                    s.tools.staging.activity = Activity::Idle;
                    match result {
                        Ok(groups) => {
                            s.tools.staging.groups = Some(groups);
                        }
                        Err(error) => s.notice = Some(error),
                    }
                });
            }
            Err(error) => {
                s.tools.staging.activity = Activity::Idle;
                s.notice = Some(error);
            }
        },
    );
}

fn download(s: &mut State) {
    let mut queue = DownloadQueue {
        folders: VecDeque::new(),
        total: 0,
        finished: 0,
        current: 0,
        job_id: None,
        next_poll: None,
        checking: false,
    };
    for group in s.tools.staging.groups.iter().flatten() {
        let count = group
            .rows
            .iter()
            .filter(|t| t.status == Status::Approved)
            .count();
        if count > 0 {
            queue.total += count;
            queue.folders.push_back(group.local_playlist.clone());
        }
    }
    if queue.total > 0 {
        s.tools.staging.activity = Activity::Download(queue);
        next_download(s);
    }
}

fn next_download(s: &mut State) {
    let Activity::Download(queue) = &mut s.tools.staging.activity else {
        return;
    };
    let Some(folder) = queue.folders.pop_front() else {
        let message = format!("Downloaded {}", plural(queue.finished, "track"));
        finish_download(s, message);
        return;
    };
    queue.current = 0;
    s.request(
        move |backend| backend.download_approved(folder),
        |s, result| match result {
            Ok(job) => {
                let error = match job.state {
                    JobState::Running => {
                        if let Activity::Download(queue) = &mut s.tools.staging.activity {
                            queue.current = job.completed;
                            queue.job_id = Some(job.job_id);
                            queue.next_poll = Some(Instant::now() + JOB_POLL);
                        }
                        return;
                    }
                    JobState::Done => {
                        if let Activity::Download(queue) = &mut s.tools.staging.activity {
                            queue.finished += job.total;
                            queue.job_id = None;
                        }
                        None
                    }
                    JobState::Error => Some(
                        job.error
                            .unwrap_or_else(|| format!("Download failed for {}", job.folder)),
                    ),
                };
                match error {
                    Some(error) => finish_download(s, error),
                    None => next_download(s),
                }
            }
            Err(error) => finish_download(s, error),
        },
    );
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let Activity::Download(queue) = &mut s.tools.staging.activity else {
        return false;
    };
    if queue.checking {
        return false;
    }
    let Some(at) = queue.next_poll else {
        return false;
    };
    let now = Instant::now();
    if now < at {
        tx.wake_after(at.saturating_duration_since(now));
        return false;
    }
    let Some(job_id) = queue.job_id.clone() else {
        return false;
    };
    queue.next_poll = None;
    queue.checking = true;
    s.request(
        move |backend| backend.download_job(&job_id),
        |s, result| {
            let error = {
                let Activity::Download(queue) = &mut s.tools.staging.activity else {
                    return;
                };
                queue.checking = false;
                match result {
                    Ok(job) => match job.state {
                        JobState::Running => {
                            queue.current = job.completed;
                            queue.next_poll = Some(Instant::now() + JOB_POLL);
                            return;
                        }
                        JobState::Done => {
                            queue.finished += job.total;
                            queue.job_id = None;
                            None
                        }
                        JobState::Error => Some(
                            job.error
                                .unwrap_or_else(|| format!("Download failed for {}", job.folder)),
                        ),
                    },
                    Err(error) => Some(error),
                }
            };
            match error {
                Some(error) => finish_download(s, error),
                None => next_download(s),
            }
        },
    );
    true
}

fn finish_download(s: &mut State, message: String) {
    s.tools.staging.activity = Activity::Idle;
    s.notice = Some(message);
    load(s);
    s.reload();
}

fn mark_buttons(ids: Vec<String>, numbered: bool, key: &str, busy: bool, k: &Kit) -> El {
    let count = ids.len();
    let mut actions = bar();
    for (name, how) in [("Reject", Mark::Reject), ("Approve", Mark::Approve)] {
        let ids = ids.clone();
        let title = if numbered {
            format!("{name} {count}")
        } else {
            name.into()
        };
        actions = actions.child(action(
            title,
            format!("{key}-{name}"),
            k,
            false,
            busy,
            move |s| {
                mark(s, ids.clone(), how);
            },
        ));
    }
    actions
}

fn track_line(track: &StagedTrack, state: &Staging, k: &Kit) -> El {
    let title = track.title.as_deref().unwrap_or("Untitled");
    let mut heading = bar().child(
        text(title)
            .font(TextStyle::new(14.0, 600.0))
            .color(INK)
            .truncate(),
    );
    for flag in track
        .flags
        .as_deref()
        .unwrap_or("")
        .split(',')
        .filter(|f| !f.is_empty())
    {
        let name = match flag {
            "oversized" => "Big playlist",
            "junk" => "Not music?",
            "unavailable" => "Unavailable",
            "premium" => "Premium only",
            "in-library" => "Already have",
            _ => flag,
        };
        heading = heading.child(badge(name, Tone::Warn));
    }
    let mut metadata = col().grow(1.0).min_w(0.0).child(heading);
    if let Some(artist) = &track.artist {
        metadata = metadata.child(muted(artist.as_str()).truncate());
    }
    let (status, tone) = match track.status {
        Status::Pending => ("Pending", Tone::Neutral),
        Status::Approved => ("Approved", Tone::Ok),
        Status::Rejected => ("Rejected", Tone::Neutral),
        Status::Downloaded => ("Downloaded", Tone::Ok),
    };
    let id = track.video_id.clone();
    line()
        .child(
            Checkbox::new(state.selected.contains(&id))
                .label(format!("Select {title}"))
                .hide_label()
                .on_toggle({
                    let id = id.clone();
                    move |s: &mut State| toggle(&mut s.tools.staging.selected, &id)
                })
                .build(k)
                .key(format!("staged-track-{id}")),
        )
        .child(metadata)
        .child(badge(status, tone))
}

pub(super) fn view(s: &State, k: &Kit) -> (El, Option<El>) {
    let state = &s.tools.staging;
    let busy = !matches!(state.activity, Activity::Idle);
    let mut body = lines();
    if !state.selected.is_empty() {
        body = body.child(
            line()
                .child(label(format!("{} selected", state.selected.len())))
                .child(button("Clear", "staging-clear", k, |s| {
                    s.tools.staging.selected.clear()
                }))
                .child(mark_buttons(
                    state.selected.iter().cloned().collect(),
                    false,
                    "staging-selected",
                    busy,
                    k,
                )),
        );
    }
    let mut has_visible = false;
    let mut approved = 0;
    for group in state.groups.iter().flatten() {
        approved += group
            .rows
            .iter()
            .filter(|t| t.status == Status::Approved)
            .count();
        let visible: Vec<_> = group
            .rows
            .iter()
            .filter(|t| {
                t.status != Status::Downloaded
                    && !(state.hide_rejected && t.status == Status::Rejected)
            })
            .collect();
        if visible.is_empty() {
            continue;
        }
        has_visible = true;
        let name = group.local_playlist.as_str();
        let open = state.open.contains(name);
        let key = format!("staging-{name}");
        let pending: Vec<_> = visible
            .iter()
            .filter(|t| t.status == Status::Pending)
            .map(|t| t.video_id.clone())
            .collect();
        let folder = name.to_owned();
        let mut heading = line()
            .min_h(48.0)
            .child(super::group(name, open, &key, k, move |s| {
                toggle(&mut s.tools.staging.open, &folder)
            }))
            .child(muted(visible.len().to_string()))
            .child(el().grow(1.0));
        if !pending.is_empty() {
            heading = heading.child(mark_buttons(pending, true, &key, busy, k));
        }
        let mut group_card = card().child(heading);
        if open {
            for track in visible {
                group_card = group_card.child(track_line(track, state, k));
            }
        }
        body = body.child(group_card);
    }
    if state.groups.is_none() {
        body = body.child(wait());
    } else if !has_visible {
        body = body.child(empty("Nothing to review"));
    }
    let download_label = match &state.activity {
        Activity::Download(queue) => format!(
            "Downloading {}/{}",
            queue.finished + queue.current,
            queue.total
        ),
        _ if approved > 0 => format!("Download {approved}"),
        _ => "Download".into(),
    };
    let footer = bar()
        .child(
            Checkbox::new(state.hide_rejected)
                .label("Hide rejected")
                .on_toggle(|s: &mut State| {
                    s.tools.staging.hide_rejected = !s.tools.staging.hide_rejected
                })
                .build(k)
                .key("staging-hide-rejected"),
        )
        .child(el().grow(1.0))
        .child(action(
            if matches!(state.activity, Activity::Discover) {
                "Looking…"
            } else {
                "Find new"
            },
            "staging-discover",
            k,
            false,
            busy,
            discover,
        ))
        .child(action(
            download_label,
            "staging-download",
            k,
            true,
            busy || approved == 0,
            download,
        ));
    (body, Some(footer))
}
