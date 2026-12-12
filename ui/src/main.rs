#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod agent;
mod keys;
mod kit;
mod player;
mod views;

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use actions::{AnalysisEnqueuer, Dispatcher, Invalidation, Invalidator, UiCommand, UiControl};
use analyze::{AnalysisQueue, Priority as AnalysisPriority, QueueEvent, QueueStatus};
use backend::{Backend, Id, LibraryState, prep::TrackFacts};
use mcp::HttpServer;
use player::Preview;
use rune::{
    App, AppSpec, Color, Cx, El, KeyEvent, TextEdit, TextStyle, Tx, Waker, col, el, oklch, row,
    text,
};
use rune_kit::{Button, ButtonVariant, Kit, Placement, TextInput, popover};
use views::library::Library;

const BG: Color = Color {
    r: 0.0072,
    g: 0.0088,
    b: 0.0155,
    a: 1.0,
};
const SURFACE: Color = Color {
    r: 0.0114,
    g: 0.0138,
    b: 0.0242,
    a: 1.0,
};
const RAISED: Color = Color {
    r: 0.0176,
    g: 0.0216,
    b: 0.0378,
    a: 1.0,
};
const CONTROL: Color = Color {
    r: 0.0260,
    g: 0.0320,
    b: 0.0560,
    a: 1.0,
};
const PANEL_TOP: Color = Color {
    r: 0.0168,
    g: 0.0205,
    b: 0.0365,
    a: 1.0,
};
const PANEL_BOT: Color = Color {
    r: 0.0096,
    g: 0.0118,
    b: 0.0212,
    a: 1.0,
};
const INK: Color = Color {
    r: 0.935,
    g: 0.945,
    b: 0.975,
    a: 1.0,
};
const MUTED: Color = Color {
    r: 0.255,
    g: 0.285,
    b: 0.385,
    a: 1.0,
};
const ACCENT: Color = Color {
    r: 1.0,
    g: 0.145,
    b: 0.075,
    a: 1.0,
};

const SECONDARY: Color = Color {
    r: 0.545,
    g: 0.585,
    b: 0.705,
    a: 1.0,
};
const WARN: Color = Color {
    r: 1.0,
    g: 0.63760,
    b: 0.13287,
    a: 1.0,
};
const LINE: Color = Color {
    r: 0.85,
    g: 0.90,
    b: 1.0,
    a: 0.10,
};
const HIGHLIGHT: Color = Color {
    r: 0.88,
    g: 0.92,
    b: 1.0,
    a: 0.17,
};

#[derive(Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
    Library,
    Set,
    Studio,
    Practise,
    Perform,
    Learn,
}

impl Tab {
    fn from_action(tab: actions::Tab) -> Self {
        match tab {
            actions::Tab::Library => Self::Library,
            actions::Tab::Set => Self::Set,
            actions::Tab::Studio => Self::Studio,
            actions::Tab::Practise => Self::Practise,
            actions::Tab::Perform => Self::Perform,
            actions::Tab::Learn => Self::Learn,
        }
    }
}

fn switch_tab(s: &mut State, tab: Tab) {
    if s.tab == Tab::Learn && tab != Tab::Learn {
        s.learn.playback = None;
    }
    s.tab = tab;
    s.menu = false;
    s.set_picker = None;
    s.modal = None;
    match tab {
        Tab::Set => views::set::on_open(s),
        Tab::Studio => views::studio::on_open(s),
        Tab::Practise | Tab::Perform => views::practise::on_open(s),
        Tab::Learn => views::learn::on_open(s),
        Tab::Library => {}
    }
}

type Update = Box<dyn FnOnce(&mut State) + Send>;

#[derive(Clone)]
struct UiBridge {
    tx: Sender<Update>,
    wake: Waker,
}

impl UiBridge {
    fn post(&self, update: impl FnOnce(&mut State) + Send + 'static) -> bool {
        if self.tx.send(Box::new(update)).is_ok() {
            (self.wake)();
            true
        } else {
            false
        }
    }
}

