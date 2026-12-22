mod browser;
mod controls;
mod deck;
mod engine;
mod keys;
mod layout;
mod menus;
pub(crate) mod sequence;
mod theme;
mod topbar;
mod waveforms;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use actions::LiveStateReader;
use audio::live::{LiveDeckEngine, LiveEngineSnapshot};
use backend::analysis::Analysis;
use backend::practice::{Attempt, AttemptMode, NewAttemptEvent};
use backend::Id;
use midi::{Flx4Bridge, Flx4Status};
use rune::{El, col, row};
use rune_kit::Kit;
use serde_json::Value;

use crate::views::{learn, set};
use crate::{State, Tab};

pub(crate) use engine::{
    apply_command, beat_fx, connect_controller, current_snapshot, decks_context, flx4_connected,
    invalidate_analyses, latest_attempt, load_and_open, open_pair_on_flx4, open_playlist, poll,
    recording_secs, refresh_attempts, retry,
};
pub(crate) use keys::on_key;
pub(crate) use theme::{
    control, phrase_palette, rb_amber, rb_bg, rb_black, rb_ctrl, rb_dim, rb_gap,
    rb_green, rb_hi, rb_ink, rb_line, rb_red, rb_sec, rb_sel, rb_strip,
    rb_well, srgb_color,
};
pub(crate) use waveforms::overview_wave;

use engine::{SharedLiveState, auto_load_initial_pair, build_live_json, ensure_engine, load_prefs_once, publish_live_state};
use layout::{BrowserState, DeckUiState, DecksMessage, DecksPrefs, LibMode, PopoverKind, WavePos};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SessionMode {
    #[default]
    Drill,
    RunThrough,
}

impl SessionMode {
    pub(super) fn attempt_mode(self) -> AttemptMode {
        match self {
            Self::Drill => AttemptMode::Drill,
            Self::RunThrough => AttemptMode::RunThrough,
        }
    }
}

pub(super) struct ActiveTake {
    pub(super) directory: std::path::PathBuf,
    pub(super) started_at: i64,
    pub(super) started_instant: Instant,
    pub(super) from_track: Option<Id>,
    pub(super) to_track: Option<Id>,
    pub(super) set_id: Option<String>,
    pub(super) mode: AttemptMode,
    pub(super) bpm: f64,
    pub(super) flags: usize,
    pub(super) events: Vec<NewAttemptEvent>,
    pub(super) last_sample: Instant,
}

pub(crate) struct PractiseState {
    projector: Option<std::process::Child>,
    engine: Option<LiveDeckEngine>,
    flx4: Flx4Bridge,
    flx4_status: Flx4Status,
    show_controls: bool,
    restart: Option<[(f64, bool); 2]>,
    session_mode: SessionMode,
    prefs: DecksPrefs,
    prefs_loaded: bool,
    deck_ui: [DeckUiState; 2],
    browser: BrowserState,
    popover: Option<PopoverKind>,
    message: DecksMessage,
    sheet_saved_until: Option<Instant>,
    spectra: [Option<Arc<Vec<[f32; 3]>>>; 2],
    headphone_cues: Vec<Id>,
    attempts: Vec<Attempt>,
    attempts_loading: bool,
    active_attempt: Option<ActiveTake>,
    run: Option<sequence::Run>,
    review_take: Option<i64>,
    deck_tracks: [Option<Id>; 2],
    stems_loading: [bool; 2],
    deck_analyses: HashMap<Id, Arc<Analysis>>,
    loading_analyses: HashSet<Id>,
    live_state_shared: Arc<Mutex<Value>>,
    active_preset: String,
    active_bars: u8,
    recent_controls: VecDeque<Value>,
    last_live_publish: Option<Instant>,
    auto_loaded: bool,
}

impl Default for PractiseState {
    fn default() -> Self {
        let flx4 = Flx4Bridge::new();
        let flx4_status = flx4.status();
        let snapshot = LiveEngineSnapshot::default();
        let initial_json = build_live_json(
            &snapshot,
            &flx4_status,
            [None, None],
            SessionMode::Drill,
            false,
            0.0,
            &VecDeque::new(),
        );
        Self {
            projector: None,
            engine: None,
            flx4,
            flx4_status,
            show_controls: false,
            restart: None,
            session_mode: SessionMode::Drill,
            prefs: DecksPrefs::default(),
            prefs_loaded: false,
            deck_ui: [DeckUiState::default(), DeckUiState::default()],
            browser: BrowserState::default(),
            popover: None,
            message: DecksMessage::default(),
            sheet_saved_until: None,
            spectra: [None, None],
            headphone_cues: Vec::new(),
            attempts: Vec::new(),
            attempts_loading: false,
            active_attempt: None,
            run: None,
            review_take: None,
            deck_tracks: [None, None],
            stems_loading: [false, false],
            deck_analyses: HashMap::new(),
            loading_analyses: HashSet::new(),
            live_state_shared: Arc::new(Mutex::new(initial_json)),
            active_preset: String::new(),
            active_bars: 16,
            recent_controls: VecDeque::new(),
            last_live_publish: None,
            auto_loaded: false,
        }
    }
}

