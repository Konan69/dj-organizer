#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod keys;
mod kit;
mod player;
mod views;

use std::collections::HashMap;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use dj_backend::{Backend, Id, LibraryState, prep::TrackFacts};
use player::Preview;
use rune::{
    App, AppSpec, Color, Cx, El, TextEdit, TextStyle, Tx, Waker, col, el, oklch, row, text,
};
use rune_kit::{Button, ButtonVariant, Kit, Placement, TextInput, popover};
use views::library::Library;

const BG: Color = Color {
    r: 0.02315,
    g: 0.02315,
    b: 0.02122,
    a: 1.0,
};
const SURFACE: Color = Color {
    r: 0.01681,
    g: 0.01681,
    b: 0.01521,
    a: 1.0,
};
const RAISED: Color = Color {
    r: 0.03310,
    g: 0.03310,
    b: 0.03071,
    a: 1.0,
};
const CONTROL: Color = Color {
    r: 0.04971,
    g: 0.04817,
    b: 0.04519,
    a: 1.0,
};
const INK: Color = Color {
    r: 0.93011,
    g: 0.93011,
    b: 0.91310,
    a: 1.0,
};
const MUTED: Color = Color {
    r: 0.46869,
    g: 0.46640,
    b: 0.45034,
    a: 1.0,
};
const ACCENT: Color = Color {
    r: 0.99110,
    g: 0.24620,
    b: 0.14413,
    a: 1.0,
};

const SECONDARY: Color = Color {
    r: 0.60717,
    g: 0.60444,
    b: 0.58534,
    a: 1.0,
};
const WARN: Color = Color {
    r: 1.0,
    g: 0.44021,
    b: 0.06336,
    a: 1.0,
};
const LINE: Color = Color {
    r: 1.0,
    g: 1.0,
    b: 1.0,
    a: 0.08,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Library,
    Set,
    Studio,
    Learn,
}

type Update = Box<dyn FnOnce(&mut State) + Send>;

#[derive(Default)]
struct State {
    backend: Option<Arc<Backend>>,
    data: Option<LibraryState>,
    facts: HashMap<Id, TrackFacts>,
    library: Library,
    player: Preview,
    tab: Tab,
    menu: bool,
    set_picker: Option<SetPicker>,
    set_name: TextEdit,
    covers: kit::Covers,
    modal: Option<views::modals::Tool>,
    notice: Option<String>,
    loading: bool,
    reload_id: u64,
    facts_loading: bool,
    results: Option<(Sender<Update>, Waker)>,
    updates: Option<Receiver<Update>>,
    set: views::set::SetState,
    studio: views::studio::StudioState,
    learn: views::learn::LearnState,
    tools: views::modals::ToolsState,
    inflight: u32,
}

impl State {
    fn request<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Backend) -> anyhow::Result<T> + Send + 'static,
        done: impl FnOnce(&mut State, Result<T, String>) + Send + 'static,
    ) {
        let backend = self.backend.clone().expect("backend opened at startup");
        let (results, wake) = self.results.clone().expect("request channel set up");
        match rune::task::spawn("dj-backend", move || {
            let result = work(&backend).map_err(|error| error.to_string());
            if results
                .send(Box::new(move |s: &mut State| {
                    s.inflight -= 1;
                    done(s, result);
                }))
                .is_ok()
            {
                wake();
            }
        }) {
            Ok(()) => self.inflight += 1,
            Err(error) => self.notice = Some(error.to_string()),
        }
    }

    fn reload(&mut self) {
        self.loading = true;
        self.reload_id += 1;
        let reload_id = self.reload_id;
        self.request(Backend::state, move |s, result| {
            if s.reload_id != reload_id {
                return;
            }
            s.loading = false;
            match result {
                Ok(data) => s.install(data),
                Err(error) => s.notice = Some(error),
            }
        });
        if self.facts.is_empty() && !self.facts_loading {
            self.facts_loading = true;
            self.request(Backend::suggestion_model, |s, result| {
                s.facts_loading = false;
                if let Ok(facts) = result {
                    s.facts = facts.tracks.into_iter().map(|t| (t.track_id, t)).collect();
                    s.refresh_rows();
                }
            });
        }
    }

    fn install(&mut self, data: LibraryState) {
        self.data = Some(data);
        self.refresh_rows();
    }

    fn refresh_rows(&mut self) {
        if let Some(data) = &self.data {
            self.library.refresh(data, &self.facts);
            if self.tab == Tab::Studio {
                views::studio::rebuild(self);
            }
        }
    }
}