impl UiControl for UiBridge {
    fn send(&self, command: UiCommand) -> bool {
        self.post(move |s| apply_ui_command(s, command))
    }
}

impl Invalidator for UiBridge {
    fn invalidate(&self, scopes: &[Invalidation]) {
        let scopes = scopes.to_vec();
        self.post(move |s| apply_invalidations(s, scopes));
    }
}

struct QueueEnqueuer {
    queue: Arc<AnalysisQueue>,
}

impl AnalysisEnqueuer for QueueEnqueuer {
    fn enqueue(&self, tracks: &[Id]) -> usize {
        for &track in tracks {
            self.queue.enqueue(track, AnalysisPriority::Foreground);
        }
        tracks.len()
    }
}

fn apply_ui_command(s: &mut State, command: UiCommand) {
    match command {
        UiCommand::PreviewPlay { track } => s.player.play(track, s.backend.as_deref()),
        UiCommand::PreviewPause => s.player.pause(),
        UiCommand::ShowTab { tab } => switch_tab(s, Tab::from_action(tab)),
        UiCommand::SelectTrack { track } => {
            switch_tab(s, Tab::Library);
            s.library.select_track(track, s.data.as_ref(), &s.facts);
        }
        UiCommand::OpenSet { id } => views::set::open_set(s, &id),
        cmd @ (UiCommand::DeckLoad { .. }
        | UiCommand::DeckTransport { .. }
        | UiCommand::DeckControls { .. }
        | UiCommand::Crossfader { .. }
        | UiCommand::HeadphoneCue { .. }
        | UiCommand::StartDrill { .. }) => views::practise::apply_command(s, cmd),
    }
}

fn apply_invalidations(s: &mut State, scopes: Vec<Invalidation>) {
    for scope in scopes {
        match scope {
            Invalidation::Library => s.reload(),
            Invalidation::Sets => {
                views::set::on_open(s);
                if s.tab == Tab::Studio {
                    views::studio::on_open(s);
                }
            }
            Invalidation::Analysis { tracks } => s.refresh_analysis(&tracks),
            Invalidation::Attempts => {
                views::practise::refresh_attempts(s);
                views::learn::refresh_attempts(s);
            }
            Invalidation::Learn => views::learn::on_open(s),
        }
    }
}

