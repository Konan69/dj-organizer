mod changes;
mod staging;
mod stores;
mod upstream;

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use backend::{Backend, Id};
use rune::{El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, oklch, row, text};
use rune_kit::{Button, ButtonVariant, CheckboxColors, ControlSize, Kit};

use crate::{INK, MUTED, RAISED, SURFACE, State, button, kit};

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
            Self::Changes => "Review changes",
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

pub(crate) fn menu(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    use rune_kit::{Menu, MenuItem, Placement};
    let trigger = crate::clickable(
        row().h(34.0).px(10.0).gap(7.0).radius(6.0).center_y().hover_fill(RAISED)
            .child(text("Tools").font(TextStyle::new(14.0, 550.0)).color(crate::SECONDARY))
            .child(kit::icon("chevronDown", 16.0, MUTED)),
        "Library tools", "library-tools", |s| {
            s.set_picker = None;
            s.menu = !s.menu;
        },
    );
    let mut menu = Menu::new("tools").trigger(trigger).open(s.menu)
        .placement(Placement::BottomEnd).min_width(270.0).surface_fill(RAISED)
        .on_close(|s: &mut State| s.menu = false);
    for tool in [Tool::Staging, Tool::Upstream, Tool::Duplicates, Tool::Stores, Tool::Changes, Tool::Ops] {
        if tool == Tool::Stores { menu = menu.separator(); }
        let mut item = MenuItem::new(tool.label()).key(tool.label());
        if let Some(data) = &s.data {
            if tool == Tool::Duplicates && data.counts.duplicates > 0 {
                item = item.badge(data.counts.duplicates.to_string());
            } else if tool == Tool::Changes && data.pending_rekordbox > 0 {
                let n = data.pending_rekordbox;
                let count = if data.rekordbox_stale { format!("About {n}") } else { n.to_string() };
                item = item.description(format!("{count} pending for Rekordbox"));
            }
        }
        menu = menu.item(item.on_select(move |s: &mut State| {
            s.menu = false;
            s.modal = Some(tool);
            on_open(s, tool);
        }));
    }
    menu.separator().group_label("Library analysis")
        .item(MenuItem::new("Analyze tracks").key("analyze-missing")
            .description("Fill in missing beat grids and waveforms")
            .on_select(|s: &mut State| s.analyze_missing(false)))
        .item(MenuItem::new("Analyze energy & cues").key("analyze-energy-cues")
            .description("Energy, vibes, song sections, keys & cues")
            .on_select(|s: &mut State| s.analyze_missing_energy_cues()))
        .item(MenuItem::new("Measure loudness").key("upgrade-library-loudness")
            .description("Optional for auto-gain")
            .on_select(|s: &mut State| s.analyze_missing(true)))
        .build(k, layer)
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    staging::poll(s, tx) | upstream::poll(s, tx)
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
    kit.metrics.checkbox = Some(CheckboxColors {
        fill: crate::ACCENT,
        border: crate::ACCENT,
        mark: SURFACE,
    });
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
    let compact = footer.is_none() && matches!(tool, Tool::Changes | Tool::Duplicates);
    let mut panel = col()
        .role("dialog")
        .label(tool.title())
        .w_full()
        .max_w(if compact { 640.0 } else { 880.0 })
        .max_h(880.0)
        .min_h(0.0)
        .shrink()
        .fill(SURFACE)
        .radius(16.0)
        .border(1.0, INK.alpha(0.15))
        .modal(true, |s: &mut State| s.modal = None)
        .child(
            row()
                .center_y()
                .justify_between()
                .pl(20.0)
                .pr(12.0)
                .py(14.0)
                .child(
                    el().h(1.0)
                        .fill(INK.alpha(0.08))
                        .pin(Some(0.0), None, Some(0.0), Some(0.0)),
                )
                .child(
                    text(tool.title())
                        .font(TextStyle::new(17.0, 650.0))
                        .color(INK),
                )
                .child(
                    Button::new("Close")
                        .variant(ButtonVariant::Ghost)
                        .label_with(|_, ink| kit::icon("x", 18.0, ink))
                        .on_press(|s: &mut State| s.modal = None)
                        .build(k)
                        .size(36.0, 36.0)
                        .key("close-tool"),
                ),
        )
        .child(
            k.scroll_bar(
                col()
                    .key(format!("tool-body-{}", tool.title()))
                    .shrink()
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(body.padding(20.0)),
            ),
        );
    if let Some(footer) = footer {
        panel = panel.child(
            footer
                .px(20.0)
                .py(14.0)
                .child(el().h(1.0).fill(INK.alpha(0.08)).pin(
                    Some(0.0),
                    Some(0.0),
                    Some(0.0),
                    None,
                )),
        );
    }
    rune_kit::root(
        col()
            .center()
            .padding(24.0)
            .child(
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .fill(oklch(0.0, 0.0, 0.0).alpha(0.55))
                    .a11y_hidden(),
            )
            .child(panel),
        overlays,
    )
}

