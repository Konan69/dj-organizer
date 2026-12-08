use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use actions::{Action, ActionOutcome, Tab as ActionTab};
use backend::Id;
use rune::{Color, El, Key, KeyEvent, TextEdit, TextStyle, Tx, col, el, oklch, row, text};
use rune_kit::{Kit, TextInput};
use serde_json::{Value, json};

use crate::{
    ACCENT, CONTROL, HIGHLIGHT, LINE, MUTED, RAISED, SECONDARY, SURFACE, State, WARN, clickable,
    kit,
};

struct Status {
    text: String,
    error: bool,
}

#[derive(Default)]
pub(crate) struct AgentState {
    pub open: bool,
    input: TextEdit,
    running: bool,
    status: Option<Status>,
    generation: Arc<AtomicU64>,
    child: Arc<Mutex<Option<(u64, Child)>>>,
}

impl Drop for AgentState {
    fn drop(&mut self) {
        kill_child(&self.child);
    }
}

impl AgentState {
    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn cancel(&mut self) {
        self.next_generation();
        self.running = false;
        kill_child(&self.child);
    }

    pub fn close(&mut self) {
        self.cancel();
        self.status = None;
        self.open = false;
    }
}

fn kill_child(slot: &Mutex<Option<(u64, Child)>>) {
    let child = slot.lock().unwrap().take().map(|(_, child)| child);
    if let Some(mut child) = child {
        let _ = child.kill();
        let _ = child.wait();
    }
}

pub(crate) fn on_key_capture(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let toggle = (event.is_command('k') && !event.mods.shift && !event.mods.alt)
        || (matches!(&event.key, Key::Text(k) if k.eq_ignore_ascii_case("k"))
            && (event.mods.ctrl || event.mods.cmd)
            && !event.mods.shift
            && !event.mods.alt);
    if toggle {
        if s.agent.open {
            s.agent.close();
            tx.blur();
        } else {
            s.menu = false;
            s.set_picker = None;
            s.agent.open = true;
            s.agent.input = TextEdit::default();
            s.agent.status = None;
            tx.focus("command-bar-input", true);
        }
        return true;
    }
    if event.key == Key::Escape && s.agent.open {
        s.agent.close();
        tx.blur();
        return true;
    }
    false
}

fn parse_tab(name: &str) -> Option<ActionTab> {
    match name.trim().to_ascii_lowercase().as_str() {
        "library" => Some(ActionTab::Library),
        "set" => Some(ActionTab::Set),
        "studio" => Some(ActionTab::Studio),
        "practise" | "practice" => {
            Some(ActionTab::Practise)
        }
        "perform" => Some(ActionTab::Perform),
        "learn" => Some(ActionTab::Learn),
        _ => None,
    }
}

fn tab_label(tab: ActionTab) -> &'static str {
    match tab {
        ActionTab::Library => "Library",
        ActionTab::Set => "Set",
        ActionTab::Studio => "Studio",
        ActionTab::Practise => "Practice",
        ActionTab::Perform => "Perform",
        ActionTab::Learn => "Learn",
    }
}