fn setup(s: &mut State, wake: Waker) {
    s.player.waker = Some(wake.clone());
    s.covers.setup(wake.clone());
    let (results, updates) = mpsc::channel();
    s.results = Some((results, wake));
    s.updates = Some(updates);
    s.reload();
    views::set::ensure_loaded(s);
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    kit::Covers::poll(s);
    let mut changed = s.player.poll(tx);
    changed |= views::studio::poll(s, now, tx);
    while let Some(update) = s.updates.as_ref().and_then(|rx| rx.try_recv().ok()) {
        update(s);
        changed = true;
    }
    changed
}

fn kit() -> Kit {
    let mut kit = Kit::neutral(true);
    kit.c.bg_base = BG;
    kit.c.layer_01 = SURFACE;
    kit.c.layer_02 = RAISED;
    kit.c.surface_raised = RAISED;
    kit.c.bg_button_neutral = CONTROL;
    kit.c.bg_accent = ACCENT;
    kit.c.border_focus = ACCENT;
    kit.c.text_base = INK;
    kit.c.text_muted = MUTED;
    kit.c.text_accent = ACCENT;
    kit
}

fn button(
    label: impl Into<String>,
    key: impl Into<String>,
    kit: &Kit,
    f: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .on_press(f)
        .build(kit)
        .key(key)
}

#[derive(Clone, Copy)]
enum SetPicker {
    List,
    Rename,
    Delete,
}

fn clickable(
    e: El,
    name: impl Into<String>,
    key: impl Into<String>,
    action: impl Fn(&mut State) + 'static,
) -> El {
    e.key(key)
        .label(name)
        .role("button")
        .focusable(true)
        .on_press(action)
}

fn duration(seconds: f64) -> String {
    let hours = (seconds / 3600.0).floor() as usize;
    let minutes = (seconds % 3600.0 / 60.0).round() as usize;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes} min")
    }
}