fn lines() -> El {
    col().gap(8.0)
}

fn bar() -> El {
    row().center_y().gap(10.0)
}

fn line() -> El {
    bar()
        .min_h(44.0)
        .px(14.0)
        .py(8.0)
        .child(
            el().h(1.0)
                .fill(INK.alpha(0.08))
                .pin(Some(0.0), Some(0.0), Some(0.0), None),
        )
}

fn card() -> El {
    col().radius(12.0).fill(RAISED).clip_rounded(12.0)
}

fn segments() -> El {
    row().w_fit().padding(3.0).radius(8.0).fill(crate::CONTROL)
}

fn label(value: impl Into<String>) -> El {
    text(value.into())
        .font(TextStyle::new(14.0, 500.0))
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
        body = body.child(
            line()
                .radius(12.0)
                .fill(RAISED)
                .child(el().w(width).h(14.0).radius(4.0).fill(crate::CONTROL)),
        );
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
    let value = value.into();
    match tone {
        Tone::Neutral => kit::chip(&value, kit::Tone::Neutral),
        Tone::Warn => kit::format_badge(&value),
        Tone::Danger => kit::chip(&value, kit::Tone::Danger),
        Tone::Ok => kit::chip(&value, kit::Tone::Ok),
    }
}

fn mark(value: impl Into<String>, tone: Tone) -> El {
    row().w(84.0).child(badge(value, tone))
}

fn group(
    title: &str,
    open: bool,
    key: impl Into<String>,
    k: &Kit,
    toggle: impl Fn(&mut State) + 'static,
) -> El {
    let arrow = if open { "chevronDown" } else { "chevronRight" };
    let display = title.to_owned();
    Button::new(title)
        .variant(ButtonVariant::Ghost)
        .expanded(open)
        .label_with(move |_, ink| {
            bar().min_w(0.0).child(kit::icon(arrow, 16.0, MUTED)).child(
                text(display)
                    .font(TextStyle::new(14.0, 600.0))
                    .color(ink)
                    .truncate(),
            )
        })
        .on_press(toggle)
        .build(k)
        .key(key)
        .justify_start()
        .h(32.0)
        .px(0.0)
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
    let name = name.into();
    let key = key.into();
    let icon = match key.as_str() {
        "staging-discover" | "ytm-rescan" => Some("search"),
        "ytm-refresh" | "stores-refresh" => Some("sync"),
        "staging-selected-Approve" => Some("check"),
        _ if name == "Dismiss" => Some("x"),
        _ => None,
    };
    let mut button = Button::new(&name)
        .variant(if primary {
            ButtonVariant::Submit
        } else if key == "ytm-rescan"
            || name == "Dismiss"
            || key.starts_with("staging-") && key.ends_with("-Reject")
        {
            ButtonVariant::Ghost
        } else if key == "staging-discover" {
            ButtonVariant::Outline
        } else {
            ButtonVariant::Neutral
        })
        .control_size(ControlSize::Large)
        .disabled(disabled)
        .on_press(handler);
    if let Some(icon) = icon {
        button = button.label_with(move |font, ink| {
            row()
                .center_y()
                .gap(6.0)
                .child(kit::icon(icon, 16.0, ink))
                .child(text(name).font(font).color(ink))
        });
    }
    button.build(k).key(key)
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
        .h(28.0)
        .radius(6.0)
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

fn export(
    name: &'static str,
    contents: impl Fn(&Backend) -> anyhow::Result<String> + Clone + Send + 'static,
    filename: String,
    k: &Kit,
) -> El {
    Button::new(name)
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Large)
        .label_with(move |font, ink| {
            row()
                .center_y()
                .gap(6.0)
                .child(kit::icon("export", 16.0, ink))
                .child(text(name).font(font).color(ink))
        })
        .on_press_tx(move |_: &mut State, tx| {
            let contents = contents.clone();
            let options = FileDialogOptions {
                title: name.into(),
                file_name: Some(filename.clone()),
                ..FileDialogOptions::default()
            }
            .filter("Text", &["txt"]);
            tx.save_file(options, move |s: &mut State, answer, _| match answer {
                Ok(Some(file)) => s.request(
                    move |backend| Ok(std::fs::write(file, contents(backend)?)?),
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

/// Poll cadence for yt-dlp download progress. `DownloadManager` keeps job state
/// in memory with no push channel, so dialogs read progress every 1.5 seconds
/// through `tx.wake_after`. No worker thread is held while waiting.
const JOB_POLL: std::time::Duration = std::time::Duration::from_millis(1500);