#[derive(Default)]
struct State {
    backend: Option<Arc<Backend>>,
    data: Option<LibraryState>,
    facts: HashMap<Id, TrackFacts>,
    overviews: HashMap<Id, Arc<Vec<[u8; 3]>>>,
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
    facts_dirty: bool,
    overviews_loading: bool,
    overviews_dirty: bool,
    results: Option<(Sender<Update>, Waker)>,
    updates: Option<Receiver<Update>>,
    analysis_queue: Option<Arc<AnalysisQueue>>,
    analysis_status: QueueStatus,
    dispatcher: Option<Arc<Dispatcher>>,
    mcp_http: Option<HttpServer>,
    agent: agent::AgentState,
    set: views::set::SetState,
    studio: views::studio::StudioState,
    practise: views::practise::PractiseState,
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
        match rune::task::spawn("backend", move || {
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
        if self.facts.is_empty() {
            self.refresh_facts();
        }
        if self.overviews.is_empty() {
            self.refresh_overviews();
        }
    }

    fn refresh_facts(&mut self) {
        if self.facts_loading {
            self.facts_dirty = true;
            return;
        }
        self.facts_loading = true;
        self.facts_dirty = false;
        self.request(Backend::suggestion_model, |s, result| {
            s.facts_loading = false;
            if let Ok(facts) = result {
                s.facts = facts.tracks.into_iter().map(|t| (t.track_id, t)).collect();
                s.refresh_rows();
            }
            if s.facts_dirty {
                s.refresh_facts();
            }
        });
    }

    fn refresh_overviews(&mut self) {
        if self.overviews_loading {
            self.overviews_dirty = true;
            return;
        }
        self.overviews_loading = true;
        self.overviews_dirty = false;
        self.request(
            |backend| backend.overview_waveforms(128),
            |s, result| {
                s.overviews_loading = false;
                if let Ok(waves) = result {
                    s.overviews = waves
                        .into_iter()
                        .map(|(id, wave)| (id, Arc::new(wave.rgb)))
                        .collect();
                }
                if s.overviews_dirty {
                    s.refresh_overviews();
                }
            },
        );
    }

    fn refresh_analysis(&mut self, tracks: &[Id]) {
        self.refresh_facts();
        self.refresh_overviews();
        self.player.invalidate_analysis(tracks);
        views::studio::invalidate_analyses(self, tracks);
        views::practise::invalidate_analyses(self, tracks);
    }

    pub(crate) fn sync_analysis_status(&mut self) {
        self.analysis_status = self
            .analysis_queue
            .as_ref()
            .map_or_default(|queue| queue.status());
    }

    pub(crate) fn enqueue_analysis(&mut self, tracks: &[Id]) {
        if let Some(queue) = self.analysis_queue.as_ref() {
            for &track in tracks {
                queue.enqueue(track, AnalysisPriority::Foreground);
            }
        }
        self.sync_analysis_status();
    }

    pub(crate) fn enqueue_loudness(&mut self, tracks: &[Id]) {
        if let Some(queue) = self.analysis_queue.as_ref() {
            for &track in tracks {
                queue.enqueue_loudness(track, AnalysisPriority::Foreground);
            }
        }
        self.sync_analysis_status();
    }

    pub(crate) fn enqueue_missing_loudness(&mut self) {
        if let Some(queue) = self.analysis_queue.as_ref()
            && let Err(error) = queue.enqueue_missing_loudness()
        {
            self.notice = Some(error.to_string());
        }
        self.sync_analysis_status();
    }

    pub(crate) fn cancel_analysis(&mut self) {
        if let Some(queue) = self.analysis_queue.as_ref() {
            queue.cancel_all();
        }
        self.sync_analysis_status();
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
    let bridge = UiBridge {
        tx: results.clone(),
        wake: wake.clone(),
    };
    s.results = Some((results, wake));
    s.updates = Some(updates);
    if let Some(backend) = s.backend.clone() {
        let queue_bridge = bridge.clone();
        let queue = Arc::new(AnalysisQueue::start(backend.clone(), move |event| {
            match event {
                QueueEvent::Finished(report) => {
                    let track = report.track_id;
                    queue_bridge.post(move |s| {
                        s.sync_analysis_status();
                        s.refresh_analysis(&[track]);
                    });
                }
                QueueEvent::Started(_) | QueueEvent::Failed(_, _) | QueueEvent::Idle => {
                    queue_bridge.post(State::sync_analysis_status);
                }
            }
        }));
        let _ = queue.enqueue_missing();
        let ui: Arc<dyn UiControl> = Arc::new(bridge.clone());
        let invalidator: Arc<dyn Invalidator> = Arc::new(bridge);
        let analysis: Arc<dyn AnalysisEnqueuer> = Arc::new(QueueEnqueuer {
            queue: queue.clone(),
        });
        let dispatcher = Arc::new(
            Dispatcher::new(backend, ui, invalidator, analysis)
                .with_visuals(headroom_av::studio)
                .with_live_state(views::practise::live_state_reader(s)),
        );
        match mcp::serve_http(dispatcher.clone()) {
            Ok(server) => s.mcp_http = Some(server),
            Err(error) => s.notice = Some(format!("Local MCP server unavailable: {error}")),
        }
        s.analysis_queue = Some(queue);
        s.sync_analysis_status();
        s.dispatcher = Some(dispatcher);
    }
    s.reload();
    views::set::ensure_loaded(s);
}

fn poll(s: &mut State, _: f64, tx: &mut Tx) -> bool {
    kit::Covers::poll(s);
    let mut changed = player::poll_state(s, tx);
    changed |= views::studio::poll(s, tx);
    changed |= views::practise::poll(s, tx);
    changed |= views::learn::challenge::poll(s, tx);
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
        (views::practise::deck_tab(s), "Decks", "practise"),
        (Tab::Learn, "Learn", "learn"),
    ] {
        let active = s.tab == tab;
        let fg = if active { INK } else { SECONDARY };
        let label = row()
            .h(57.0)
            .px(12.0)
            .center_y()
            .gap(7.0)
            .child(kit::icon(icon, 16.0, if active { ACCENT } else { MUTED }))
            .child(text(title).font(TextStyle::new(14.0, if active { 650.0 } else { 550.0 })).color(fg));
        let bar = if active {
            el().h(3.0)
                .mx(10.0)
                .radius(3.0)
                .fill(ACCENT)
                .shadow(0.0, 10.0, ACCENT.alpha(0.6))
        } else {
            el().h(3.0).mx(10.0).radius(3.0).fill(Color::TRANSPARENT)
        };
        tabs = tabs.child(clickable(
            col().child(label).child(bar),
            title,
            format!("tab-{title}"),
            move |s| switch_tab(s, tab),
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
        .fill(PANEL_BOT)
        .gradient(PANEL_TOP, PANEL_BOT)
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
                                .border_gradient(1.0, HIGHLIGHT, LINE)
                                .shadow(2.0, 8.0, Color::BLACK.alpha(0.45))
                                .center()
                                .child(kit::icon("logo", 18.0, ACCENT)),
                        )
                        .child(
                            text("Headroom")
                                .font(TextStyle::new(15.0, 700.0).tracking(-0.2))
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
        .child({
            let mut right = row()
                .grow(1.0)
                .min_w(0.0)
                .justify_end()
                .center_y()
                .gap(10.0);
            if let Some(secs) = views::practise::recording_secs(s) {
                let total = secs.max(0.0).floor() as u64;
                let rec_label = format!("REC {:02}:{:02}", total / 60, total % 60);
                right = right.child(
                    text(rec_label)
                        .font(TextStyle::new(12.0, 700.0).features("'tnum' 1"))
                        .color(views::practise::rb_red()),
                );
            }
            if views::practise::flx4_connected(s) {
                right = right.child(
                    text("DDJ-FLX4")
                        .font(TextStyle::new(12.0, 700.0))
                        .color(views::practise::rb_green()),
                );
            }
            right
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
                ))
        })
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
            Tab::Practise | Tab::Perform => views::practise::view(s, &k),
            Tab::Learn => views::learn::view(s, &k),
        }
    };
    let grain = kit::grain();
    let ambient = player::ambient_color(s);
    let mut shell = col()
        .w_full()
        .h_full()
        .fill(BG)
        .radial_gradient(
            [0.82, 0.08],
            [920.0, 560.0],
            [(0.0, ambient.alpha(0.16)), (1.0, Color::TRANSPARENT)],
        )
        .child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .pixels_tile(&grain, [128.0, 128.0])
                .hover_passes_below()
                .a11y_hidden(),
        )
        .child(top(s));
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
    if let Some(expanded) = player::expanded_view(s, &k) {
        layer.push(expanded);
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
    if let Some(bar) = agent::view(s, &k) {
        layer.push(bar);
    }
    rune_kit::root(shell, layer)
}

