use rune_kit::Select;
use serde_json::{Value, json};

use crate::api::{Api, Result};

use super::*;

#[derive(Default)]
pub(super) struct Upstream {
    data: Option<UpstreamData>,
    jobs: Vec<DownloadJob>,
    busy: Option<&'static str>,
    section: Option<Section>,
    diff_open: HashSet<Id>,
    link_picker: Option<String>,
    details: bool,
}

struct UpstreamData {
    status: Status,
    diff: Vec<Diff>,
    candidates: Vec<Candidate>,
    classification: Classification,
}

#[derive(Deserialize)]
struct Status {
    reachable: bool,
    reason: Option<String>,
    owner: Option<String>,
    discovered: usize,
    linked: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Classification {
    upstream_only: Vec<RemotePlaylist>,
    local_only: Vec<LocalPlaylist>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemotePlaylist {
    ytm_id: String,
    title: String,
    fetched_at: Option<u64>,
    count: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalPlaylist {
    name: String,
    local_count: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Candidate {
    ytm_id: String,
    title: String,
    local_playlist_id: Option<Id>,
    fetched_at: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Diff {
    playlist: String,
    local_playlist_id: Id,
    sources: Vec<serde::de::IgnoredAny>,
    ytm_count: usize,
    local_count: usize,
    matched: usize,
    missing_locally: Vec<RemoteTrack>,
    extra_locally: Vec<LocalTrack>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteTrack {
    video_id: String,
    title: Option<String>,
    artist: Option<String>,
    url: String,
}

#[derive(Deserialize)]
struct LocalTrack {
    title: Option<String>,
    artist: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Upstream,
    Local,
    Links,
}

fn fetch(api: &Api) -> Result<UpstreamData> {
    Ok(UpstreamData {
        status: api.get("/ytm/status")?,
        diff: api.get("/ytm/diff")?,
        candidates: api.get("/ytm/candidates")?,
        classification: api.get("/ytm/classify")?,
    })
}

pub(super) fn load(s: &mut State) {
    if s.tools.upstream.busy.is_some() {
        return;
    }
    s.request(fetch, |s, result| match result {
        Ok(data) => {
            let discover = data.status.reachable && data.status.discovered == 0;
            s.tools.upstream.data = Some(data);
            if discover && s.modal == Some(Tool::Upstream) {
                act(
                    s,
                    "Finding your playlists…",
                    "/ytm/discover",
                    json!({}),
                    None,
                );
            }
        }
        Err(error) => s.notice = Some(error),
    });
}

const REFRESHING: &str = "Refreshing…";

fn act(
    s: &mut State,
    label: &'static str,
    path: &'static str,
    body: Value,
    message: Option<String>,
) {
    if s.tools.upstream.busy.is_some() {
        return;
    }
    s.tools.upstream.busy = Some(label);
    s.request(
        move |api| {
            api.post::<Value>(path, body)?;
            Ok(fetch(api))
        },
        move |s, result| {
            s.tools.upstream.busy = None;
            match result {
                Ok(Ok(data)) => {
                    s.tools.upstream.data = Some(data);
                    if let Some(message) = message {
                        s.notice = Some(message);
                    }
                    s.reload();
                }
                Ok(Err(error)) => {
                    s.notice = Some(error);
                    s.reload();
                }
                Err(error) => s.notice = Some(error),
            }
        },
    );
}

fn running(state: &Upstream) -> bool {
    state.jobs.iter().any(|job| job.state == JobState::Running)
}

fn download(s: &mut State, folder: String, body: Value, adopt: Option<String>) {
    if running(&s.tools.upstream) || s.tools.upstream.busy.is_some() {
        return;
    }
    s.tools.upstream.busy = Some(if adopt.is_some() {
        "Creating playlist…"
    } else {
        "Starting…"
    });
    let message = format!("Downloading into “{folder}”");
    s.request(
        move |api| {
            if let Some(id) = adopt {
                api.post::<Value>("/ytm/adopt", json!({ "ytmId": id }))?;
            }
            api.post::<DownloadJob>("/download", body)
        },
        move |s, result| {
            s.tools.upstream.busy = None;
            match result {
                Ok(job) => {
                    s.tools.upstream.jobs.push(job);
                    s.notice = Some(message);
                    poll_downloads(s);
                }
                Err(error) => {
                    s.notice = Some(error);
                    load(s);
                    s.reload();
                }
            }
        },
    );
}

fn poll_downloads(s: &mut State) {
    s.request(
        |api| {
            std::thread::sleep(JOB_POLL);
            api.get("/download")
        },
        |s, result| match result {
            Ok(jobs) => {
                s.tools.upstream.jobs = jobs;
                if running(&s.tools.upstream) {
                    poll_downloads(s);
                } else {
                    load(s);
                    s.reload();
                }
            }
            Err(error) => {
                s.notice = Some(error);
                s.tools
                    .upstream
                    .jobs
                    .retain(|job| job.state != JobState::Running);
                load(s);
                s.reload();
            }
        },
    );
}

fn playlist_url(id: &str) -> String {
    format!("https://music.youtube.com/playlist?list={id}")
}

fn section(
    body: El,
    state: &Upstream,
    section: Section,
    name: &str,
    count: usize,
    warnings: &[usize],
    k: &Kit,
) -> El {
    let key = match section {
        Section::Upstream => "upstream-only",
        Section::Local => "local-only",
        Section::Links => "upstream-links",
    };
    let open = state.section == Some(section);
    let mut header = line().min_h(48.0).child(
        group(name, open, key, k, move |s| {
            let state = &mut s.tools.upstream;
            state.section = (state.section != Some(section)).then_some(section);
            state.link_picker = None;
        })
        .grow(1.0),
    );
    for count in warnings.iter().filter(|n| **n != 0) {
        header = header.child(muted(count.to_string()).color(crate::WARN));
    }
    body.child(card().child(header.child(muted(count.to_string()))))
}

fn only_upstream(items: &[RemotePlaylist], state: &Upstream, k: &Kit) -> El {
    let busy = state.busy.is_some();
    let mut body = lines();
    if items.is_empty() {
        return body.child(line().child(label("None")));
    }
    for item in items {
        let id = item.ytm_id.clone();
        let title = item.title.clone();
        let mut item_row = line().child(
            link(&title, playlist_url(&id), format!("ytm-url-{id}"), k)
                .grow(1.0)
                .min_w(0.0),
        );
        if item.fetched_at.is_some() {
            item_row = item_row.child(muted(plural(item.count.unwrap_or(0), "track")));
        } else {
            let id = id.clone();
            let title = title.clone();
            item_row = item_row.child(action(
                "Load",
                format!("ytm-load-{id}"),
                k,
                false,
                busy,
                move |s| {
                    act(
                        s,
                        "Loading…",
                        "/ytm/refresh",
                        json!({ "ytmIds": [id] }),
                        Some(format!("Loaded “{title}”")),
                    );
                },
            ));
        }
        body = body.child(item_row.child(action(
            "Download",
            format!("ytm-adopt-download-{id}"),
            k,
            false,
            busy || running(state),
            move |s| {
                download(
                    s,
                    title.clone(),
                    json!({ "folder": title, "ytmId": id }),
                    Some(id.clone()),
                );
            },
        )));
    }
    body
}

fn only_local(items: &[LocalPlaylist]) -> El {
    let mut body = lines();
    if items.is_empty() {
        return body.child(line().child(label("None")));
    }
    for item in items {
        let mut row = line().child(label(item.name.as_str()));
        if let Some(count) = item.local_count {
            row = row.child(muted(plural(count, "track")));
        }
        body = body.child(row);
    }
    body
}

fn links(items: &[Candidate], s: &State, k: &Kit, overlays: &mut Vec<El>) -> El {
    let state = &s.tools.upstream;
    let busy = state.busy.is_some();
    let mut body = lines();
    let mut options = vec!["Not linked"];
    if let Some(data) = &s.data {
        options.extend(data.playlists.iter().map(|p| p.name.as_str()));
    }
    for item in items {
        let id = item.ytm_id.clone();
        let title = item.title.clone();
        let current = item
            .local_playlist_id
            .and_then(|id| playlist_name(s, id))
            .unwrap_or("Not linked");
        let mut row = line().child(
            link(&title, playlist_url(&id), format!("ytm-linked-url-{id}"), k)
                .grow(1.0)
                .min_w(0.0),
        );
        if item.local_playlist_id.is_none() {
            let id = id.clone();
            let title = title.clone();
            row = row.child(action(
                "Create",
                format!("ytm-create-{id}"),
                k,
                false,
                busy,
                move |s| {
                    act(
                        s,
                        "Creating playlist…",
                        "/ytm/adopt",
                        json!({ "ytmId": id }),
                        Some(format!("Created “{title}”")),
                    );
                },
            ));
        }
        let mut picker = Select::new(format!("ytm-link-{id}"), &options)
            .label(format!("Local playlist for {title}"))
            .current(Some(current))
            .open(state.link_picker.as_deref() == Some(&id))
            .on_toggle({
                let id = id.clone();
                move |s: &mut State| {
                    let picker = &mut s.tools.upstream.link_picker;
                    *picker = (picker.as_deref() != Some(&id)).then(|| id.clone());
                }
            })
            .on_close(|s: &mut State| s.tools.upstream.link_picker = None)
            .on_choose(move |s: &mut State, value, _| {
                s.tools.upstream.link_picker = None;
                let playlist = s
                    .data
                    .as_ref()
                    .and_then(|data| data.playlists.iter().find(|p| p.name == value));
                if let Some(playlist) = playlist {
                    act(
                        s,
                        "Linking…",
                        "/ytm/link",
                        json!({ "ytmId": id, "localPlaylistId": playlist.id }),
                        Some(format!("Linked to {value}")),
                    );
                } else {
                    act(
                        s,
                        "Unlinking…",
                        "/ytm/unlink",
                        json!({ "ytmId": id }),
                        Some("Unlinked".into()),
                    );
                }
            });
        if busy {
            picker = picker.state(rune_kit::State::Disabled);
        }
        body = body.child(row.child(picker.build(k, overlays)));
    }
    body
}

fn title(artist: Option<&str>, title: Option<&str>) -> String {
    match (artist, title) {
        (Some(artist), Some(title)) => format!("{artist} · {title}"),
        (_, Some(value)) | (Some(value), _) => value.into(),
        _ => "Untitled".into(),
    }
}

fn linked_playlists(items: &[Diff], state: &Upstream, linked: usize, k: &Kit) -> El {
    if items.is_empty() {
        return empty(if linked == 0 {
            "Nothing linked yet"
        } else {
            "Not loaded yet"
        });
    }
    let mut body = lines().child(text("Linked playlists").color(INK).py(8.0));
    for item in items {
        let id = item.local_playlist_id;
        let open = state.diff_open.contains(&id);
        let mut heading = line().min_h(48.0).child(
            group(
                &item.playlist,
                open,
                format!("ytm-diff-{id}"),
                k,
                move |s| {
                    toggle(&mut s.tools.upstream.diff_open, &id);
                },
            )
            .grow(1.0),
        );
        if item.sources.len() > 1 {
            heading = heading.child(badge(plural(item.sources.len(), "source"), Tone::Neutral));
        }
        let missing = item.missing_locally.len();
        if missing > 0 {
            heading = heading.child(badge(format!("{missing} on YouTube only"), Tone::Neutral));
        }
        if !item.extra_locally.is_empty() {
            heading = heading.child(badge(
                format!("{} only here", item.extra_locally.len()),
                Tone::Neutral,
            ));
        }
        let mut group_card =
            card().child(heading.child(muted(format!("{} matched", item.matched))));
        if !open {
            body = body.child(group_card);
            continue;
        }
        group_card = group_card.child(muted(format!(
            "{} on YouTube Music · {} here",
            item.ytm_count, item.local_count
        )));
        if missing != 0 {
            let ids: Vec<_> = item
                .missing_locally
                .iter()
                .map(|t| t.video_id.clone())
                .collect();
            let folder = item.playlist.clone();
            group_card = group_card.child(
                line()
                    .child(label(format!("{missing} not downloaded")))
                    .child(action(
                        format!("Download {missing}"),
                        format!("ytm-download-{id}"),
                        k,
                        false,
                        state.busy.is_some() || running(state),
                        move |s| {
                            download(
                                s,
                                folder.clone(),
                                json!({ "folder": folder, "videoIds": ids }),
                                None,
                            );
                        },
                    )),
            );
        }
        for track in &item.missing_locally {
            let title = title(track.artist.as_deref(), track.title.as_deref());
            group_card = group_card.child(
                line()
                    .child(badge("YouTube only", Tone::Neutral).w(96.0))
                    .child(link(
                        &title,
                        track.url.clone(),
                        format!("ytm-track-{id}-{}", track.video_id),
                        k,
                    )),
            );
        }
        for track in &item.extra_locally {
            group_card = group_card.child(
                line()
                    .child(badge("Only here", Tone::Neutral).w(96.0))
                    .child(label(title(
                        track.artist.as_deref(),
                        track.title.as_deref(),
                    ))),
            );
        }
        if missing == 0 && item.extra_locally.is_empty() {
            group_card = group_card.child(line().child(badge("Same tracks", Tone::Ok)));
        }
        body = body.child(group_card);
    }
    body
}

fn job_line(job: &DownloadJob) -> El {
    let icon = match job.state {
        JobState::Running => "sync",
        JobState::Done => "check",
        JobState::Error => "warning",
    };
    let mut row = line()
        .key(format!("ytm-job-{}", job.job_id))
        .child(kit::icon(icon, 16.0, MUTED))
        .child(label(job.folder.as_str()));
    if !job.skipped.is_empty() {
        row = row.child(badge(
            format!("{} skipped", job.skipped.len()),
            Tone::Neutral,
        ));
    }
    if !job.failed.is_empty() {
        row = row.child(badge(format!("{} failed", job.failed.len()), Tone::Danger));
    }
    if let Some(error) = &job.error {
        row = row.child(muted(error.as_str()).truncate());
    }
    row.child(muted(format!("{}/{}", job.completed, job.total)))
}

pub(super) fn view(s: &State, k: &Kit, overlays: &mut Vec<El>) -> (El, Option<El>) {
    let state = &s.tools.upstream;
    let Some(data) = &state.data else {
        return (wait(), None);
    };
    let status = &data.status;
    if !status.reachable {
        let mut body = lines()
            .child(empty("Can't reach YouTube Music"))
            .child(muted("Check your connection and try again."));
        if let Some(reason) = &status.reason {
            body = body.child(group(
                "Details",
                state.details,
                "upstream-details",
                k,
                |s| {
                    s.tools.upstream.details = !s.tools.upstream.details;
                },
            ));
            if state.details {
                body = body.child(muted(reason.as_str()).wrap());
            }
        }
        return (body, None);
    }
    let mut body = lines();
    for job in &state.jobs {
        if job.state != JobState::Done || !job.files.is_empty() {
            body = body.child(job_line(job));
        }
    }
    let classification = &data.classification;
    let unloaded = classification
        .upstream_only
        .iter()
        .filter(|p| p.fetched_at.is_none())
        .count();
    body = section(
        body,
        state,
        Section::Upstream,
        "Only on YouTube",
        classification.upstream_only.len(),
        &[unloaded],
        k,
    );
    if state.section == Some(Section::Upstream) {
        body = body.child(only_upstream(&classification.upstream_only, state, k));
    }
    body = section(
        body,
        state,
        Section::Local,
        "Only here",
        classification.local_only.len(),
        &[],
        k,
    );
    if state.section == Some(Section::Local) {
        body = body.child(only_local(&classification.local_only));
    }
    let unlinked = data
        .candidates
        .iter()
        .filter(|p| p.local_playlist_id.is_none())
        .count();
    let not_fetched = data
        .candidates
        .iter()
        .filter(|p| p.local_playlist_id.is_some() && p.fetched_at.is_none())
        .count();
    body = section(
        body,
        state,
        Section::Links,
        "Links",
        status.linked,
        &[not_fetched, unlinked],
        k,
    );
    if state.section == Some(Section::Links) {
        body = body.child(links(&data.candidates, s, k, overlays));
    }
    body = body.child(linked_playlists(&data.diff, state, status.linked, k));
    let busy = state.busy.is_some();
    let owner = status
        .owner
        .as_deref()
        .map_or(String::new(), |name| format!("{name} · "));
    let summary = format!(
        "{owner}{} · {} linked",
        plural(status.discovered, "playlist"),
        status.linked
    );
    let footer = bar()
        .child(muted(state.busy.unwrap_or("")).grow(1.0))
        .child(action("Rescan", "ytm-rescan", k, false, busy, |s| {
            act(
                s,
                "Scanning your channel…",
                "/ytm/discover",
                json!({}),
                Some("Channel rescanned".into()),
            );
        }))
        .child(
            action(
                if state.busy == Some(REFRESHING) {
                    REFRESHING.into()
                } else {
                    format!("Refresh {}", status.linked)
                },
                "ytm-refresh",
                k,
                true,
                busy,
                |s| {
                    act(
                        s,
                        REFRESHING,
                        "/ytm/refresh",
                        json!({}),
                        Some("Playlists refreshed".into()),
                    );
                },
            )
            .help(summary),
        );
    (body, Some(footer))
}