impl PractiseState {
    pub(super) fn stop_projector(&mut self) {
        if let Some(mut child) = self.projector.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for PractiseState {
    fn drop(&mut self) {
        self.stop_projector();
    }
}

pub(crate) fn live_state_reader(s: &State) -> Arc<dyn LiveStateReader> {
    Arc::new(SharedLiveState(Arc::clone(&s.practise.live_state_shared)))
}

pub(crate) fn deck_tab(s: &State) -> Tab {
    match s.practise.session_mode {
        SessionMode::Drill => Tab::Practise,
        SessionMode::RunThrough => Tab::Perform,
    }
}

pub(crate) fn on_open(s: &mut State) {
    load_prefs_once(s);
    let was_perform = s.practise.session_mode == SessionMode::RunThrough;
    let is_perform = s.tab == Tab::Perform;
    if is_perform {
        learn::challenge::end(s);
        s.practise.run = None;
        s.practise.review_take = None;
    }
    s.practise.session_mode = if is_perform {
        SessionMode::RunThrough
    } else {
        SessionMode::Drill
    };
    set::ensure_loaded(s);
    let has_set = set::draft(s).is_some_and(|d| !d.track_ids.is_empty());
    s.practise.browser.switch_mode(was_perform, is_perform, has_set);
    s.practise.popover = None;
    connect_controller(s);
    ensure_engine(s);
    refresh_attempts(s);
    auto_load_initial_pair(s);
    publish_live_state(s);
}

pub(crate) fn top_bar(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    topbar::view(s, k, layer)
}

pub(crate) fn view(s: &State, k: &Kit, layer: &mut Vec<El>, _window_size: (f32, f32)) -> El {
    let snap = current_snapshot(s);
    menus::push_popovers(s, &snap, k, layer);

    let lay = &s.practise.prefs.layout;
    let expanded_lib = lay.lib == LibMode::Expanded;
    let vertical = lay.is_vertical();
    let pos = lay.effective_pos();
    let expand_phr = lay.expand_visible();
    let compact = lay.is_compact(s.practise.show_controls);

    let mut zone = col().w_full().min_h(0.0);

    if expanded_lib {
        let heads = row()
            .w_full()
            .fill(theme::bg())
            .child(deck::deck_head(s, midi::Deck::One, &snap))
            .child(deck::deck_head(s, midi::Deck::Two, &snap));
        zone = zone.child(heads).child(deck::transport_bar(s, &snap));
    } else if vertical {
        let v_h = if compact { 302.0 } else { 336.0 };
        let left = col()
            .grow(1.0)
            .min_w(0.0)
            .child(deck::deck_head(s, midi::Deck::One, &snap))
            .child(
                deck::deck_flank(s, midi::Deck::One, &snap)
                    .grow(1.0)
                    .min_h(0.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], theme::line()),
            );
        let right = col()
            .grow(1.0)
            .min_w(0.0)
            .child(deck::deck_head(s, midi::Deck::Two, &snap))
            .child(
                deck::deck_flank(s, midi::Deck::Two, &snap)
                    .grow(1.0)
                    .min_h(0.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], theme::line()),
            );
        let vrow = row()
            .w_full()
            .h(v_h)
            .fill(theme::surface())
            .child(left)
            .child(waveforms::waves_container(s, &snap, true))
            .child(right);
        zone = zone.child(vrow).child(deck::transport_bar(s, &snap));
    } else {
        if lay.waves && pos == WavePos::Top {
            zone = zone.child(waveforms::waves_container(s, &snap, false));
        }
        let mut heads = row()
            .w_full()
            .fill(theme::bg())
            .child(deck::deck_head(s, midi::Deck::One, &snap));
        if expand_phr {
            heads = heads.child(waveforms::phase_compare_panel(s, &snap));
        }
        heads = heads.child(deck::deck_head(s, midi::Deck::Two, &snap));
        zone = zone.child(heads);

        let body_h = if compact { 190.0 } else { 244.0 };
        let mut bodies = row()
            .w_full()
            .h(body_h)
            .fill(theme::surface())
            .border_sides([1.0, 0.0, 0.0, 0.0], theme::line())
            .child(deck::deck_flank(s, midi::Deck::One, &snap));
        if lay.waves && pos == WavePos::Middle {
            bodies = bodies.child(waveforms::waves_container(s, &snap, false));
        }
        bodies = bodies.child(deck::deck_flank(s, midi::Deck::Two, &snap));
        zone = zone.child(bodies);
        zone = zone.child(deck::transport_bar(s, &snap));
        if lay.waves && pos == WavePos::Bottom {
            zone = zone.child(waveforms::waves_container(s, &snap, false));
        }
    }

    let bottom = if learn::challenge::guided(s) {
        learn::challenge::guide(s, &snap)
    } else {
        browser::view(s, &snap, k)
    };

    col()
        .key("practice-view")
        .grow(1.0)
        .min_h(0.0)
        .fill(theme::bg())
        .children(
            s.practise
                .run
                .as_ref()
                .filter(|_| s.tab == Tab::Practise)
                .map(|run| run.strip(s)),
        )
        .child(zone)
        .child(bottom.grow(1.0).min_h(150.0))
}