fn top(s: &State) -> El {
    use views::modals::Tool;
    let mut tabs = row().center_y().gap(4.0);
    for (tab, title, icon) in [
        (Tab::Library, "Library", "library"),
        (Tab::Set, "Set", "playlist"),
        (Tab::Studio, "Studio", "studio"),
        (Tab::Learn, "Learn", "learn"),
    ] {
        let active = s.tab == tab;
        let fg = if active { INK } else { MUTED };
        let mut label = row()
            .h(57.0)
            .px(14.0)
            .center_y()
            .gap(8.0)
            .child(kit::icon(icon, 18.0, if active { ACCENT } else { MUTED }))
            .child(text(title).font(TextStyle::new(14.0, 600.0)).color(fg));
        let count = s.data.as_ref().map_or(0, |d| d.counts.learn_open);
        if tab == Tab::Learn && count > 0 {
            label = label.child(
                text(count.to_string())
                    .font(TextStyle::new(12.0, 600.0))
                    .color(MUTED),
            );
        }
        tabs = tabs.child(clickable(
            col()
                .child(label)
                .child(el().h(3.0).mx(10.0).radius(3.0).fill(if active {
                    ACCENT
                } else {
                    Color::TRANSPARENT
                })),
            title,
            format!("tab-{title}"),
            move |s| {
                s.tab = tab;
                s.menu = false;
                s.set_picker = None;
                s.modal = None;
                match tab {
                    Tab::Set => views::set::on_open(s),
                    Tab::Studio => views::studio::on_open(s),
                    Tab::Learn => views::learn::on_open(s),
                    Tab::Library => {}
                }
            },
        ));
    }
    let (status, tool, stale) = s
        .data
        .as_ref()
        .map_or(("".to_owned(), Tool::Ops, false), |d| {
            if d.pending_rekordbox > 0 {
                (
                    format!(
                        "{}{} to apply",
                        if d.rekordbox_stale { "About " } else { "" },
                        d.pending_rekordbox
                    ),
                    Tool::Changes,
                    d.rekordbox_stale,
                )
            } else if !d.changes_clean {
                ("Changes staged".into(), Tool::Changes, d.rekordbox_stale)
            } else {
                ("In sync".into(), Tool::Ops, d.rekordbox_stale)
            }
        });
    let ok = oklch(0.8, 0.16, 150.0);
    let owed = matches!(tool, Tool::Changes);
    let dot = if owed { WARN } else { ok };
    let set = views::set::summary(s);
    let name = set.as_ref().map_or("Untitled set", |d| d.name.as_str());
    let summary = set.as_ref().map_or("Opening…".into(), |d| {
        let count = d.tracks;
        let mut label = format!("{count} {}", if count == 1 { "track" } else { "tracks" });
        if d.seconds > 0.0 {
            label.push_str(&format!(" · {}", duration(d.seconds)));
        }
        label
    });
    let switch = clickable(
        row()
            .min_w(0.0)
            .max_w(310.0)
            .h(40.0)
            .pl(6.0)
            .pr(10.0)
            .gap(10.0)
            .center_y()
            .radius(8.0)
            .hover_fill(RAISED)
            .child(kit::chip("Set", kit::Tone::Neutral).h(26.0).px(9.0))
            .child(
                col()
                    .min_w(0.0)
                    .child(
                        text(name)
                            .font(TextStyle::new(14.0, 600.0))
                            .color(INK)
                            .truncate(),
                    )
                    .child(
                        text(summary)
                            .font(TextStyle::new(12.0, 500.0))
                            .color(MUTED)
                            .truncate(),
                    ),
            )
            .child(kit::icon("chevronDown", 16.0, MUTED)),
        "Choose set",
        "top-set-picker",
        |s| {
            s.menu = false;
            s.set_picker = if s.set_picker.is_some() {
                None
            } else {
                Some(SetPicker::List)
            };
        },
    );
    row()
        .h(60.0)
        .fill(SURFACE)
        .border_sides([0.0, 0.0, 1.0, 0.0], LINE)
        .pl(16.0)
        .pr(12.0)
        .center_y()
        .gap(16.0)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(12.0)
                .offset(0.0, -8.0)
                .child(
                    row()
                        .gap(10.0)
                        .center_y()
                        .child(
                            el().size(30.0, 30.0)
                                .radius(8.0)
                                .fill(CONTROL)
                                .center()
                                .child(kit::icon("logo", 18.0, INK)),
                        )
                        .child(
                            text("dj-organizer")
                                .font(TextStyle::new(15.0, 700.0).tracking(-0.15))
                                .color(INK),
                        ),
                )
                .child(switch)
                .child(
                    el().size(7.0, 7.0)
                        .radius(7.0)
                        .fill(if views::set::can_switch(s) { ok } else { WARN }),
                ),
        )
        .child(tabs)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_end()
                .center_y()
                .gap(8.0)
                .child(clickable(
                    row()
                        .h(34.0)
                        .px(14.0)
                        .gap(8.0)
                        .center_y()
                        .radius(100.0)
                        .fill(if owed { WARN.alpha(0.16) } else { CONTROL })
                        .child(
                            el().size(7.0, 7.0)
                                .radius(7.0)
                                .fill(if stale { Color::TRANSPARENT } else { dot })
                                .border(if stale { 1.5 } else { 0.0 }, dot),
                        )
                        .child(
                            text(status.clone())
                                .font(TextStyle::new(13.0, 550.0))
                                .color(if owed { WARN } else { SECONDARY }),
                        ),
                    status,
                    "sync-status",
                    move |s| {
                        s.set_picker = None;
                        s.modal = Some(tool);
                        views::modals::on_open(s, tool);
                    },
                ))
                .child(clickable(
                    el().size(38.0, 38.0)
                        .radius(8.0)
                        .center()
                        .hover_fill(CONTROL)
                        .child(kit::icon("more", 18.0, SECONDARY)),
                    "Library tools",
                    "library-tools",
                    |s| {
                        s.set_picker = None;
                        s.menu = !s.menu;
                    },
                )),
        )
}

fn set_menu_item(
    key: impl Into<String>,
    label: &str,
    icon: &str,
    detail: &str,
    active: bool,
    enabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let fg = if !enabled {
        oklch(0.60, 0.004, 100.0)
    } else if icon == "trash" {
        oklch(0.78, 0.15, 10.0)
    } else {
        INK
    };
    let mut item = row()
        .h(34.0)
        .px(10.0)
        .center_y()
        .gap(10.0)
        .radius(6.0)
        .fill(if active { CONTROL } else { Color::TRANSPARENT });
    if !icon.is_empty() {
        item = item.child(kit::icon(
            icon,
            16.0,
            if icon == "trash" { fg } else { MUTED },
        ));
    }
    item = item.child(
        text(label)
            .font(TextStyle::new(14.0, 500.0))
            .color(fg)
            .grow(1.0)
            .min_w(0.0)
            .truncate(),
    );
    if !detail.is_empty() {
        item = item.child(text(detail).font(TextStyle::new(12.0, 500.0)).color(MUTED));
    }
    if enabled {
        clickable(item.hover_fill(CONTROL), label, key, action)
    } else {
        item
    }
}