fn parse_command(raw: &str) -> Result<Option<Action>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.starts_with('{') {
        return serde_json::from_str::<Action>(trimmed)
            .map(Some)
            .map_err(|error| format!("Invalid action JSON: {error}"));
    }
    let mut parts = trimmed.split_whitespace();
    let head = parts.next().unwrap_or_default().to_ascii_lowercase();
    let rest = trimmed[head.len()..].trim();
    match head.as_str() {
        "pause" if rest.is_empty() => Ok(Some(Action::PreviewPause)),
        "play" => Ok(rest.parse::<Id>().ok().map(|track| Action::PreviewPlay { track })),
        "tab" => Ok(parse_tab(rest).map(|tab| Action::ShowTab { tab })),
        "analyze" if rest.is_empty() => Ok(Some(Action::AnalyzeTracks { tracks: None })),
        "analyze" => {
            let ids = rest
                .split_whitespace()
                .map(str::parse::<Id>)
                .collect::<Result<Vec<_>, _>>()
                .ok();
            Ok(ids.map(|tracks| Action::AnalyzeTracks {
                tracks: Some(tracks),
            }))
        }
        "sets" if rest.is_empty() => Ok(Some(Action::ListSets)),
        "gaps" if rest.is_empty() => Ok(Some(Action::SetGaps { set_id: None })),
        "search" if !rest.is_empty() => Ok(Some(Action::SearchTracks {
            query: Some(rest.to_owned()),
            playlist_id: None,
            key: None,
            bpm_min: None,
            bpm_max: None,
            limit: Some(10),
        })),
        "new" => {
            let lower = rest.to_ascii_lowercase();
            if lower.starts_with("set ") {
                let name = rest[4..].trim();
                if !name.is_empty() {
                    return Ok(Some(Action::CreateSet {
                        name: name.to_owned(),
                        from_current: None,
                    }));
                }
            }
            Ok(None)
        }
        "open" => {
            let lower = rest.to_ascii_lowercase();
            if lower.starts_with("set ") {
                let id = rest[4..].trim();
                if !id.is_empty() && !id.contains(char::is_whitespace) {
                    return Ok(Some(Action::OpenSet { id: id.to_owned() }));
                }
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

fn summarize_outcome(action: &Action, outcome: &ActionOutcome) -> String {
    match action {
        Action::PreviewPlay { track } => format!("Playing track {track}"),
        Action::PreviewPause => "Paused preview".into(),
        Action::ShowTab { tab } => format!("Switched to {}", tab_label(*tab)),
        Action::SelectTrack { track } => format!("Selected track {track}"),
        Action::AnalyzeTracks { .. } => {
            let count = outcome.data["enqueued"].as_u64().unwrap_or(0);
            if count == 0 {
                "No tracks queued for analysis".into()
            } else if count == 1 {
                "Queued 1 track for analysis".into()
            } else {
                format!("Queued {count} tracks for analysis")
            }
        }
        Action::ListSets => {
            let sets = outcome.data.as_array().map(Vec::as_slice).unwrap_or(&[]);
            if sets.is_empty() {
                "No saved sets".into()
            } else {
                let names = sets
                    .iter()
                    .take(4)
                    .filter_map(|item| item["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                if sets.len() > 4 {
                    format!("{} sets: {names}, …", sets.len())
                } else {
                    format!("{} sets: {names}", sets.len())
                }
            }
        }
        Action::CreateSet { name, .. } => format!("Created set {name}"),
        Action::OpenSet { .. } => {
            let name = outcome.data["draft"]["name"].as_str().unwrap_or("set");
            format!("Opened {name}")
        }
        Action::SearchTracks { .. } => {
            let tracks = outcome.data.as_array().map(Vec::as_slice).unwrap_or(&[]);
            if tracks.is_empty() {
                "No matching tracks".into()
            } else {
                let preview = tracks
                    .iter()
                    .take(3)
                    .map(|item| {
                        let title = item["title"]
                            .as_str()
                            .filter(|v| !v.is_empty())
                            .or_else(|| item["filename"].as_str())
                            .unwrap_or("Track");
                        let id = item["id"].as_i64().unwrap_or(0);
                        format!("{title} (#{id})")
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                if tracks.len() > 3 {
                    format!("{} matches: {preview}, …", tracks.len())
                } else {
                    format!("{} matches: {preview}", tracks.len())
                }
            }
        }
        Action::SetGaps { .. } => {
            let gaps = outcome.data.as_array().map(Vec::as_slice).unwrap_or(&[]);
            if gaps.is_empty() {
                "No gaps in active set".into()
            } else if gaps.len() == 1 {
                "1 gap in active set".into()
            } else {
                format!("{} gaps in active set", gaps.len())
            }
        }
        Action::DeckLoad { deck, track, .. } => format!("Loaded track {track} on Deck {deck}"),
        Action::DeckTransport {
            deck,
            playing,
            cue,
            seek_sec,
            jump_bars,
        } => {
            if let Some(bars) = jump_bars {
                format!("Jumped Deck {deck} by {bars:+} bars")
            } else if *cue == Some(true) {
                format!("Cued Deck {deck}")
            } else if let Some(true) = playing {
                format!("Playing Deck {deck}")
            } else if let Some(false) = playing {
                format!("Paused Deck {deck}")
            } else if let Some(sec) = seek_sec {
                format!("Moved Deck {deck} to {:.1}s", sec)
            } else {
                format!("Updated Deck {deck}")
            }
        }
        Action::StartDrill { bars, .. } => {
            let bars = bars.unwrap_or(16);
            format!("Loaded {bars}-bar drill on Deck 1 and Deck 2")
        }
        Action::RecordAttempt { .. } => outcome.data["diagnostics"]["summary"]
            .as_str()
            .filter(|s| !s.is_empty())
            .map_or_else(|| "Saved practice take".into(), str::to_owned),
        Action::DecomposeMix { .. } => {
            let count = outcome.data["segments"]
                .as_array()
                .map_or(0, Vec::len);
            if count == 0 {
                "No timestamped tracks found in this mix".into()
            } else if count == 1 {
                "Broke down 1 track from this mix".into()
            } else {
                format!("Broke down {count} tracks from this mix")
            }
        }
        Action::SendMixToSet { .. } => {
            let added = outcome.data["added_tracks"].as_u64().unwrap_or(0);
            let name = outcome.data["draft"]["name"].as_str().unwrap_or("set");
            if added == 1 {
                format!("Sent 1 track to {name}")
            } else {
                format!("Sent {added} tracks to {name}")
            }
        }
        Action::SaveLearnVideo { .. } => {
            let title = outcome.data["video"]["title"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("video");
            format!("Saved {title}")
        }
        _ => match &outcome.data {
            Value::Null => "Done".into(),
            other => one_line(&other.to_string()),
        },
    }
}

fn one_line(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn extract_opencode_reply(stdout: &str, stderr: &str, success: bool) -> Result<String, String> {
    let mut parts = Vec::new();
    let mut last_error = None;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(value) = serde_json::from_str::<Value>(trimmed) {
            if let Some(msg) = value
                .pointer("/error/message")
                .or_else(|| value.pointer("/error"))
                .and_then(Value::as_str)
                .map(one_line)
                .filter(|s| !s.is_empty())
            {
                last_error = Some(msg);
            }
            if let Some(msg) = value
                .pointer("/part/text")
                .and_then(Value::as_str)
                .map(one_line)
                .filter(|s| !s.is_empty())
            {
                parts.push(msg);
            }
        } else {
            let cleaned = one_line(trimmed);
            if !cleaned.is_empty() {
                parts.push(cleaned);
            }
        }
    }
    if let Some(error) = last_error {
        return Err(error);
    }
    if !parts.is_empty() {
        let reply = one_line(&parts.join(" "));
        return if success { Ok(reply) } else { Err(reply) };
    }
    let err = one_line(stderr);
    if !success {
        return Err(if err.is_empty() {
            "OpenCode command failed".into()
        } else {
            err
        });
    }
    Ok(if err.is_empty() { "Done".into() } else { err })
}

fn submit(s: &mut State) {
    let prompt = s.agent.input.text.trim().to_owned();
    if prompt.is_empty() {
        return;
    }
    s.agent.cancel();
    let generation = s.agent.next_generation();
    let parsed = match parse_command(&prompt) {
        Ok(action) => action,
        Err(error) => {
            s.agent.status = Some(Status {
                text: error,
                error: true,
            });
            return;
        }
    };
    let Some((results, wake)) = s.results.clone() else {
        return;
    };
    if let Some(action) = parsed {
        let Some(dispatcher) = s.dispatcher.clone() else {
            s.agent.status = Some(Status {
                text: "Action dispatcher unavailable".into(),
                error: true,
            });
            return;
        };
        s.agent.running = true;
        s.agent.status = Some(Status {
            text: "Running…".into(),
            error: false,
        });
        let active_gen = s.agent.generation.clone();
        if let Err(error) = rune::task::spawn("command-action", move || {
            let outcome = dispatcher
                .dispatch(action.clone())
                .map(|res| summarize_outcome(&action, &res))
                .map_err(|err| format!("{err:#}"));
            if active_gen.load(Ordering::Acquire) != generation {
                return;
            }
            if results
                .send(Box::new(move |s: &mut State| {
                    if s.agent.generation.load(Ordering::Acquire) != generation {
                        return;
                    }
                    s.agent.running = false;
                    s.agent.status = Some(match outcome {
                        Ok(text) => Status { text, error: false },
                        Err(text) => Status { text, error: true },
                    });
                }))
                .is_ok()
            {
                wake();
            }
        }) {
            s.agent.running = false;
            s.agent.status = Some(Status {
                text: error.to_string(),
                error: true,
            });
        }
        return;
    }

    let Some(http) = s.mcp_http.as_ref() else {
        s.agent.status = Some(Status {
            text: "Local MCP server unavailable — use direct commands or JSON actions".into(),
            error: true,
        });
        return;
    };
    let url = http.url();
    let token = http.token.clone();
    let config = json!({
        "mcp": {
            "headroom": {
                "type": "remote",
                "url": url,
                "headers": {
                    "Authorization": format!("Bearer {token}"),
                },
                "enabled": true,
            }
        }
    })
    .to_string();
    let child_slot = s.agent.child.clone();
    let active_gen = s.agent.generation.clone();
    s.agent.running = true;
    s.agent.status = Some(Status {
        text: "Asking OpenCode…".into(),
        error: false,
    });
    if let Err(error) = rune::task::spawn("opencode-sidecar", move || {
        let outcome = run_opencode(
            &prompt,
            &url,
            &token,
            &config,
            generation,
            &active_gen,
            &child_slot,
        );
        if active_gen.load(Ordering::Acquire) != generation {
            return;
        }
        if results
            .send(Box::new(move |s: &mut State| {
                if s.agent.generation.load(Ordering::Acquire) != generation {
                    return;
                }
                s.agent.running = false;
                s.agent.status = Some(match outcome {
                    Ok(text) => Status { text, error: false },
                    Err(text) => Status { text, error: true },
                });
            }))
            .is_ok()
        {
            wake();
        }
    }) {
        s.agent.running = false;
        s.agent.status = Some(Status {
            text: error.to_string(),
            error: true,
        });
    }
}

fn run_opencode(
    prompt: &str,
    url: &str,
    token: &str,
    config: &str,
    generation: u64,
    active_gen: &AtomicU64,
    child_slot: &Mutex<Option<(u64, Child)>>,
) -> Result<String, String> {
    if active_gen.load(Ordering::Acquire) != generation {
        return Err("Cancelled".into());
    }
    let mut child = match Command::new("opencode")
        .args(["run", "--archived", "--format", "json", prompt])
        .env("OPENCODE_CONFIG_CONTENT", config)
        .env("HEADROOM_MCP_URL", url)
        .env("HEADROOM_MCP_TOKEN", token)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err("OpenCode CLI not found — use direct commands or JSON actions".into());
        }
        Err(error) => return Err(format!("Could not start OpenCode: {error}")),
    };
    let mut stdout = child.stdout.take();
    let mut stderr = child.stderr.take();
    {
        let mut slot = child_slot.lock().unwrap();
        if active_gen.load(Ordering::Acquire) != generation {
            drop(slot);
            let _ = child.kill();
            let _ = child.wait();
            return Err("Cancelled".into());
        }
        *slot = Some((generation, child));
    }
    let (out_text, err_text) = std::thread::scope(|scope| {
        let err_reader = scope.spawn(move || {
            let mut buf = String::new();
            if let Some(mut pipe) = stderr.take() {
                let _ = pipe.read_to_string(&mut buf);
            }
            buf
        });
        let mut out_buf = String::new();
        if let Some(mut pipe) = stdout.take() {
            let _ = pipe.read_to_string(&mut out_buf);
        }
        let err_buf = err_reader.join().unwrap_or_default();
        (out_buf, err_buf)
    });
    let child = {
        let mut slot = child_slot.lock().unwrap();
        if slot.as_ref().is_some_and(|(stored, _)| *stored == generation) {
            slot.take().map(|(_, child)| child)
        } else {
            None
        }
    };
    let status = child.and_then(|mut child| child.wait().ok());
    if active_gen.load(Ordering::Acquire) != generation {
        return Err("Cancelled".into());
    }
    let success = status.is_some_and(|s| s.success());
    extract_opencode_reply(&out_text, &err_text, success)
}

pub(crate) fn view(s: &State, k: &Kit) -> Option<El> {
    if !s.agent.open {
        return None;
    }
    let busy = s.agent.running;
    let input = TextInput::new(&s.agent.input)
        .placeholder("Command or ask…")
        .label("Command bar")
        .height(36.0)
        .width(None)
        .text_style(TextStyle::new(14.0, 500.0))
        .plain()
        .on_edit(|s: &mut State| &mut s.agent.input)
        .on_submit(|s, _| submit(s))
        .on_key(|s: &mut State, e, tx| {
            if e.key == Key::Escape {
                s.agent.close();
                tx.blur();
                true
            } else {
                false
            }
        })
        .build(k)
        .key("command-bar-input")
        .grow(1.0)
        .min_w(0.0);

    let mut bar_row = row()
        .h(48.0)
        .px(14.0)
        .gap(10.0)
        .center_y()
        .child(kit::icon("sparkle", 15.0, if busy { ACCENT } else { MUTED }))
        .child(input);

    if busy {
        bar_row = bar_row.child(clickable(
            el().h(26.0)
                .px(8.0)
                .center()
                .radius(6.0)
                .fill(CONTROL)
                .border(1.0, LINE)
                .child(
                    text("Stop")
                        .font(TextStyle::new(12.0, 600.0))
                        .color(SECONDARY),
                ),
            "Cancel command",
            "command-bar-cancel",
            |s| {
                s.agent.cancel();
                s.agent.status = Some(Status {
                    text: "Cancelled".into(),
                    error: false,
                });
            },
        ));
    }

    let mut panel = col()
        .key("command-bar")
        .role("dialog")
        .label("Command bar")
        .w(560.0)
        .max_w(560.0)
        .radius(12.0)
        .clip_rounded(12.0)
        .fill(RAISED)
        .border(1.0, if busy { ACCENT.alpha(0.5) } else { HIGHLIGHT })
        .shadow(12.0, 32.0, Color::BLACK.alpha(0.65))
        .modal(true, |s: &mut State| s.agent.close())
        .on_mount(|_: &mut State, tx| tx.focus("command-bar-input", true))
        .child(bar_row);

    if let Some(status) = &s.agent.status {
        panel = panel
            .child(el().h(1.0).fill(LINE))
            .child(
                row()
                    .px(14.0)
                    .py(10.0)
                    .fill(SURFACE.alpha(0.7))
                    .child(
                        text(&status.text)
                            .font(TextStyle::new(12.5, 500.0))
                            .color(if status.error { WARN } else { SECONDARY })
                            .truncate()
                            .grow(1.0)
                            .min_w(0.0),
                    ),
            );
    }

    Some(
        col()
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .child(
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(oklch(0.0, 0.0, 0.0).alpha(0.45))
                    .a11y_hidden(),
            )
            .child(
                row()
                    .w_full()
                    .justify_center()
                    .pt(74.0)
                    .px(24.0)
                    .child(panel),
            ),
    )
}
