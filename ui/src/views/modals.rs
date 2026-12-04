mod changes;
mod staging;
mod stores;
mod upstream;

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use rune::{Color, El, FileDialogOptions, ScrollSpec, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
use serde::Deserialize;

use crate::{INK, MUTED, RAISED, SURFACE, State, api::Id, button};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tool {
    Staging,
    Upstream,
    Stores,
    Changes,
    Duplicates,
    Ops,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Staging => "Pull new music",
            Self::Upstream => "Compare with YouTube Music",
            Self::Stores => "Compare rekordbox and disk",
            Self::Changes => "Changes to apply",
            Self::Duplicates => "Duplicates",
            Self::Ops => "Change log",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Staging => "New tracks",
            Self::Upstream => "YouTube Music",
            Self::Stores => "Rekordbox and disk",
            _ => self.label(),
        }
    }
}

#[derive(Default)]
pub(crate) struct ToolsState {
    staging: staging::Staging,
    upstream: upstream::Upstream,
    stores: stores::Stores,
    ops: stores::Ops,
    changes: changes::Changes,
    duplicates: changes::Duplicates,
}

pub(crate) fn menu(s: &State, k: &Kit) -> El {
    let mut menu = row().fill(SURFACE).padding(8.0).gap(6.0);
    for tool in [
        Tool::Staging,
        Tool::Upstream,
        Tool::Stores,
        Tool::Changes,
        Tool::Duplicates,
        Tool::Ops,
    ] {
        let n = s.data.as_ref().map_or(0, |d| d.counts.duplicates);
        let label = if tool == Tool::Duplicates && n > 0 {
            format!("Duplicates ({n})")
        } else {
            tool.label().into()
        };
        menu = menu.child(button(label, tool.label(), k, move |s| {
            s.menu = false;
            s.modal = Some(tool);
            on_open(s, tool);
        }));
    }
    menu
}

pub(crate) fn on_open(s: &mut State, tool: Tool) {
    match tool {
        Tool::Staging => staging::load(s),
        Tool::Upstream => upstream::load(s),
        Tool::Stores => stores::refresh(s),
        Tool::Changes => changes::load(s),
        Tool::Duplicates => changes::load_duplicates(s),
        Tool::Ops => stores::load_ops(s),
    }
}

pub(crate) fn view(s: &State, tool: Tool, k: &Kit) -> El {
    let mut kit = k.clone();
    kit.c.bg_icon_button_contrast = crate::ACCENT;
    kit.c.submit_fg = SURFACE;
    let k = &kit;
    let mut overlays = Vec::new();
    let (body, footer) = match tool {
        Tool::Staging => staging::view(s, k),
        Tool::Upstream => upstream::view(s, k, &mut overlays),
        Tool::Stores => stores::view(s, k),
        Tool::Changes => changes::view(s, k),
        Tool::Duplicates => changes::duplicates(s, k),
        Tool::Ops => (stores::ops(s, k), None),
    };
    let mut panel = col()
        .role("dialog")
        .label(tool.title())
        .w_full()
        .max_w(920.0)
        .h_full()
        .fill(SURFACE)
        .radius(12.0)
        .border(1.0, RAISED)
        .child(
            row()
                .center_y()
                .justify_between()
                .px(20.0)
                .py(12.0)
                .child(
                    text(tool.title())
                        .font(rune::TextStyle::new(21.0, 650.0))
                        .color(INK),
                )
                .child(button("×", "close-tool", k, |s| s.modal = None).label("Close")),
        )
        .child(
            col()
                .key(format!("tool-body-{}", tool.title()))
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body.padding(16.0)),
        );
    if let Some(footer) = footer {
        panel = panel.child(footer.fill(RAISED).px(16.0).py(10.0));
    }
    row().center().padding(16.0).child(panel).children(overlays)
}

fn lines() -> El {
    col().gap(4.0)
}

fn bar() -> El {
    row().center_y().gap(8.0)
}

fn line() -> El {
    bar().padding(8.0).radius(6.0).fill(RAISED)
}

fn label(value: impl Into<String>) -> El {
    text(value.into())
        .color(INK)
        .grow(1.0)
        .min_w(0.0)
        .truncate()
}

fn muted(value: impl Into<String>) -> El {
    text(value.into())
        .font(rune::TextStyle::new(13.0, 400.0))
        .color(MUTED)
}

fn empty(value: &str) -> El {
    col().center().padding(32.0).child(text(value).color(MUTED))
}

fn wait() -> El {
    let mut body = lines().label("Loading");
    for width in [260.0, 400.0, 340.0, 280.0] {
        body = body.child(line().child(el().w(width).h(14.0).radius(4.0).fill(crate::CONTROL)));
    }
    body
}

