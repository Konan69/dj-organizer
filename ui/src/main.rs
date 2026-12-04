#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod api;
mod keys;
mod kit;
mod player;
mod views;

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;

use api::{Api, Facts, Id, LibraryState, TrackFacts};
use player::Preview;
use rune::{App, AppSpec, Color, Cx, El, Tx, Waker, col, row, text};
use rune_kit::{Button, ButtonVariant, Kit};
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
    r: 0.53948,
    g: 0.53948,
    b: 0.52100,
    a: 1.0,
};
const ACCENT: Color = Color {
    r: 0.99110,
    g: 0.24620,
    b: 0.14413,
    a: 1.0,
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
type Request = Box<dyn FnOnce(&Api) -> Update + Send>;

#[derive(Default)]
struct State {
    data: Option<LibraryState>,
    facts: HashMap<Id, TrackFacts>,
    library: Library,
    player: Preview,
    tab: Tab,
    menu: bool,
    modal: Option<views::modals::Tool>,
    notice: Option<String>,
    loading: bool,
    facts_loading: bool,
    requests: Option<Sender<Request>>,
    updates: Option<Receiver<Update>>,
    set: views::set::SetState,
    studio: views::studio::StudioState,
    learn: views::learn::LearnState,
    tools: views::modals::ToolsState,
    /// Requests sent to the API worker and not yet completed; `--settle` waits for zero.
    inflight: u32,
}

impl State {
    fn request<T: Send + 'static>(
        &mut self,
        work: impl FnOnce(&Api) -> api::Result<T> + Send + 'static,
        done: impl FnOnce(&mut State, api::Result<T>) + Send + 'static,
    ) {
        self.inflight += 1;
        let request: Request = Box::new(|api| {
            let result = work(api);
            Box::new(|s: &mut State| {
                s.inflight -= 1;
                done(s, result)
            })
        });
        if self
            .requests
            .as_ref()
            .is_none_or(|tx| tx.send(request).is_err())
        {
            self.inflight -= 1;
            self.notice = Some("The API worker stopped.".into());
        }
    }

    fn reload(&mut self) {
        self.loading = true;
        self.request(
            |api| api.get("/state"),
            |s, result| {
                s.loading = false;
                match result {
                    Ok(data) => s.install(data),
                    Err(error) => s.notice = Some(error),
                }
            },
        );
        if self.facts.is_empty() {
            self.facts_loading = true;
            self.request(
                |api| api.get::<Facts>("/suggestions/model"),
                |s, result| {
                    s.facts_loading = false;
                    if let Ok(facts) = result {
                        s.facts = facts.tracks.into_iter().map(|t| (t.id, t)).collect();
                        s.refresh_rows();
                    }
                },
            );
        }
    }

    fn install(&mut self, data: LibraryState) {
        self.data = Some(data);
        self.refresh_rows();
    }

    fn refresh_rows(&mut self) {
        if let Some(data) = &self.data {
            self.library.refresh(data, &self.facts);
        }
    }
}

fn setup(s: &mut State, wake: Waker) {
    s.player.waker = Some(wake.clone());
    let (requests, jobs) = mpsc::channel::<Request>();
    let (results, updates) = mpsc::channel();
    let api = Api::new();
    if let Err(error) = rune::task::serve("dj-api", jobs, move |job| {
        if results.send(job(&api)).is_err() {
            return ControlFlow::Break(());
        }
        wake();
        ControlFlow::Continue(())
    }) {
        s.notice = Some(error.to_string());
        return;
    }
    s.requests = Some(requests);
    s.updates = Some(updates);
    s.reload();
}

fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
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