fn on_key_capture(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if agent::on_key_capture(s, event, tx) {
        return true;
    }
    if !s.agent.open && !tx.text_focused() && !event.mods.ctrl && !event.mods.cmd && !event.mods.alt
        && matches!(&event.key, rune::Key::Text(key) if key == " ")
        && views::learn::challenge::tap(s)
    {
        return true;
    }
    if s.player.expanded && !s.agent.open && !tx.text_focused() {
        let plain = !event.mods.cmd && !event.mods.ctrl && !event.mods.alt;
        if plain && matches!(&event.key, rune::Key::Text(key) if key == " ") {
            if s.player.id.is_some() {
                s.player.toggle();
            } else {
                player::next_track(s);
            }
            return true;
        }
    }
    views::library::on_escape(s, event, tx)
}

fn run_mcp() -> ExitCode {
    let backend = match Backend::open() {
        Ok(backend) => Arc::new(backend),
        Err(error) => {
            eprintln!("Could not open the library: {error:#}");
            return ExitCode::FAILURE;
        }
    };
    let (ui, invalidator) = mcp::connect_gui_bridge(backend.data_dir());
    let queue_invalidator = invalidator.clone();
    let queue = Arc::new(AnalysisQueue::start(backend.clone(), move |event| {
        if let QueueEvent::Finished(report) = event {
            queue_invalidator.invalidate(&[Invalidation::Analysis {
                tracks: vec![report.track_id],
            }]);
        }
    }));
    let analysis: Arc<dyn AnalysisEnqueuer> = Arc::new(QueueEnqueuer { queue });
    let dispatcher = Arc::new(
        Dispatcher::new(backend, ui, invalidator, analysis).with_visuals(headroom_av::studio),
    );
    match mcp::serve_stdio(dispatcher) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("MCP stdio server failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}

enum AnalyzeTarget {
    File(OsString),
    Track(Id),
}

fn run_analyze(args: Vec<OsString>) -> ExitCode {
    let mut targets = Vec::with_capacity(args.len());
    for arg in args {
        if Path::new(&arg).exists() {
            targets.push(AnalyzeTarget::File(arg));
        } else if let Some(id) = arg.to_str().and_then(|s| s.parse::<Id>().ok()) {
            targets.push(AnalyzeTarget::Track(id));
        } else {
            eprintln!("Usage: headroom --analyze [path|track-id ...]");
            return ExitCode::FAILURE;
        }
    }
    let backend = match Backend::open() {
        Ok(backend) => backend,
        Err(error) => {
            eprintln!("Could not open the library: {error:#}");
            return ExitCode::FAILURE;
        }
    };
    let result: anyhow::Result<String> = if targets.is_empty() {
        analyze::analyze_missing(&backend).and_then(|reports| Ok(serde_json::to_string_pretty(&reports)?))
    } else {
        let mut reports = Vec::with_capacity(targets.len());
        for target in targets {
            let report = match target {
                AnalyzeTarget::File(path) => analyze::analyze_file_into(&backend, Path::new(&path)),
                AnalyzeTarget::Track(id) => analyze::analyze_track(&backend, id),
            };
            match report {
                Ok(report) => reports.push(report),
                Err(error) => {
                    eprintln!("Analysis failed: {error:#}");
                    return ExitCode::FAILURE;
                }
            }
        }
        if reports.len() == 1 {
            serde_json::to_string_pretty(&reports[0]).map_err(Into::into)
        } else {
            serde_json::to_string_pretty(&reports).map_err(Into::into)
        }
    };
    match result {
        Ok(json) => {
            println!("{json}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("Analysis failed: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    if command.as_deref().is_some_and(|arg| arg == "--av") {
        return match headroom_av::run(args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Headroom AV: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    if command.as_deref().is_some_and(|arg| arg == "--mcp") {
        if args.next().is_some() {
            eprintln!("Usage: headroom --mcp");
            return ExitCode::FAILURE;
        }
        return run_mcp();
    }
    if command.as_deref().is_some_and(|arg| arg == "--analyze") {
        return run_analyze(args.collect());
    }
    if command
        .as_deref()
        .is_some_and(|arg| arg == "--import-legacy")
    {
        let Some(path) = args.next().filter(|_| args.next().is_none()) else {
            eprintln!("Usage: headroom --import-legacy <path>");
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
            eprintln!("Usage: headroom --import-rekordbox");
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
        ..AppSpec::new("Headroom", (1280.0, 800.0), State::default, view)
    };
    App::new(spec)
        .init(move || State {
            backend: Some(backend),
            ..State::default()
        })
        .on_key_capture(on_key_capture)
        .settle_ready(Duration::from_secs(10), |s| {
            !s.loading
                && !s.facts_loading
                && !s.overviews_loading
                && !s.library.busy
                && s.inflight == 0
                && s.covers.idle()
        })
        .run();
    ExitCode::SUCCESS
}