#[derive(Clone, Copy)]
enum Tone {
    Neutral,
    Ok,
    Warn,
    Danger,
}

fn badge(value: impl Into<String>, tone: Tone) -> El {
    let color = match tone {
        Tone::Neutral => MUTED,
        Tone::Ok => Color {
            r: 0.32,
            g: 0.65,
            b: 0.28,
            a: 1.0,
        },
        Tone::Warn => Color {
            r: 0.87,
            g: 0.58,
            b: 0.18,
            a: 1.0,
        },
        Tone::Danger => crate::ACCENT,
    };
    text(value.into())
        .font(rune::TextStyle::new(12.0, 550.0))
        .color(color)
        .px(6.0)
        .py(3.0)
        .radius(4.0)
        .fill(crate::CONTROL)
}

fn group(
    title: &str,
    open: bool,
    key: impl Into<String>,
    k: &Kit,
    toggle: impl Fn(&mut State) + 'static,
) -> El {
    let arrow = if open { "⌄" } else { "›" };
    let display = format!("{arrow}  {title}");
    Button::new(title)
        .variant(ButtonVariant::Ghost)
        .expanded(open)
        .label_with(move |font, ink| text(display).font(font).color(ink).truncate())
        .on_press(toggle)
        .build(k)
        .key(key)
        .justify_start()
}

fn toggle<T: Eq + std::hash::Hash + Clone>(items: &mut HashSet<T>, id: &T) {
    if !items.remove(id) {
        items.insert(id.clone());
    }
}

fn action(
    name: impl Into<String>,
    key: impl Into<String>,
    k: &Kit,
    primary: bool,
    disabled: bool,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(name)
        .variant(if primary {
            ButtonVariant::Submit
        } else {
            ButtonVariant::Neutral
        })
        .disabled(disabled)
        .on_press(handler)
        .build(k)
        .key(key)
}

fn segment(
    name: &str,
    key: impl Into<String>,
    k: &Kit,
    active: bool,
    handler: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(name)
        .variant(ButtonVariant::Ghost)
        .pressed(active)
        .on_press(handler)
        .build(k)
        .key(key)
}

fn playlist_name(s: &State, id: Id) -> Option<&str> {
    s.data
        .as_ref()?
        .playlists
        .iter()
        .find(|p| p.id == id)
        .map(|p| p.name.as_str())
}

fn plural(n: usize, noun: &str) -> String {
    format!("{n} {noun}{}", if n == 1 { "" } else { "s" })
}

fn ago(timestamp: Option<u64>) -> String {
    let Some(timestamp) = timestamp.filter(|t| *t != 0) else {
        return "never".into();
    };
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        .saturating_sub(timestamp);
    match seconds {
        0..=59 => format!("{seconds}s ago"),
        60..=3599 => format!("{}m ago", seconds / 60),
        3600..=86399 => format!("{}h ago", seconds / 3600),
        _ => format!("{}d ago", seconds / 86400),
    }
}

fn export(name: &'static str, path: String, filename: String, k: &Kit) -> El {
    Button::new(name)
        .variant(ButtonVariant::Outline)
        .on_press_tx(move |_: &mut State, tx| {
            let path = path.clone();
            let options = FileDialogOptions {
                title: name.into(),
                file_name: Some(filename.clone()),
                ..FileDialogOptions::default()
            }
            .filter("Text", &["txt"]);
            tx.save_file(options, move |s: &mut State, answer, _| match answer {
                Ok(Some(file)) => s.request(
                    move |api| {
                        let contents = api.get_text(&path)?;
                        std::fs::write(file, contents).map_err(|e| e.to_string())
                    },
                    |s, result| s.notice = Some(result.err().unwrap_or_else(|| "Saved".into())),
                ),
                Ok(None) => (),
                Err(error) => s.notice = Some(error.to_string()),
            });
        })
        .build(k)
        .key(name)
}

fn link(name: &str, url: String, key: impl Into<String>, k: &Kit) -> El {
    Button::new(name)
        .variant(ButtonVariant::Ghost)
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            if let Err(error) = tx.open_url(&url) {
                s.notice = Some(error.to_string());
            }
        })
        .build(k)
        .key(key)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DownloadJob {
    job_id: String,
    folder: String,
    state: JobState,
    total: usize,
    completed: usize,
    skipped: Vec<serde::de::IgnoredAny>,
    failed: Vec<serde::de::IgnoredAny>,
    files: Vec<serde::de::IgnoredAny>,
    error: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum JobState {
    Running,
    Done,
    Error,
}

// The download API has no progress stream. Match the web client's 1.5-second polling cadence.
const JOB_POLL: std::time::Duration = std::time::Duration::from_millis(1500);