fn top(s: &State, k: &Kit) -> El {
    use views::modals::Tool;
    let mut tabs = row().center_y().gap(4.0);
    for (tab, title) in [
        (Tab::Library, "Library"),
        (Tab::Set, "Set"),
        (Tab::Studio, "Studio"),
        (Tab::Learn, "Learn"),
    ] {
        let count = s.data.as_ref().map_or(0, |d| d.counts.learn_open);
        let label = if tab == Tab::Learn && count > 0 {
            format!("Learn  {count}")
        } else {
            title.into()
        };
        tabs = tabs.child(
            col()
                .child(
                    Button::new(label)
                        .variant(ButtonVariant::Ghost)
                        .on_press(move |s: &mut State| {
                            s.tab = tab;
                            s.menu = false;
                            s.modal = None;
                            match tab {
                                Tab::Set => views::set::on_open(s),
                                Tab::Studio => views::studio::on_open(s),
                                Tab::Learn => views::learn::on_open(s),
                                Tab::Library => {}
                            }
                        })
                        .build(k)
                        .key(format!("tab-{title}"))
                        .h(58.0),
                )
                .child(
                    rune::el()
                        .h(2.0)
                        .fill(if s.tab == tab { ACCENT } else { SURFACE }),
                ),
        );
    }
    let (status, tool) = s.data.as_ref().map_or(("".to_owned(), Tool::Ops), |d| {
        let plan = &d.plan.rekordbox;
        if plan.pending > 0 {
            (
                format!(
                    "{}{} to apply",
                    if plan.stale { "About " } else { "" },
                    plan.pending
                ),
                Tool::Changes,
            )
        } else if !d.changes.clean {
            ("Changes staged".into(), Tool::Changes)
        } else {
            ("In sync".into(), Tool::Ops)
        }
    });
    row()
        .h(60.0)
        .fill(SURFACE)
        .px(16.0)
        .center_y()
        .gap(8.0)
        .child(
            row()
                .grow(1.0)
                .center_y()
                .gap(10.0)
                .child(
                    rune::el()
                        .size(30.0, 30.0)
                        .radius(8.0)
                        .fill(CONTROL)
                        .center()
                        .child(text("♫").color(INK)),
                )
                .child(
                    text("dj-organizer")
                        .font(rune::TextStyle::new(15.0, 650.0))
                        .color(INK),
                ),
        )
        .child(tabs)
        .child(
            row()
                .grow(1.0)
                .justify_end()
                .center_y()
                .gap(8.0)
                .child(button(status, "sync-status", k, move |s| { s.modal = Some(tool); views::modals::on_open(s, tool) }).radius(18.0))
                .child(
                    button("⋯", "library-tools", k, |s| s.menu = !s.menu).label("Library tools"),
                ),
        )
}

fn view(s: &State, _: &mut Cx<State>) -> El {
    let k = kit();
    let body = if let Some(tool) = s.modal {
        views::modals::view(s, tool, &k)
    } else if s.data.is_none() {
        let center = col().gap(12.0).center().child(
            text(if s.loading {
                "Opening your library…"
            } else {
                "Couldn't reach the library"
            })
            .font(rune::TextStyle::new(24.0, 650.0))
            .color(INK),
        );
        if s.loading {
            center
        } else {
            center
                .child(text("Check that the server is running, then try again.").color(MUTED))
                .child(button("Try again", "retry-library", &k, |s| {
                    s.notice = None;
                    s.reload();
                }))
        }
    } else {
        match s.tab {
            Tab::Library => views::library::view(s, &k),
            Tab::Set => views::set::view(s, &k),
            Tab::Studio => views::studio::view(s, &k),
            Tab::Learn => views::learn::view(s, &k),
        }
    };
    let mut shell = col().w_full().h_full().fill(BG).child(top(s, &k));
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
    shell
}

fn main() {
    if !rune::is_headless() && !rune::single_instance("dj-organizer") {
        return;
    }
    let spec = AppSpec {
        setup: Some(setup),
        poll: Some(poll),
        on_key: Some(views::library::on_key),
        ..AppSpec::new("dj-organizer", (1280.0, 800.0), State::default, view)
    };
    App::new(spec)
        .on_key_capture(views::library::on_escape)
        .settle_ready(Duration::from_secs(10), |s| {
            !s.loading && !s.facts_loading && !s.library.busy && s.inflight == 0
        })
        .run();
}