fn set_picker(s: &State, k: &Kit, mode: SetPicker) -> El {
    use views::set;
    let entries = set::sets(s);
    let active = entries.iter().find(|entry| entry.active);
    let mut menu = col().key("top-set-menu").w(300.0).padding(6.0);
    match mode {
        SetPicker::List => {
            let mut sets = col();
            let ready = set::can_switch(s);
            for entry in &entries {
                let id = entry.id.clone();
                let active = entry.active;
                sets = sets.child(set_menu_item(
                    format!("set-choice-{id}"),
                    &entry.name,
                    if active { "check" } else { "" },
                    &format!("{} tracks", entry.tracks),
                    active,
                    active || ready,
                    move |s| {
                        s.set_picker = None;
                        if !active {
                            set::open_set(s, &id);
                        }
                    },
                ));
            }
            menu = menu
                .child(
                    text("Your sets")
                        .font(TextStyle::new(12.0, 600.0))
                        .color(MUTED)
                        .px(10.0)
                        .py(8.0),
                )
                .child(
                    col()
                        .max_h(320.0)
                        .min_h(0.0)
                        .scroll(rune::ScrollSpec::default())
                        .child(sets),
                )
                .child(el().h(1.0).mx(4.0).my(5.0).fill(LINE))
                .child(set_menu_item(
                    "top-set-new",
                    "New empty set",
                    "plus",
                    "",
                    false,
                    ready,
                    |s| {
                        s.set_picker = None;
                        set::create_set(s, "New set", false);
                    },
                ))
                .child(set_menu_item(
                    "top-set-duplicate",
                    "Duplicate this set",
                    "playlist",
                    "",
                    false,
                    ready,
                    |s| {
                        s.set_picker = None;
                        let summary = set::summary(s);
                        let name = summary.as_ref().map_or("My set", |set| set.name.as_str());
                        set::create_set(s, &format!("{name} copy"), true);
                    },
                ))
                .child(set_menu_item(
                    "top-set-rename",
                    "Rename…",
                    "edit",
                    "",
                    false,
                    ready,
                    |s| {
                        let summary = set::summary(s);
                        let name = summary.as_ref().map_or("", |d| d.name.as_str());
                        s.set_name = TextEdit::new(name);
                        s.set_picker = Some(SetPicker::Rename);
                    },
                ))
                .child(set_menu_item(
                    "top-set-delete",
                    "Delete this set…",
                    "trash",
                    "",
                    false,
                    ready && entries.len() > 1,
                    |s| s.set_picker = Some(SetPicker::Delete),
                ));
        }
        SetPicker::Rename => {
            fn rename(s: &mut State) {
                let name = s.set_name.text.trim().to_owned();
                if !name.is_empty() && name.chars().count() <= 120 {
                    s.set_picker = None;
                    if let Some(active) = set::sets(s)
                        .into_iter()
                        .find(|entry| entry.active && entry.name != name)
                    {
                        set::rename_set(s, &active.id, &name);
                    }
                }
            }
            menu = menu.child(
                col()
                    .padding(8.0)
                    .gap(4.0)
                    .child(
                        text("Set name")
                            .font(TextStyle::new(13.0, 550.0))
                            .color(SECONDARY),
                    )
                    .child(
                        TextInput::new(&s.set_name)
                            .label("Set name")
                            .on_edit(|s: &mut State| &mut s.set_name)
                            .on_submit(|s, _| rename(s))
                            .build(k)
                            .key("top-set-name"),
                    )
                    .child(
                        row()
                            .mt(10.0)
                            .gap(8.0)
                            .justify_end()
                            .child(button("Cancel", "top-set-cancel", k, |s| {
                                s.set_picker = Some(SetPicker::List)
                            }))
                            .child(button("Save name", "top-set-save", k, rename)),
                    ),
            );
        }
        SetPicker::Delete => {
            let name = active.map_or("Untitled set", |d| d.name.as_str());
            menu = menu.child(
                col()
                    .padding(8.0)
                    .gap(8.0)
                    .child(text(format!("Delete the set “{name}”?")).color(INK))
                    .child(text("Your music and playlists are untouched.").color(MUTED))
                    .child(
                        row()
                            .gap(8.0)
                            .justify_end()
                            .child(button("Cancel", "top-set-cancel", k, |s| {
                                s.set_picker = Some(SetPicker::List)
                            }))
                            .child(button(
                                "Delete this set",
                                "top-set-confirm-delete",
                                k,
                                |s| {
                                    s.set_picker = None;
                                    if let Some(active) =
                                        set::sets(s).into_iter().find(|entry| entry.active)
                                    {
                                        set::delete_set(s, &active.id);
                                    }
                                },
                            )),
                    ),
            );
        }
    }
    popover::anchored(
        k,
        popover::raised(k, menu, 12.0).border(1.0, LINE),
        "top-set-picker",
        Placement::BottomStart,
        6.0,
    )
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let k = kit();
    let mut layer = Vec::new();
    let body = if s.data.is_none() {
        let center = col().gap(12.0).center().child(
            text(if s.loading {
                "Opening your library…"
            } else {
                "Couldn't load your library"
            })
            .font(rune::TextStyle::new(24.0, 650.0))
            .color(INK),
        );
        if s.loading {
            center
        } else {
            center.child(button("Try again", "retry-library", &k, |s| {
                s.notice = None;
                s.reload();
            }))
        }
    } else {
        match s.tab {
            Tab::Library => views::library::view(s, &k, &mut layer),
            Tab::Set => views::set::view(s, &k),
            Tab::Studio => views::studio::view(s, &k),
            Tab::Learn => views::learn::view(s, &k),
        }
    };
    let mut shell = col().w_full().h_full().fill(BG).child(top(s));
    if s.menu {
        shell = shell.child(views::modals::menu(s, &k));
    }
    shell = shell.child(body.grow(1.0).min_h(0.0));
    if matches!(s.tab, Tab::Library | Tab::Set) {
        shell = shell.child(player::view(s, &k));
    }
    if let Some(notice) = &s.notice {
        shell = shell.child(
            row()
                .fill(SURFACE)
                .px(16.0)
                .center_y()
                .gap(12.0)
                .child(text(notice).color(INK).grow(1.0))
                .child(button("Dismiss", "dismiss-notice", &k, |s| s.notice = None)),
        );
    }
    if let Some(mode) = s.set_picker {
        layer.push(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .on_press(|s: &mut State| s.set_picker = None),
        );
        layer.push(set_picker(s, &k, mode));
    }
    if let Some(tool) = s.modal {
        layer.push(
            views::modals::view(s, tool, &k)
                .absolute(0.0, 0.0)
                .w_full()
                .h_full(),
        );
    }
    rune_kit::root(shell, layer)
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command
        .as_deref()
        .is_some_and(|arg| arg == "--import-legacy")
    {
        let Some(path) = args.next().filter(|_| args.next().is_none()) else {
            eprintln!("Usage: dj-organizer --import-legacy <path>");
            return ExitCode::FAILURE;
        };
        return match Backend::open().and_then(|backend| backend.import_legacy(Path::new(&path))) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Could not import the legacy library: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    if command
        .as_deref()
        .is_some_and(|arg| arg == "--import-rekordbox")
    {
        if args.next().is_some() {
            eprintln!("Usage: dj-organizer --import-rekordbox");
            return ExitCode::FAILURE;
        }
        return match Backend::open()
            .and_then(|backend| backend.import_rekordbox())
            .and_then(|report| report.to_json())
        {
            Ok(json) => {
                println!("{json}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("Could not import the rekordbox library: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    if !rune::is_headless() && !rune::single_instance("dj-organizer") {
        return ExitCode::SUCCESS;
    }
    let backend = match Backend::open() {
        Ok(backend) => Arc::new(backend),
        Err(error) => {
            eprintln!("Could not open the library: {error:#}");
            return ExitCode::FAILURE;
        }
    };
    let spec = AppSpec {
        fonts: &[include_bytes!("../assets/Manrope-Variable.ttf")],
        families: ("Manrope ExtraLight", "Manrope ExtraLight"),
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(views::library::on_key),
        ..AppSpec::new("dj-organizer", (1280.0, 800.0), State::default, view)
    };
    App::new(spec)
        .init(move || State {
            backend: Some(backend),
            ..State::default()
        })
        .on_key_capture(views::library::on_escape)
        .settle_ready(Duration::from_secs(10), |s| {
            !s.loading && !s.facts_loading && !s.library.busy && s.inflight == 0 && s.covers.idle()
        })
        .run();
    ExitCode::SUCCESS
}
