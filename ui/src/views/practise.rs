use std::collections::{HashMap, HashSet};
use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use actions::{LiveStateReader, UiCommand};
use audio::live::{LiveDeckEngine, LiveDeckSnapshot, LiveEngineSnapshot, LiveTrackLoad};
use backend::analysis::{Analysis, AnalysisPhrase};
use backend::loudness_gain::AutoGain;
use backend::practice::{
    Attempt, AttemptEvent, AttemptMode, AttemptRating, NewAttempt, NewAttemptEvent,
};
use backend::prep::Rehearsal;
use backend::{Id, PlaylistKind};
use midi::{Deck, EqBand, Flx4Bridge, Flx4Event, Flx4Status};
use rune::{
    Align, Color, El, GrowthSpec, LineCap, ScrollSpec, Shape, TextStyle, Tx, canvas_with, col, el,
    row, text,
};
use rune_kit::Kit;
use serde_json::{Value, json};

use crate::agent::{self, DeckContext};
use crate::kit::cover;
use crate::views::{learn, set};
use crate::{State, Tab, clickable, keys, switch_tab};

const PLAYHEAD_TICK: Duration = Duration::from_millis(33);
const LIVE_PUBLISH_INTERVAL: Duration = Duration::from_millis(120);
const ZOOM_BARS: f64 = 16.0;

pub(crate) fn srgb_color(r: u8, g: u8, b: u8) -> Color {
    srgb_alpha(r, g, b, 1.0)
}

pub(crate) fn srgb_alpha(r: u8, g: u8, b: u8, a: f32) -> Color {
    fn lin(v: u8) -> f32 {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    Color {
        r: lin(r),
        g: lin(g),
        b: lin(b),
        a,
    }
}

pub(crate) fn rb_black() -> Color {
    Color::BLACK
}

pub(crate) fn rb_bg() -> Color {
    srgb_color(0x11, 0x11, 0x14)
}

pub(crate) fn rb_panel() -> Color {
    srgb_color(0x17, 0x17, 0x1b)
}

pub(crate) fn rb_hdr() -> Color {
    srgb_color(0x1a, 0x1a, 0x1f)
}

pub(crate) fn rb_well() -> Color {
    srgb_color(0x0c, 0x0c, 0x0f)
}

pub(crate) fn rb_ctrl() -> Color {
    srgb_color(0x22, 0x22, 0x28)
}

pub(crate) fn rb_strip() -> Color {
    srgb_color(0x0d, 0x0d, 0x10)
}

pub(crate) fn rb_gap() -> Color {
    srgb_color(0x05, 0x05, 0x07)
}

pub(crate) fn rb_line() -> Color {
    Color::WHITE.alpha(0.09)
}

pub(crate) fn rb_hi() -> Color {
    Color::WHITE.alpha(0.16)
}

pub(crate) fn rb_ink() -> Color {
    srgb_color(0xf3, 0xf3, 0xf6)
}

pub(crate) fn rb_sec() -> Color {
    srgb_color(0xb8, 0xb8, 0xc2)
}

pub(crate) fn rb_dim() -> Color {
    srgb_color(0x7b, 0x7b, 0x86)
}

pub(crate) fn rb_blue() -> Color {
    srgb_color(0x22, 0x94, 0xff)
}

pub(crate) fn rb_amber() -> Color {
    srgb_color(0xf2, 0xa2, 0x38)
}

pub(crate) fn rb_green() -> Color {
    srgb_color(0x38, 0xdb, 0x7e)
}

pub(crate) fn rb_red() -> Color {
    srgb_color(0xff, 0x45, 0x3a)
}

pub(crate) fn rb_sel() -> Color {
    srgb_color(0x17, 0x34, 0x52)
}

pub(crate) fn phrase_palette(label: &str) -> (Color, Color) {
    let first = label
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let dark = srgb_color(0x0b, 0x0b, 0x0e);
    let light = srgb_color(0xf3, 0xf5, 0xfa);
    match first.as_str() {
        "intro" | "in" => (srgb_color(0xe8, 0x6a, 0x42), dark),
        "verse" | "verse1" | "verse2" | "v1" | "v2" => (srgb_color(0x3b, 0x7b, 0xe8), light),
        "up" | "build" | "buildup" => (srgb_color(0x9b, 0x59, 0xe8), light),
        "chorus" | "drop" => (srgb_color(0x2c, 0xc7, 0x7a), dark),
        "bridge" | "breakdown" | "down" => (srgb_color(0xd6, 0xc8, 0x3a), dark),
        "outro" | "out" => (srgb_color(0x5a, 0x64, 0x75), light),
        _ => (srgb_color(0x3b, 0x7b, 0xe8), light),
    }
}

pub(crate) fn pioneer_rgb_color(lo: f32, md: f32, hi: f32, alpha: f32) -> (Color, Color) {
    let sum = (lo + md + hi).max(1e-4);
    let nl = lo / sum;
    let nm = md / sum;
    let nh = hi / sum;
    let (r, g, b) = if nl >= nm && nl >= nh {
        let warm = (nm * 1.4).clamp(0.0, 1.0);
        let mag = (nh * 1.6).clamp(0.0, 1.0);
        (
            255u8,
            (52.0 + warm * 92.0) as u8,
            (56.0 + mag * 140.0) as u8,
        )
    } else if nh >= nm {
        (
            (48.0 + nl * 140.0).min(255.0) as u8,
            (158.0 + nm * 72.0).min(255.0) as u8,
            255u8,
        )
    } else {
        (
            (62.0 + nl * 175.0).min(255.0) as u8,
            (196.0 + nm * 55.0).min(255.0) as u8,
            (142.0 + nh * 105.0).min(255.0) as u8,
        )
    };
    let cr = r.saturating_add(62);
    let cg = g.saturating_add(62);
    let cb = b.saturating_add(62);
    (
        srgb_alpha(r, g, b, alpha),
        srgb_alpha(cr, cg, cb, alpha * 0.80),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ViewMode {
    #[default]
    Performance,
    Transition,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SessionMode {
    #[default]
    Drill,
    RunThrough,
}

impl SessionMode {
    fn attempt_mode(self) -> AttemptMode {
        match self {
            Self::Drill => AttemptMode::Drill,
            Self::RunThrough => AttemptMode::RunThrough,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Default)]
enum CrateTab {
    #[default]
    Collection,
    HeadphoneCues,
    YourTakes,
    Playlist(Id),
}

struct ActiveTake {
    attempt_id: Option<i64>,
    started_at: Instant,
    from_track: Option<Id>,
    to_track: Option<Id>,
    set_id: Option<String>,
    mode: AttemptMode,
    bpm: f64,
    planned_bars: u8,
    events: Vec<NewAttemptEvent>,
    last_sample: Instant,
}

struct SharedLiveState(Arc<Mutex<Value>>);

impl LiveStateReader for SharedLiveState {
    fn read(&self) -> Option<Value> {
        Some(self.0.lock().unwrap().clone())
    }
}

pub(crate) struct PractiseState {
    engine: Option<LiveDeckEngine>,
    flx4: Flx4Bridge,
    flx4_status: Flx4Status,
    flx4_tried: bool,
    view_mode: ViewMode,
    session_mode: SessionMode,
    crate_tab: CrateTab,
    selected_row: usize,
    headphone_cues: Vec<Id>,
    attempts: Vec<Attempt>,
    attempts_loading: bool,
    active_attempt: Option<ActiveTake>,
    deck_tracks: [Option<Id>; 2],
    deck_analyses: HashMap<Id, Arc<Analysis>>,
    loading_analyses: HashSet<Id>,
    live_state_shared: Arc<Mutex<Value>>,
    active_preset: String,
    active_bars: u8,
    deck_loop_auto: [bool; 2],
    deck_key_shift: [i8; 2],
    live_coach: Option<(String, AttemptRating)>,
    last_live_publish: Option<Instant>,
    auto_loaded: bool,
    wave_width: f32,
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
            ViewMode::Performance,
            SessionMode::Drill,
            false,
            0.0,
        );
        Self {
            engine: None,
            flx4,
            flx4_status,
            flx4_tried: false,
            view_mode: ViewMode::Performance,
            session_mode: SessionMode::Drill,
            crate_tab: CrateTab::Collection,
            selected_row: 0,
            headphone_cues: Vec::new(),
            attempts: Vec::new(),
            attempts_loading: false,
            active_attempt: None,
            deck_tracks: [None, None],
            deck_analyses: HashMap::new(),
            loading_analyses: HashSet::new(),
            live_state_shared: Arc::new(Mutex::new(initial_json)),
            active_preset: "Bass swap".into(),
            active_bars: 16,
            deck_loop_auto: [true, true],
            deck_key_shift: [0, 0],
            live_coach: None,
            last_live_publish: None,
            auto_loaded: false,
            wave_width: 1240.0,
        }
    }
}

fn build_live_json(
    snapshot: &LiveEngineSnapshot,
    flx4: &Flx4Status,
    deck_tracks: [Option<Id>; 2],
    view_mode: ViewMode,
    session_mode: SessionMode,
    recording: bool,
    recorded_secs: f64,
) -> Value {
    json!({
        "available": true,
        "flx4": flx4,
        "view_mode": match view_mode {
            ViewMode::Performance => "performance",
            ViewMode::Transition => "transition",
        },
        "session_mode": match session_mode {
            SessionMode::Drill => "drill",
            SessionMode::RunThrough => "run_through",
        },
        "recording": recording,
        "recorded_secs": recorded_secs,
        "crossfader": snapshot.crossfader,
        "master_cue": snapshot.master_cue,
        "headphone_mix": snapshot.headphone_mix,
        "routing": snapshot.routing,
        "decks": [
            deck_json(1, &snapshot.decks[0], deck_tracks[0]),
            deck_json(2, &snapshot.decks[1], deck_tracks[1]),
        ],
    })
}

fn deck_json(num: u8, d: &LiveDeckSnapshot, fallback_track: Option<Id>) -> Value {
    json!({
        "deck": num,
        "track_id": d.track_id.or(fallback_track),
        "playing": d.playing,
        "position_sec": d.position_sec,
        "duration_sec": d.duration_sec,
        "bpm": d.bpm,
        "rate": d.rate,
        "pitch_percent": d.pitch_percent,
        "cue_sec": d.cue_sec,
        "loop_bars": d.loop_bars,
        "loop_active": d.loop_active,
        "sync_enabled": d.sync_enabled,
        "is_master": d.is_master,
        "eq": d.eq,
        "cfx": d.cfx,
        "fader": d.fader,
        "headphone_cue": d.headphone_cue,
        "echo_send": d.echo_send,
        "stem_mutes": d.stem_mutes,
    })
}

pub(crate) fn live_state_reader(s: &State) -> Arc<dyn LiveStateReader> {
    Arc::new(SharedLiveState(Arc::clone(&s.practise.live_state_shared)))
}

pub(crate) fn flx4_connected(s: &State) -> bool {
    s.practise.flx4_status.connected
}

pub(crate) fn recording_secs(s: &State) -> Option<f64> {
    let engine_rec = s
        .practise
        .engine
        .as_ref()
        .map(LiveDeckEngine::snapshot)
        .filter(|snap| snap.recording)
        .map(|snap| snap.recorded_secs);
    if let Some(active) = &s.practise.active_attempt {
        let secs = engine_rec
            .filter(|v| *v > 0.05)
            .unwrap_or_else(|| active.started_at.elapsed().as_secs_f64());
        return Some(secs);
    }
    engine_rec
}

fn ensure_engine(s: &mut State) -> &mut LiveDeckEngine {
    s.practise.engine.get_or_insert_with(LiveDeckEngine::new)
}

fn current_snapshot(s: &State) -> LiveEngineSnapshot {
    s.practise
        .engine
        .as_ref()
        .map_or_else(LiveEngineSnapshot::default, LiveDeckEngine::snapshot)
}

pub(crate) fn decks_context(s: &State) -> [Option<DeckContext>; 2] {
    let snapshot = current_snapshot(s);
    std::array::from_fn(|i| {
        let deck = &snapshot.decks[i];
        let track_id = deck.track_id.or(s.practise.deck_tracks[i])?;
        let (title, artist, bpm, key, _) = track_meta(s, Some(track_id));
        Some(DeckContext {
            deck: (i + 1) as u8,
            track_id,
            title,
            artist,
            bpm: bpm.or_else(|| {
                (deck.track_id == Some(track_id) && deck.bpm.is_finite() && deck.bpm > 0.0)
                    .then_some(deck.bpm)
            }),
            key,
            playing: deck.playing,
        })
    })
}

pub(crate) fn latest_attempt(s: &State) -> Option<&Attempt> {
    s.practise.attempts.iter().find(|attempt| attempt.ended_at.is_some())
}

fn publish_live_state(s: &mut State) {
    let snap = current_snapshot(s);
    let rec_secs = recording_secs(s);
    let value = build_live_json(
        &snap,
        &s.practise.flx4_status,
        s.practise.deck_tracks,
        s.practise.view_mode,
        s.practise.session_mode,
        rec_secs.is_some(),
        rec_secs.unwrap_or(0.0),
    );
    *s.practise.live_state_shared.lock().unwrap() = value;
    s.practise.last_live_publish = Some(Instant::now());
}

pub(crate) fn on_open(s: &mut State) {
    set::ensure_loaded(s);
    if !s.practise.flx4_tried {
        s.practise.flx4_tried = true;
        if let Ok(status) = s.practise.flx4.connect_auto() {
            s.practise.flx4_status = status;
        }
    }
    ensure_engine(s);
    refresh_attempts(s);
    auto_load_initial_pair(s);
    publish_live_state(s);
}

fn auto_load_initial_pair(s: &mut State) {
    if s.practise.auto_loaded
        || s.practise.deck_tracks[0].is_some()
        || s.practise.deck_tracks[1].is_some()
    {
        return;
    }
    let pair = set::draft(s)
        .and_then(|draft| {
            let first = *draft.track_ids.first()?;
            let second = draft.track_ids.get(1).copied();
            let tr = second.and_then(|b| draft.transitions.get(&format!("{first}:{b}")));
            let preset = tr
                .and_then(|t| t.preset)
                .map(|p| p.label().to_owned());
            let bars = tr.map_or(16, |t| t.bars());
            Some((first, second, preset, bars))
        })
        .or_else(|| {
            let tracks = &s.data.as_ref()?.tracks;
            let first = tracks.first()?.id;
            let second = tracks.get(1).map(|t| t.id);
            Some((first, second, None, 16))
        });
    if let Some((first, second, preset, bars)) = pair {
        s.practise.auto_loaded = true;
        if let Some(preset) = preset {
            s.practise.active_preset = preset;
        }
        s.practise.active_bars = bars;
        load_deck(s, Deck::One, first, None);
        if let Some(second) = second {
            load_deck(s, Deck::Two, second, None);
        }
    }
}

pub(crate) fn refresh_attempts(s: &mut State) {
    if s.practise.attempts_loading {
        return;
    }
    s.practise.attempts_loading = true;
    s.request(
        |backend| backend.list_attempts(30),
        |s, result| {
            s.practise.attempts_loading = false;
            if let Ok(attempts) = result {
                s.practise.attempts = attempts;
            }
        },
    );
}

pub(crate) fn invalidate_analyses(s: &mut State, tracks: &[Id]) {
    if tracks.is_empty() {
        s.practise.deck_analyses.clear();
    } else {
        for id in tracks {
            s.practise.deck_analyses.remove(id);
        }
    }
    let loaded = s.practise.deck_tracks;
    for id in loaded.into_iter().flatten() {
        ensure_analysis(s, id);
    }
}

fn ensure_analysis(s: &mut State, track_id: Id) {
    if s.practise.deck_analyses.contains_key(&track_id)
        || !s.practise.loading_analyses.insert(track_id)
    {
        return;
    }
    s.request(
        move |backend| backend.analysis(track_id),
        move |s, result| {
            s.practise.loading_analyses.remove(&track_id);
            if let Ok(analysis) = result {
                s.practise.deck_analyses.insert(track_id, Arc::new(analysis));
            }
        },
    );
}

fn load_deck(s: &mut State, deck: Deck, track_id: Id, cue_sec: Option<f64>) {
    s.player.pause();
    s.practise.deck_tracks[deck.index()] = Some(track_id);
    if s.practise
        .live_coach
        .as_ref()
        .is_some_and(|(msg, _)| msg == "Both lows are up. Cut Deck 1 Low on the phrase.")
    {
        s.practise.live_coach = None;
    }
    ensure_analysis(s, track_id);
    let bpm = s.facts.get(&track_id).and_then(|f| f.bpm);
    let duration = s
        .data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == track_id))
        .and_then(|t| t.duration)
        .unwrap_or(0.0);
    let backend = s.backend.clone();
    let audio_path = backend.as_deref().and_then(|b| b.audio_path(track_id));
    let gain_linear = backend
        .as_deref()
        .and_then(|b| b.track_loudness(track_id).ok().flatten())
        .map_or(1.0, |l| AutoGain::compute(Some(l)).gain_linear);
    let cue = cue_sec.unwrap_or(0.0).max(0.0);
    if let Some(path) = audio_path {
        let load = LiveTrackLoad {
            track_id,
            path,
            bpm,
            duration_sec: duration,
            cue_sec: cue,
            gain_linear,
        };
        let result = ensure_engine(s).load_deck(deck, load);
        if let Err(err) = result {
            s.notice = Some(format!("Could not load deck {}: {err}", deck.number()));
        }
    } else {
        let engine = ensure_engine(s);
        engine.load_pcm(deck, track_id, Vec::new(), bpm.unwrap_or(128.0));
    }
    publish_live_state(s);
}

pub(crate) fn open_pair_on_flx4(
    s: &mut State,
    deck1: Id,
    deck2: Option<Id>,
    preset: Option<String>,
    bars: u8,
) {
    s.practise.auto_loaded = true;
    switch_tab(s, Tab::Practise);
    if let Some(preset) = preset.filter(|p| !p.trim().is_empty()) {
        s.practise.active_preset = preset;
    }
    s.practise.active_bars = bars.clamp(1, 64);
    load_deck(s, Deck::One, deck1, None);
    if let Some(deck2) = deck2 {
        load_deck(s, Deck::Two, deck2, None);
    }
    publish_live_state(s);
}

pub(crate) fn load_and_open(s: &mut State, deck: Deck, track: Id, cue_sec: Option<f64>) {
    s.practise.auto_loaded = true;
    switch_tab(s, Tab::Practise);
    load_deck(s, deck, track, cue_sec);
}

pub(crate) fn apply_command(s: &mut State, cmd: UiCommand) {
    match cmd {
        UiCommand::DeckLoad {
            deck,
            track,
            cue_sec,
        } => {
            if let Some(deck) = Deck::from_number(deck) {
                load_deck(s, deck, track, cue_sec);
            }
        }
        UiCommand::DeckTransport {
            deck,
            playing,
            cue,
            seek_sec,
            jump_bars,
        } => {
            if let Some(deck) = Deck::from_number(deck) {
                if cue == Some(true) {
                    ensure_engine(s).cue(deck);
                    record_manual_event(s, deck, "pause", 0.0);
                }
                if let Some(sec) = seek_sec {
                    ensure_engine(s).seek(deck, sec);
                }
                if let Some(bars) = jump_bars {
                    ensure_engine(s).jump_bars(deck, bars);
                }
                if let Some(play) = playing {
                    ensure_engine(s).set_playing(deck, play);
                    record_manual_event(s, deck, if play { "play" } else { "pause" }, if play { 1.0 } else { 0.0 });
                }
                publish_live_state(s);
            }
        }
        UiCommand::DeckControls {
            deck,
            eq_low,
            eq_mid,
            eq_high,
            cfx,
            fader,
            echo,
            loop_bars,
            loop_active,
            sync,
        } => {
            if let Some(deck) = Deck::from_number(deck) {
                let snap = current_snapshot(s);
                let cur = snap.decks[deck.index()];
                if eq_low.is_some() || eq_mid.is_some() || eq_high.is_some() {
                    let low = eq_low.unwrap_or(cur.eq[0]);
                    let mid = eq_mid.unwrap_or(cur.eq[1]);
                    let high = eq_high.unwrap_or(cur.eq[2]);
                    ensure_engine(s).set_eq(deck, low, mid, high);
                    if let Some(low) = eq_low {
                        record_manual_event(s, deck, "eq_low", f64::from(low));
                    }
                }
                if let Some(cfx) = cfx {
                    ensure_engine(s).set_cfx(deck, cfx);
                }
                if let Some(fader) = fader {
                    ensure_engine(s).set_fader(deck, fader);
                    record_manual_event(s, deck, "fader", f64::from(fader));
                }
                if let Some(echo) = echo {
                    ensure_engine(s).set_echo(deck, echo);
                }
                if loop_bars.is_some() || loop_active.is_some() {
                    let bars = loop_bars.unwrap_or(cur.loop_bars);
                    let active = loop_active.unwrap_or(cur.loop_active);
                    ensure_engine(s).set_loop_bars(deck, bars, active);
                }
                if let Some(sync) = sync {
                    ensure_engine(s).set_sync(deck, sync);
                }
                publish_live_state(s);
            }
        }
        UiCommand::Crossfader { value } => {
            ensure_engine(s).set_crossfader(value);
            record_crossfader_event(s, f64::from(value));
            publish_live_state(s);
        }
        UiCommand::HeadphoneCue { deck, enabled, mix } => {
            if let Some(deck) = Deck::from_number(deck) {
                ensure_engine(s).set_headphone_cue(deck, enabled);
            }
            if let Some(mix) = mix {
                ensure_engine(s).set_headphone_mix(mix);
            }
            publish_live_state(s);
        }
        UiCommand::StartDrill {
            from_track,
            to_track,
            bars,
            preset,
            mode,
        } => {
            s.practise.session_mode = match mode.as_str() {
                "run_through" | "run-through" => SessionMode::RunThrough,
                _ => SessionMode::Drill,
            };
            open_pair_on_flx4(s, from_track, Some(to_track), preset, bars);
        }
        _ => {}
    }
}

fn crate_track_ids(s: &State) -> Vec<Id> {
    let Some(data) = &s.data else {
        return Vec::new();
    };
    match &s.practise.crate_tab {
        CrateTab::Collection => data.tracks.iter().map(|t| t.id).collect(),
        CrateTab::HeadphoneCues => s.practise.headphone_cues.clone(),
        CrateTab::YourTakes => Vec::new(),
        CrateTab::Playlist(pid) => data
            .tracks
            .iter()
            .filter(|t| t.playlists.contains(pid))
            .map(|t| t.id)
            .collect(),
    }
}

fn record_manual_event(s: &mut State, deck: Deck, kind: &str, value: f64) {
    let Some(active) = &mut s.practise.active_attempt else {
        return;
    };
    let elapsed = active.started_at.elapsed().as_secs_f64();
    let bar = if active.bpm > 0.0 {
        Some(1.0 + elapsed / (240.0 / active.bpm))
    } else {
        None
    };
    active.events.push(NewAttemptEvent {
        time_sec: elapsed,
        bar,
        deck: deck.number(),
        kind: kind.to_owned(),
        value,
        extra: None,
    });
}

fn record_crossfader_event(s: &mut State, value: f64) {
    let Some(active) = &mut s.practise.active_attempt else {
        return;
    };
    let elapsed = active.started_at.elapsed().as_secs_f64();
    let bar = if active.bpm > 0.0 {
        Some(1.0 + elapsed / (240.0 / active.bpm))
    } else {
        None
    };
    active.events.push(NewAttemptEvent {
        time_sec: elapsed,
        bar,
        deck: 0,
        kind: "crossfader".to_owned(),
        value,
        extra: None,
    });
}

fn record_flx4_event(s: &mut State, event: Flx4Event, snap: &LiveEngineSnapshot) {
    let Some(active) = &mut s.practise.active_attempt else {
        return;
    };
    let elapsed = active.started_at.elapsed().as_secs_f64();
    let bar = if active.bpm > 0.0 {
        Some(1.0 + elapsed / (240.0 / active.bpm))
    } else {
        None
    };
    let push = |events: &mut Vec<NewAttemptEvent>, deck: u8, kind: &str, value: f64| {
        events.push(NewAttemptEvent {
            time_sec: elapsed,
            bar,
            deck,
            kind: kind.to_owned(),
            value,
            extra: None,
        });
    };
    match event {
        Flx4Event::PlayPause {
            deck,
            pressed: true,
        } => {
            let playing = snap.decks[deck.index()].playing;
            push(
                &mut active.events,
                deck.number(),
                if playing { "play" } else { "pause" },
                if playing { 1.0 } else { 0.0 },
            );
        }
        Flx4Event::Cue {
            deck,
            pressed: true,
        } => {
            push(&mut active.events, deck.number(), "pause", 0.0);
        }
        Flx4Event::Eq {
            deck,
            band: EqBand::Low,
            value,
        } => {
            push(&mut active.events, deck.number(), "eq_low", f64::from(value));
        }
        Flx4Event::ChannelFader { deck, value } => {
            push(&mut active.events, deck.number(), "fader", f64::from(value));
        }
        Flx4Event::Crossfader { value } => {
            push(&mut active.events, 0, "crossfader", f64::from(value));
        }
        _ => {}
    }
}

fn start_take(s: &mut State) {
    if s.practise.active_attempt.is_some() {
        return;
    }
    let snap = current_snapshot(s);
    let bpm = snap.decks[0].bpm.max(60.0);
    let from_track = s.practise.deck_tracks[0];
    let to_track = s.practise.deck_tracks[1];
    let set_id = set::draft(s).map(|d| d.set_id.clone());
    let mode = s.practise.session_mode.attempt_mode();
    let planned_bars = s.practise.active_bars;
    let mut initial_events = Vec::new();
    for (idx, deck) in [Deck::One, Deck::Two].into_iter().enumerate() {
        let d = snap.decks[idx];
        initial_events.push(NewAttemptEvent {
            time_sec: 0.0,
            bar: Some(1.0),
            deck: deck.number(),
            kind: if d.playing { "play".into() } else { "pause".into() },
            value: if d.playing { 1.0 } else { 0.0 },
            extra: None,
        });
        initial_events.push(NewAttemptEvent {
            time_sec: 0.0,
            bar: Some(1.0),
            deck: deck.number(),
            kind: "fader".into(),
            value: f64::from(d.fader),
            extra: None,
        });
        initial_events.push(NewAttemptEvent {
            time_sec: 0.0,
            bar: Some(1.0),
            deck: deck.number(),
            kind: "eq_low".into(),
            value: f64::from(d.eq[0]),
            extra: None,
        });
    }
    initial_events.push(NewAttemptEvent {
        time_sec: 0.0,
        bar: Some(1.0),
        deck: 0,
        kind: "crossfader".into(),
        value: f64::from(snap.crossfader),
        extra: None,
    });
    ensure_engine(s).start_capture();
    let now = Instant::now();
    s.practise.active_attempt = Some(ActiveTake {
        attempt_id: None,
        started_at: now,
        from_track,
        to_track,
        set_id: set_id.clone(),
        mode,
        bpm,
        planned_bars,
        events: initial_events,
        last_sample: now,
    });
    let new_attempt = NewAttempt {
        set_id,
        from_track_id: from_track,
        to_track_id: to_track,
        mode,
        notes: String::new(),
    };
    s.request(
        move |backend| backend.create_attempt(&new_attempt),
        |s, result| {
            if let Ok(attempt) = result
                && let Some(active) = &mut s.practise.active_attempt
                && active.attempt_id.is_none()
            {
                active.attempt_id = Some(attempt.id);
            }
        },
    );
    publish_live_state(s);
}

fn stop_take(s: &mut State) {
    let Some(active) = s.practise.active_attempt.take() else {
        return;
    };
    let data_dir = s.backend.as_ref().map(|backend| backend.data_dir().to_path_buf());
    let mut stopped_capture = false;
    let wav_path = data_dir.and_then(|dir| {
        let dir = dir.join("takes");
        std::fs::create_dir_all(&dir).ok()?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let path: PathBuf = dir.join(format!("take-{ts}.wav"));
        stopped_capture = true;
        let saved = ensure_engine(s).stop_capture_to_wav(&path).ok()?;
        (saved > 0.0).then(|| path.to_string_lossy().into_owned())
    });
    if !stopped_capture {
        let fallback_path = std::env::temp_dir().join("headroom-take-discard.wav");
        let _ = ensure_engine(s).stop_capture_to_wav(&fallback_path);
        let _ = std::fs::remove_file(&fallback_path);
    }
    let eval_events: Vec<AttemptEvent> = active
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| AttemptEvent {
            id: i as i64,
            attempt_id: active.attempt_id.unwrap_or(0),
            time_sec: e.time_sec,
            bar: e.bar,
            deck: e.deck,
            kind: e.kind.clone(),
            value: e.value,
            extra: e.extra.clone(),
        })
        .collect();
    let diagnostics =
        analyze::analyze_attempt_events(&eval_events, active.bpm, active.planned_bars);
    s.practise.live_coach = Some((diagnostics.summary.clone(), diagnostics.rating));
    if let (Some(a), Some(b)) = (active.from_track, active.to_track) {
        let rehearsal = match diagnostics.rating {
            AttemptRating::Landed => Some(Rehearsal::Works),
            AttemptRating::NeedsWork | AttemptRating::Clash => Some(Rehearsal::NeedsWork),
            AttemptRating::Unrated => None,
        };
        if let Some(rehearsal) = rehearsal {
            set::set_rehearsal(s, format!("{a}:{b}"), rehearsal);
        }
    }
    let events = active.events;
    let attempt_id = active.attempt_id;
    let fallback = NewAttempt {
        set_id: active.set_id,
        from_track_id: active.from_track,
        to_track_id: active.to_track,
        mode: active.mode,
        notes: String::new(),
    };
    s.request(
        move |backend| {
            let id = match attempt_id {
                Some(id) => id,
                None => backend.create_attempt(&fallback)?.id,
            };
            backend.record_attempt_events(id, &events)?;
            backend.finish_attempt(id, wav_path.as_deref(), &diagnostics)
        },
        |s, result| {
            match result {
                Ok(_) => {
                    refresh_attempts(s);
                    learn::refresh_attempts(s);
                }
                Err(err) => s.notice = Some(err),
            }
        },
    );
    publish_live_state(s);
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let events = s.practise.flx4.poll_events();
    if !events.is_empty() {
        changed = true;
        let ids = crate_track_ids(s);
        for event in events {
            match event {
                Flx4Event::BrowseEncoder { delta } if !ids.is_empty() => {
                    let next = (s.practise.selected_row as isize + isize::from(delta))
                        .clamp(0, ids.len().saturating_sub(1) as isize)
                        as usize;
                    s.practise.selected_row = next;
                }
                Flx4Event::LoadDeck { deck } => {
                    if let Some(&track_id) = ids.get(s.practise.selected_row) {
                        load_deck(s, deck, track_id, None);
                    }
                }
                _ => {
                    let leds = ensure_engine(s).apply_flx4(event);
                    for led in leds {
                        s.practise.flx4.send_led(led);
                    }
                    let snap = current_snapshot(s);
                    record_flx4_event(s, event, &snap);
                }
            }
        }
    }

    let snap = current_snapshot(s);
    let any_playing = snap.decks[0].playing || snap.decks[1].playing;
    let recording = s.practise.active_attempt.is_some() || snap.recording;

    if let Some(active) = &mut s.practise.active_attempt
        && active.last_sample.elapsed() >= Duration::from_millis(500)
    {
        active.last_sample = Instant::now();
        let elapsed = active.started_at.elapsed().as_secs_f64();
        let bar = if active.bpm > 0.0 {
            Some(1.0 + elapsed / (240.0 / active.bpm))
        } else {
            None
        };
        for (idx, deck) in [Deck::One, Deck::Two].into_iter().enumerate() {
            let d = snap.decks[idx];
            active.events.push(NewAttemptEvent {
                time_sec: elapsed,
                bar,
                deck: deck.number(),
                kind: "eq_low".into(),
                value: f64::from(d.eq[0]),
                extra: None,
            });
        }
    }

    let live_clash = if any_playing {
        let xf_l = ((1.0 - snap.crossfader) * 2.0).clamp(0.0, 1.0);
        let xf_r = (snap.crossfader * 2.0).clamp(0.0, 1.0);
        let audible_both = snap.decks[0].playing
            && snap.decks[1].playing
            && snap.decks[0].fader * xf_l > 0.25
            && snap.decks[1].fader * xf_r > 0.25;
        audible_both && snap.decks[0].eq[0] > 0.35 && snap.decks[1].eq[0] > 0.35
    } else {
        false
    };
    if live_clash {
        s.practise.live_coach = Some((
            "Both lows are up. Cut Deck 1 Low on the phrase.".into(),
            AttemptRating::Clash,
        ));
    } else if s
        .practise
        .live_coach
        .as_ref()
        .is_some_and(|(msg, _)| msg == "Both lows are up. Cut Deck 1 Low on the phrase.")
    {
        s.practise.live_coach = None;
    }

    let midi_changed = changed;
    if any_playing {
        s.player.pause();
    }
    if any_playing || recording {
        tx.wake_after(PLAYHEAD_TICK);
        changed = true;
    }

    let publish_due = s
        .practise
        .last_live_publish
        .is_none_or(|t| t.elapsed() >= LIVE_PUBLISH_INTERVAL);
    if midi_changed || ((any_playing || recording) && publish_due) {
        publish_live_state(s);
    }

    if s.tab == Tab::Practise && !s.practise.auto_loaded && s.data.is_some() {
        auto_load_initial_pair(s);
    }

    changed
}

fn format_deck_time(seconds: f64, negative: bool) -> String {
    let clamped = seconds.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let secs = clamped % 60.0;
    let sign = if negative { "-" } else { "" };
    format!("{sign}{mins:02}:{secs:04.1}")
}

fn format_mmss(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

fn track_meta(s: &State, id: Option<Id>) -> (String, String, Option<f64>, Option<String>, f64) {
    let Some(id) = id else {
        return ("Load a track".into(), String::new(), None, None, 0.0);
    };
    let track = s
        .data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == id));
    let facts = s.facts.get(&id);
    let title = track.map_or_else(|| format!("Track {id}"), |t| t.name().to_owned());
    let artist = track
        .and_then(|t| t.artist.clone())
        .unwrap_or_default();
    let bpm = facts.and_then(|f| f.bpm);
    let key = facts.and_then(|f| f.key.clone());
    let dur = track.and_then(|t| t.duration).unwrap_or(0.0);
    (title, artist, bpm, key, dur)
}

fn bars_countdown(pos: f64, dur: f64, bpm: f64, analysis: Option<&Analysis>) -> String {
    if bpm <= 0.0 {
        return "0.0 Bars".into();
    }
    let bar_sec = 240.0 / bpm;
    let target = analysis
        .and_then(|a| a.phrases.iter().find(|p| p.start > pos + 0.05).map(|p| p.start))
        .unwrap_or(dur);
    let rem_bars = ((target - pos) / bar_sec).max(0.0);
    format!("-{rem_bars:.1} Bars")
}

pub(crate) fn zoomed_wave_lane(
    analysis: Option<Arc<Analysis>>,
    overview: Option<Arc<Vec<[u8; 3]>>>,
    position_sec: f64,
    duration_sec: f64,
    bpm: f64,
    height: f32,
    lane_width: f32,
    curve_primary: Option<(Vec<[f32; 2]>, Color)>,
    curve_target: Option<Vec<[f32; 2]>>,
) -> El {
    let bpm = if bpm > 20.0 { bpm } else { 128.0 };
    let bar_sec = 240.0 / bpm;
    let half_window = (ZOOM_BARS * 0.5) * bar_sec;
    let view_start = position_sec - half_window;
    let view_end = position_sec + half_window;
    let span = (view_end - view_start).max(1.0);
    let phrases: Vec<AnalysisPhrase> = analysis
        .as_ref()
        .map(|a| a.phrases.clone())
        .unwrap_or_default();
    let phrases_for_canvas = phrases.clone();

    let wave_canvas = canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], rb_black());
        if w <= 2.0 || h <= 2.0 {
            return shape;
        }
        let phrase_h = 13.0_f32;
        let plot_h = (h - phrase_h).max(8.0);
        let mid = plot_h * 0.5;

        let to_x = |t: f64| ((t - view_start) / span) as f32 * w;
        let to_t = |x: f32| view_start + f64::from(x / w) * span;

        if let Some(a) = analysis.as_ref()
            && !a.beats.is_empty()
        {
            let first = a.beats.partition_point(|b| b.time < view_start);
            for beat in a.beats[first..].iter().take_while(|b| b.time <= view_end) {
                let bx = to_x(beat.time);
                let is_bar = beat.beat == 1;
                shape = shape.line(
                    [bx, 0.0],
                    [bx, plot_h],
                    if is_bar { 1.0 } else { 0.7 },
                    LineCap::Butt,
                    Color::WHITE.alpha(if is_bar { 0.28 } else { 0.09 }),
                );
                if is_bar {
                    shape = shape.fill(
                        [[bx - 3.0, 0.0], [bx + 3.0, 0.0], [bx, 4.0]],
                        srgb_color(0xe8, 0x38, 0x38),
                    );
                }
            }
        } else {
            let beat_sec = 60.0 / bpm;
            let first_beat = (view_start / beat_sec).floor() as i64;
            let last_beat = (view_end / beat_sec).ceil() as i64;
            for b in first_beat..=last_beat {
                let t = b as f64 * beat_sec;
                if t < 0.0 {
                    continue;
                }
                let bx = to_x(t);
                let is_bar = b.rem_euclid(4) == 0;
                shape = shape.line(
                    [bx, 0.0],
                    [bx, plot_h],
                    if is_bar { 1.0 } else { 0.7 },
                    LineCap::Butt,
                    Color::WHITE.alpha(if is_bar { 0.28 } else { 0.09 }),
                );
                if is_bar {
                    shape = shape.fill(
                        [[bx - 3.0, 0.0], [bx + 3.0, 0.0], [bx, 4.0]],
                        srgb_color(0xe8, 0x38, 0x38),
                    );
                }
            }
        }

        let step = 2.0_f32;
        if let Some(bands) = analysis
            .as_ref()
            .and_then(|a| a.bands.as_ref())
            .filter(|b| !b.low.is_empty() && b.rate > 0.0)
        {
            let len = bands.low.len().min(bands.mid.len()).min(bands.high.len());
            let mut x = 0.0_f32;
            while x < w {
                let t0 = to_t(x);
                let t1 = to_t(x + step);
                if t1 > 0.0 {
                    let from = ((t0.max(0.0) * bands.rate).floor() as usize).min(len);
                    let to = ((t1.max(0.0) * bands.rate).ceil() as usize)
                        .max(from + 1)
                        .min(len);
                    if from < to {
                        let peak = |slice: &[f32]| {
                            (slice[from..to]
                                .iter()
                                .copied()
                                .fold(0.0_f32, f32::max)
                                / 100.0)
                                .min(1.0)
                        };
                        let lo = peak(&bands.low);
                        let md = peak(&bands.mid);
                        let hi = peak(&bands.high);
                        let amp = lo.max(md).max(hi);
                        let bh = amp * mid * 0.94;
                        if bh > 0.6 {
                            let (col, core) = pioneer_rgb_color(lo, md, hi, 0.96);
                            let bw = (step - 0.35).max(1.0);
                            shape = shape.rect([x, mid - bh, bw, bh * 2.0], col);
                            if bh > 3.5 {
                                let ch = bh * 0.36;
                                shape = shape.rect([x, mid - ch, bw, ch * 2.0], core);
                            }
                        }
                    }
                }
                x += step;
            }
        } else if let Some(rgb) = overview.as_ref().filter(|v| !v.is_empty())
            && duration_sec > 0.0
        {
            let n = rgb.len();
            let mut x = 0.0_f32;
            while x < w {
                let t = to_t(x);
                if t >= 0.0 && t <= duration_sec {
                    let idx = (((t / duration_sec) * n as f64).floor() as usize).min(n - 1);
                    let [r, g, b] = rgb[idx];
                    let lo = f32::from(r) / 255.0;
                    let md = f32::from(g) / 255.0;
                    let hi = f32::from(b) / 255.0;
                    let amp = lo.max(md).max(hi);
                    let bh = amp * mid * 0.94;
                    if bh > 0.6 {
                        let (col, core) = pioneer_rgb_color(lo, md, hi, 0.96);
                        let bw = (step - 0.35).max(1.0);
                        shape = shape.rect([x, mid - bh, bw, bh * 2.0], col);
                        if bh > 3.5 {
                            let ch = bh * 0.36;
                            shape = shape.rect([x, mid - ch, bw, ch * 2.0], core);
                        }
                    }
                }
                x += step;
            }
        } else {
            shape = shape.line([0.0, mid], [w, mid], 1.0, LineCap::Butt, Color::WHITE.alpha(0.12));
        }

        for p in &phrases_for_canvas {
            let x0 = to_x(p.start).clamp(0.0, w);
            let x1 = to_x(p.end).clamp(0.0, w);
            if x1 > x0 + 1.0 {
                let (bg, _) = phrase_palette(&p.label);
                shape = shape.rect([x0, plot_h + 1.0, (x1 - x0 - 1.0).max(1.0), phrase_h - 1.0], bg);
            }
        }

        if let Some((pts, color)) = &curve_primary {
            let mapped: Vec<[f32; 2]> = pts
                .iter()
                .map(|&[cx, cy]| [cx * w, (1.0 - cy) * (plot_h - 10.0) + 5.0])
                .collect();
            if mapped.len() >= 2 {
                shape = shape.stroke(mapped, 2.0, *color);
            }
        }
        if let Some(pts) = &curve_target {
            let mapped: Vec<[f32; 2]> = pts
                .iter()
                .map(|&[cx, cy]| [cx * w, (1.0 - cy) * (plot_h - 10.0) + 5.0])
                .collect();
            for seg in mapped.windows(2) {
                let dx = seg[1][0] - seg[0][0];
                let dy = seg[1][1] - seg[0][1];
                let dist = (dx * dx + dy * dy).sqrt();
                let steps = (dist / 8.0).ceil().max(1.0) as usize;
                for i in (0..steps).step_by(2) {
                    let f0 = i as f32 / steps as f32;
                    let f1 = ((i + 1) as f32 / steps as f32).min(1.0);
                    let p0 = [seg[0][0] + dx * f0, seg[0][1] + dy * f0];
                    let p1 = [seg[0][0] + dx * f1, seg[0][1] + dy * f1];
                    shape = shape.line(p0, p1, 1.6, LineCap::Butt, rb_green());
                }
            }
        }

        let px = w * 0.5;
        shape = shape.rect([px - 0.8, 0.0, 1.6, h], Color::WHITE);
        shape
    })
    .w_full()
    .h(height);

    let mut container = el()
        .w_full()
        .h(height)
        .fill(rb_black())
        .clip_soft(0.0)
        .child(wave_canvas);

    for p in &phrases {
        let f0 = ((p.start - view_start) / span) as f32;
        let f1 = ((p.end - view_start) / span) as f32;
        let s0 = f0.clamp(0.0, 1.0);
        let s1 = f1.clamp(0.0, 1.0);
        if s1 - s0 > 0.05 {
            let (_, fg) = phrase_palette(&p.label);
            let label = p.label.to_uppercase();
            let width = ((s1 - s0) * lane_width.max(320.0) - 8.0).max(20.0);
            container = container.child(
                text(label)
                    .font(TextStyle::new(8.5, 700.0))
                    .color(fg)
                    .w(width)
                    .truncate()
                    .pin(Some(s0 * lane_width.max(320.0) + 4.0), None, None, Some(1.0)),
            );
        }
    }

    container
}

fn overview_wave(
    analysis: Option<Arc<Analysis>>,
    overview: Option<Arc<Vec<[u8; 3]>>>,
    played_frac: f32,
    height: f32,
) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], rb_black());
        if w <= 2.0 || h <= 2.0 {
            return shape;
        }
        let mid = h * 0.5;
        let step = 1.6_f32;
        if let Some(bands) = analysis
            .as_ref()
            .and_then(|a| a.bands.as_ref())
            .filter(|b| !b.low.is_empty() && !b.mid.is_empty() && !b.high.is_empty())
        {
            let len = bands.low.len().min(bands.mid.len()).min(bands.high.len());
            let mut x = 0.0_f32;
            while x < w {
                let from = (((x / w) * len as f32).floor() as usize).min(len - 1);
                let to = ((((x + step) / w) * len as f32).ceil() as usize)
                    .max(from + 1)
                    .min(len);
                let peak = |slice: &[f32]| {
                    (slice[from..to]
                        .iter()
                        .copied()
                        .fold(0.0_f32, f32::max)
                        / 100.0)
                        .min(1.0)
                };
                let lo = peak(&bands.low);
                let md = peak(&bands.mid);
                let hi = peak(&bands.high);
                let amp = lo.max(md).max(hi);
                let bh = amp * mid * 0.94;
                if bh > 0.5 {
                    let (col, core) = pioneer_rgb_color(lo, md, hi, 0.95);
                    shape = shape.rect([x, mid - bh, 1.3, bh * 2.0], col);
                    if bh > 3.0 {
                        let ch = bh * 0.34;
                        shape = shape.rect([x, mid - ch, 1.3, ch * 2.0], core);
                    }
                }
                x += step;
            }
        } else if let Some(rgb) = overview.as_ref().filter(|v| !v.is_empty()) {
            let n = rgb.len();
            let mut x = 0.0_f32;
            while x < w {
                let idx = (((x / w) * n as f32).floor() as usize).min(n - 1);
                let [r, g, b] = rgb[idx];
                let lo = f32::from(r) / 255.0;
                let md = f32::from(g) / 255.0;
                let hi = f32::from(b) / 255.0;
                let amp = lo.max(md).max(hi);
                let bh = amp * mid * 0.94;
                if bh > 0.5 {
                    let (col, core) = pioneer_rgb_color(lo, md, hi, 0.95);
                    shape = shape.rect([x, mid - bh, 1.3, bh * 2.0], col);
                    if bh > 3.0 {
                        let ch = bh * 0.34;
                        shape = shape.rect([x, mid - ch, 1.3, ch * 2.0], core);
                    }
                }
                x += step;
            }
        }
        let px = (w * played_frac.clamp(0.0, 1.0)).clamp(1.0, w - 1.0);
        shape.rect([px - 0.8, 0.0, 1.6, h], Color::WHITE)
    })
    .w_full()
    .h(height)
}

fn mini_wave(overview: Option<Arc<Vec<[u8; 3]>>>) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], rb_black());
        let Some(rgb) = overview.as_ref().filter(|v| !v.is_empty()) else {
            return shape.line([0.0, h * 0.5], [w, h * 0.5], 1.0, LineCap::Butt, Color::WHITE.alpha(0.14));
        };
        let n = rgb.len();
        let mid = h * 0.5;
        let step = 1.8_f32;
        let mut x = 0.0_f32;
        while x < w {
            let idx = (((x / w) * n as f32).floor() as usize).min(n - 1);
            let [r, g, b] = rgb[idx];
            let lo = f32::from(r) / 255.0;
            let md = f32::from(g) / 255.0;
            let hi = f32::from(b) / 255.0;
            let amp = lo.max(md).max(hi);
            let bh = (amp * mid * 0.92).max(if amp > 0.03 { 1.0 } else { 0.0 });
            if bh > 0.4 {
                let (col, _) = pioneer_rgb_color(lo, md, hi, 0.95);
                shape = shape.rect([x, mid - bh, 1.4, bh * 2.0], col);
            }
            x += step;
        }
        shape
    })
    .w(132.0)
    .h(18.0)
    .radius(2.0)
    .clip_rounded(2.0)
}

fn phrase_ribbon(
    s: &State,
    track_id: Option<Id>,
    analysis: Option<&Analysis>,
    duration: f64,
) -> El {
    let mut strip = row().w_full().h(15.0).gap(1.0).fill(rb_black()).pt(1.0);
    if let Some(a) = analysis.filter(|a| !a.phrases.is_empty()) {
        let total = duration.max(a.duration).max(1.0);
        for p in &a.phrases {
            let weight = ((p.end - p.start) / total).max(0.03) as f32;
            let (bg, fg) = phrase_palette(&p.label);
            strip = strip.child(
                row()
                    .grow(weight)
                    .min_w(0.0)
                    .h(14.0)
                    .pl(4.0)
                    .center_y()
                    .fill(bg)
                    .child(
                        text(p.label.to_uppercase())
                            .font(TextStyle::new(8.5, 700.0))
                            .color(fg)
                            .truncate(),
                    ),
            );
        }
    } else {
        let analyzing = track_id.is_some() && s.analysis_status.active == track_id;
        let label = if analyzing {
            "ANALYZING..."
        } else if track_id.is_some() {
            "UNANALYZED · CLICK TO ANALYZE"
        } else {
            "UNANALYZED"
        };
        let empty = row()
            .grow(1.0)
            .h(14.0)
            .pl(4.0)
            .center_y()
            .fill(srgb_color(0x1b, 0x1b, 0x22))
            .child(
                text(label)
                    .font(TextStyle::new(8.5, 600.0))
                    .color(if analyzing { rb_blue() } else { rb_dim() }),
            );
        let empty = match track_id.filter(|_| !analyzing) {
            Some(id) => clickable(
                empty,
                "Analyze loaded track",
                format!("analyze-deck-track-{id}"),
                move |s| s.enqueue_analysis(&[id]),
            ),
            None => empty,
        };
        strip = strip.child(empty);
    }
    strip
}

fn circle_points(cx: f32, cy: f32, r: f32, start_angle: f32, sweep: f32, segs: usize) -> Vec<[f32; 2]> {
    (0..=segs)
        .map(|i| {
            let a = start_angle + sweep * (i as f32 / segs as f32);
            [cx + r * a.cos(), cy + r * a.sin()]
        })
        .collect()
}

fn jog_wheel(bpm: f64, pitch_percent: f32, angle: f32) -> El {
    let bpm_str = format!("{bpm:.2}");
    let sign = if pitch_percent > 0.05 { "+" } else { "" };
    let pitch_str = format!("{sign}{pitch_percent:.1}% ±6");
    let wheel = canvas_with(move |[w, h], _| {
        let cx = w * 0.5;
        let cy = h * 0.5;
        let mut shape = Shape::new().view_box(w, h);
        shape = shape
            .fill(circle_points(cx, cy, 45.0, 0.0, TAU, 48), srgb_color(0x0d, 0x0d, 0x10))
            .stroke(circle_points(cx, cy, 45.0, 0.0, TAU, 48), 1.5, Color::WHITE.alpha(0.16))
            .stroke(circle_points(cx, cy, 41.0, 0.0, TAU, 48), 3.0, Color::WHITE.alpha(0.22))
            .stroke(circle_points(cx, cy, 41.0, angle, TAU * 0.42, 32), 3.0, Color::WHITE)
            .fill(circle_points(cx, cy, 35.0, 0.0, TAU, 40), srgb_color(0x09, 0x09, 0x0c));
        shape
    })
    .absolute(0.0, 0.0)
    .size(96.0, 96.0);

    el().size(96.0, 96.0)
        .child(wheel)
        .child(
            col()
                .absolute(0.0, 0.0)
                .size(96.0, 96.0)
                .center()
                .gap(1.0)
                .child(
                    text(bpm_str)
                        .font(TextStyle::new(15.5, 700.0).features("'tnum' 1"))
                        .color(Color::WHITE),
                )
                .child(
                    text(pitch_str)
                        .font(TextStyle::new(9.5, 600.0).features("'tnum' 1"))
                        .color(srgb_color(0x9a, 0x9a, 0xa6)),
                ),
        )
}

fn pad_button(
    title: impl Into<String>,
    sub: impl Into<String>,
    border: Color,
    title_color: Color,
    sub_color: Color,
    key: String,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let label = title.into();
    let sub_label = sub.into();
    clickable(
        col()
            .grow(1.0)
            .min_w(0.0)
            .h(36.0)
            .px(6.0)
            .py(4.0)
            .justify_between()
            .radius(3.0)
            .fill(rb_well())
            .hover_fill(rb_ctrl())
            .border(1.0, border)
            .child(
                text(label.clone())
                    .font(TextStyle::new(10.5, 650.0).features("'tnum' 1"))
                    .color(title_color)
                    .truncate(),
            )
            .child(
                text(sub_label)
                    .font(TextStyle::new(9.0, 600.0).features("'tnum' 1"))
                    .color(sub_color)
                    .truncate(),
            ),
        label,
        key,
        action,
    )
}

fn deck_panel(s: &State, deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let idx = deck.index();
    let track_id = snap.track_id.or(s.practise.deck_tracks[idx]);
    let (title, artist, fact_bpm, fact_key, fact_dur) = track_meta(s, track_id);
    let analysis = track_id.and_then(|id| s.practise.deck_analyses.get(&id).cloned());
    let overview = track_id.and_then(|id| s.overviews.get(&id).cloned());
    let bpm = fact_bpm.unwrap_or(snap.bpm);
    let effective_bpm = bpm * snap.rate;
    let duration = if snap.duration_sec > 0.1 {
        snap.duration_sec
    } else {
        fact_dur.max(analysis.as_ref().map_or(0.0, |a| a.duration))
    };
    let elapsed = snap.position_sec.clamp(0.0, duration.max(0.0));
    let remaining = (duration - elapsed).max(0.0);
    let key_str = fact_key.as_deref().unwrap_or("--");
    let shifted_key = if s.practise.deck_key_shift[idx] == 0 {
        key_str.to_owned()
    } else {
        format!("{key_str}{:+}", s.practise.deck_key_shift[idx])
    };
    let art = match track_id {
        Some(id) => cover(s, id, 32.0),
        None => el()
            .size(32.0, 32.0)
            .radius(3.0)
            .fill(if deck == Deck::One {
                srgb_color(0x36, 0x22, 0x28)
            } else {
                srgb_color(0x1e, 0x2a, 0x38)
            }),
    };

    let sync_btn_label = if snap.is_master { "MASTER" } else { "SYNC" };
    let sync_bg = if snap.sync_enabled {
        rb_blue()
    } else {
        rb_well()
    };
    let sync_border = if snap.sync_enabled {
        rb_blue()
    } else if snap.is_master {
        rb_amber()
    } else {
        rb_line()
    };
    let sync_fg = if snap.sync_enabled {
        Color::WHITE
    } else if snap.is_master {
        rb_amber()
    } else {
        rb_sec()
    };

    let header = row()
        .px(12.0)
        .py(8.0)
        .fill(rb_hdr())
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .gap(10.0)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(deck.number().to_string())
                        .font(TextStyle::new(12.0, 700.0))
                        .color(rb_dim())
                        .w(12.0),
                )
                .child(art)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(2.0)
                        .child(
                            text(title)
                                .font(TextStyle::new(13.0, 700.0))
                                .color(rb_ink())
                                .truncate(),
                        )
                        .child(
                            row()
                                .gap(10.0)
                                .child(
                                    text(artist)
                                        .font(TextStyle::new(11.0, 500.0))
                                        .color(rb_sec())
                                        .truncate()
                                        .shrink(),
                                )
                                .child(
                                    text(format!("{bpm:.2}"))
                                        .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                                        .color(rb_sec()),
                                )
                                .child(
                                    text(key_str)
                                        .font(TextStyle::new(11.0, 600.0))
                                        .color(rb_sec()),
                                ),
                        ),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(10.0)
                .child(
                    text(format_deck_time(remaining, true))
                        .font(TextStyle::new(14.5, 700.0).features("'tnum' 1"))
                        .color(rb_ink()),
                )
                .child(
                    text(format_deck_time(elapsed, false))
                        .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                        .color(rb_dim()),
                )
                .child(
                    col()
                        .align(Align::Center)
                        .gap(2.0)
                        .child(
                            text("KEY SYNC")
                                .font(TextStyle::new(8.5, 700.0))
                                .color(rb_sec()),
                        )
                        .child(
                            row()
                                .h(18.0)
                                .px(5.0)
                                .gap(4.0)
                                .center_y()
                                .radius(3.0)
                                .fill(rb_well())
                                .border(1.0, rb_line())
                                .child(clickable(
                                    text("<").font(TextStyle::new(9.5, 700.0)).color(rb_sec()),
                                    "Key down",
                                    format!("deck-{}-key-down", deck.number()),
                                    move |s| {
                                        let slot = &mut s.practise.deck_key_shift[idx];
                                        *slot = (*slot - 1).clamp(-6, 6);
                                    },
                                ))
                                .child(
                                    text(shifted_key)
                                        .font(TextStyle::new(9.5, 700.0).features("'tnum' 1"))
                                        .color(rb_sec()),
                                )
                                .child(clickable(
                                    text(">").font(TextStyle::new(9.5, 700.0)).color(rb_sec()),
                                    "Key up",
                                    format!("deck-{}-key-up", deck.number()),
                                    move |s| {
                                        let slot = &mut s.practise.deck_key_shift[idx];
                                        *slot = (*slot + 1).clamp(-6, 6);
                                    },
                                )),
                        ),
                )
                .child(
                    col()
                        .align(Align::Center)
                        .gap(2.0)
                        .child(
                            text("BEAT SYNC")
                                .font(TextStyle::new(8.5, 700.0))
                                .color(rb_sec()),
                        )
                        .child(clickable(
                            el().h(18.0)
                                .px(6.0)
                                .center()
                                .radius(3.0)
                                .fill(sync_bg)
                                .border(1.0, sync_border)
                                .child(
                                    text(sync_btn_label)
                                        .font(TextStyle::new(9.5, 700.0))
                                        .color(sync_fg),
                                ),
                            sync_btn_label,
                            format!("deck-{}-sync", deck.number()),
                            move |s| {
                                let next = !current_snapshot(s).decks[idx].sync_enabled;
                                ensure_engine(s).set_sync(deck, next);
                                publish_live_state(s);
                            },
                        )),
                ),
        );

    let played_frac = if duration > 0.0 {
        (elapsed / duration) as f32
    } else {
        0.0
    };
    let overview_section = col()
        .fill(rb_black())
        .pt(3.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(overview_wave(analysis.clone(), overview, played_frac, 28.0))
        .child(phrase_ribbon(s, track_id, analysis.as_deref(), duration));

    let stems_spec: [(&str, Color, Color); 4] = [
        ("VOCAL", srgb_color(0x29, 0x9e, 0x5e), srgb_color(0x54, 0xe0, 0x95)),
        ("INST", srgb_color(0xb5, 0x84, 0x2a), srgb_color(0xf2, 0xbe, 0x5c)),
        ("BASS", srgb_color(0xb5, 0x3a, 0x54), srgb_color(0xff, 0x70, 0x8c)),
        ("DRUMS", srgb_color(0x2b, 0x6c, 0xc4), srgb_color(0x6b, 0xb4, 0xff)),
    ];
    let mut stems = row()
        .h(22.0)
        .px(12.0)
        .fill(srgb_color(0x12, 0x12, 0x16))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .gap(6.0);
    if deck == Deck::One {
        stems = stems.justify_end();
    }
    stems = stems.child(
        text("MUTE")
            .font(TextStyle::new(9.5, 700.0))
            .color(rb_dim()),
    );
    for (stem_idx, (label, border_col, fg_col)) in stems_spec.into_iter().enumerate() {
        let muted = snap.stem_mutes[stem_idx];
        stems = stems.child(clickable(
            el().h(16.0)
                .px(6.0)
                .center()
                .radius(3.0)
                .fill(if muted { border_col } else { rb_well() })
                .border(1.0, border_col)
                .child(
                    text(label)
                        .font(TextStyle::new(9.0, 700.0))
                        .color(if muted { Color::BLACK } else { fg_col }),
                ),
            format!("Mute {label}"),
            format!("deck-{}-stem-{stem_idx}", deck.number()),
            move |s| {
                let next = !current_snapshot(s).decks[idx].stem_mutes[stem_idx];
                ensure_engine(s).set_stem_mute(deck, stem_idx, next);
                publish_live_state(s);
            },
        ));
    }

    let pads = build_pads(s, deck, snap, analysis.as_deref());

    let loop_auto = s.practise.deck_loop_auto[idx];
    let loop_box = col()
        .w(64.0)
        .align(Align::Center)
        .gap(4.0)
        .px(4.0)
        .py(6.0)
        .radius(4.0)
        .fill(rb_well())
        .border(1.0, if snap.loop_active { rb_blue() } else { rb_line() })
        .child(clickable(
            text(snap.loop_bars.to_string())
                .font(TextStyle::new(13.0, 700.0).features("'tnum' 1"))
                .color(if snap.loop_active { rb_blue() } else { rb_ink() }),
            "Toggle loop",
            format!("deck-{}-loop-toggle", deck.number()),
            move |s| {
                let cur = current_snapshot(s).decks[idx];
                ensure_engine(s).set_loop_bars(deck, cur.loop_bars, !cur.loop_active);
                publish_live_state(s);
            },
        ))
        .child(
            row()
                .gap(4.0)
                .justify_center()
                .child(clickable(
                    el().px(6.0)
                        .py(3.0)
                        .radius(3.0)
                        .fill(rb_ctrl())
                        .border(1.0, rb_line())
                        .child(text("<").font(TextStyle::new(9.5, 700.0)).color(rb_sec())),
                    "Halve loop",
                    format!("deck-{}-loop-half", deck.number()),
                    move |s| {
                        let cur = current_snapshot(s).decks[idx];
                        let bars = (cur.loop_bars / 2).max(1);
                        ensure_engine(s).set_loop_bars(deck, bars, cur.loop_active);
                        publish_live_state(s);
                    },
                ))
                .child(clickable(
                    el().px(6.0)
                        .py(3.0)
                        .radius(3.0)
                        .fill(rb_ctrl())
                        .border(1.0, rb_line())
                        .child(text(">").font(TextStyle::new(9.5, 700.0)).color(rb_sec())),
                    "Double loop",
                    format!("deck-{}-loop-dbl", deck.number()),
                    move |s| {
                        let cur = current_snapshot(s).decks[idx];
                        let bars = cur.loop_bars.saturating_mul(2).min(64);
                        ensure_engine(s).set_loop_bars(deck, bars, cur.loop_active);
                        publish_live_state(s);
                    },
                )),
        )
        .child(
            row()
                .gap(4.0)
                .justify_center()
                .child(clickable(
                    el().px(5.0)
                        .py(3.0)
                        .radius(3.0)
                        .fill(if loop_auto { rb_blue() } else { rb_ctrl() })
                        .border(1.0, if loop_auto { rb_blue() } else { rb_line() })
                        .child(
                            text("AU")
                                .font(TextStyle::new(9.0, 700.0))
                                .color(if loop_auto { Color::WHITE } else { rb_sec() }),
                        ),
                    "Auto loop",
                    format!("deck-{}-loop-au", deck.number()),
                    move |s| {
                        s.practise.deck_loop_auto[idx] = true;
                        let cur = current_snapshot(s).decks[idx];
                        ensure_engine(s).set_loop_bars(deck, cur.loop_bars, true);
                        publish_live_state(s);
                    },
                ))
                .child(clickable(
                    el().px(5.0)
                        .py(3.0)
                        .radius(3.0)
                        .fill(if !loop_auto { rb_blue() } else { rb_ctrl() })
                        .border(1.0, if !loop_auto { rb_blue() } else { rb_line() })
                        .child(
                            text("MA")
                                .font(TextStyle::new(9.0, 700.0))
                                .color(if !loop_auto { Color::WHITE } else { rb_sec() }),
                        ),
                    "Manual loop",
                    format!("deck-{}-loop-ma", deck.number()),
                    move |s| {
                        s.practise.deck_loop_auto[idx] = false;
                        let cur = current_snapshot(s).decks[idx];
                        ensure_engine(s).set_loop_bars(deck, cur.loop_bars, false);
                        publish_live_state(s);
                    },
                )),
        );

    let tp_col = col()
        .align(Align::Center)
        .gap(8.0)
        .child(clickable(
            el().size(30.0, 30.0)
                .radius(15.0)
                .center()
                .fill(rb_well())
                .hover_fill(rb_amber().alpha(0.18))
                .border(1.5, rb_amber())
                .child(
                    text("CUE")
                        .font(TextStyle::new(8.5, 700.0))
                        .color(rb_amber()),
                ),
            format!("Cue deck {}", deck.number()),
            format!("deck-{}-cue", deck.number()),
            move |s| {
                ensure_engine(s).cue(deck);
                record_manual_event(s, deck, "pause", 0.0);
                publish_live_state(s);
            },
        ))
        .child(clickable(
            el().size(30.0, 30.0)
                .radius(15.0)
                .center()
                .fill(if snap.playing {
                    rb_green().alpha(0.22)
                } else {
                    rb_well()
                })
                .hover_fill(rb_green().alpha(0.28))
                .border(1.5, rb_green())
                .child(
                    text(if snap.playing { "||" } else { "▶" })
                        .font(TextStyle::new(10.5, 700.0))
                        .color(rb_green()),
                ),
            format!("Play deck {}", deck.number()),
            format!("deck-{}-play", deck.number()),
            move |s| {
                ensure_engine(s).toggle_play(deck);
                let playing = current_snapshot(s).decks[idx].playing;
                record_manual_event(
                    s,
                    deck,
                    if playing { "play" } else { "pause" },
                    if playing { 1.0 } else { 0.0 },
                );
                publish_live_state(s);
            },
        ));

    let rot = (elapsed * snap.rate * (33.33 / 60.0)) as f32 * TAU
        + if deck == Deck::One { -0.5 } else { 0.35 };
    let jog = jog_wheel(effective_bpm, snap.pitch_percent, rot);

    let jog_unit = if deck == Deck::One {
        row()
            .w(136.0)
            .center_y()
            .justify_between()
            .gap(6.0)
            .child(tp_col)
            .child(jog)
    } else {
        row()
            .w(136.0)
            .center_y()
            .justify_between()
            .gap(6.0)
            .child(jog)
            .child(tp_col)
    };

    let ctrl_row = if deck == Deck::One {
        row()
            .px(12.0)
            .py(8.0)
            .fill(srgb_color(0x14, 0x14, 0x18))
            .center_y()
            .gap(8.0)
            .child(pads)
            .child(loop_box)
            .child(jog_unit)
    } else {
        row()
            .px(12.0)
            .py(8.0)
            .fill(srgb_color(0x14, 0x14, 0x18))
            .center_y()
            .gap(8.0)
            .child(jog_unit)
            .child(loop_box)
            .child(pads)
    };

    col()
        .grow(1.0)
        .min_w(0.0)
        .fill(rb_panel())
        .child(header)
        .child(overview_section)
        .child(stems)
        .child(ctrl_row)
}

fn build_pads(s: &State, deck: Deck, snap: &LiveDeckSnapshot, analysis: Option<&Analysis>) -> El {
    if deck == Deck::One {
        let intro_time = analysis
            .and_then(|a| {
                a.phrases
                    .iter()
                    .find(|p| p.label.to_ascii_lowercase().contains("intro"))
                    .map(|p| p.start)
                    .or_else(|| a.cues.first().map(|c| c.time))
            })
            .unwrap_or(0.0);
        let drop_time = analysis
            .and_then(|a| {
                a.phrases
                    .iter()
                    .find(|p| {
                        let l = p.label.to_ascii_lowercase();
                        l.contains("chorus") || l.contains("drop")
                    })
                    .map(|p| p.start)
                    .or_else(|| a.cues.get(1).map(|c| c.time))
            })
            .unwrap_or(60.0);
        let echo_on = snap.echo_send;
        let top_row = row()
            .gap(4.0)
            .child(pad_button(
                "-8 Bars",
                "Rewind",
                rb_amber(),
                rb_ink(),
                rb_amber(),
                "d1-pad-rew8".into(),
                |s| {
                    ensure_engine(s).jump_bars(Deck::One, -8);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "16",
                "Jump",
                rb_line(),
                rb_sec(),
                rb_dim(),
                "d1-pad-j16".into(),
                |s| {
                    ensure_engine(s).jump_bars(Deck::One, 16);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "Intro",
                format_mmss(intro_time),
                rb_blue(),
                rb_ink(),
                rb_dim(),
                "d1-pad-intro".into(),
                move |s| {
                    ensure_engine(s).seek(Deck::One, intro_time);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "Drop 1",
                format_mmss(drop_time),
                rb_green(),
                rb_ink(),
                rb_dim(),
                "d1-pad-drop1".into(),
                move |s| {
                    ensure_engine(s).seek(Deck::One, drop_time);
                    publish_live_state(s);
                },
            ));
        let bot_row = row()
            .gap(4.0)
            .child(pad_button(
                "32",
                "Jump",
                rb_line(),
                rb_sec(),
                rb_dim(),
                "d1-pad-j32".into(),
                |s| {
                    ensure_engine(s).jump_bars(Deck::One, 32);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "64",
                "Jump",
                rb_line(),
                rb_sec(),
                rb_dim(),
                "d1-pad-j64".into(),
                |s| {
                    ensure_engine(s).jump_bars(Deck::One, 64);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "Echo",
                if echo_on { "ON" } else { "3/4" },
                if echo_on { rb_blue() } else { rb_line() },
                if echo_on { rb_ink() } else { rb_sec() },
                if echo_on { rb_blue() } else { rb_dim() },
                "d1-pad-echo".into(),
                |s| {
                    let next = !current_snapshot(s).decks[0].echo_send;
                    ensure_engine(s).set_echo(Deck::One, next);
                    publish_live_state(s);
                },
            ))
            .child(pad_button(
                "Mark",
                "Flag",
                rb_line(),
                rb_sec(),
                rb_dim(),
                "d1-pad-mark".into(),
                |s| {
                    if s.practise.active_attempt.is_some() {
                        record_manual_event(s, Deck::One, "mark", 1.0);
                        s.practise.live_coach =
                            Some(("Flagged bar in active take.".into(), AttemptRating::Unrated));
                    } else {
                        let pos = current_snapshot(s).decks[0].position_sec;
                        s.practise.live_coach = Some((
                            format!("Marked {}", format_mmss(pos)),
                            AttemptRating::Unrated,
                        ));
                    }
                },
            ));
        col().grow(1.0).min_w(0.0).gap(4.0).child(top_row).child(bot_row)
    } else {
        let letters = ["A", "B", "C", "D", "E", "F", "G"];
        let mut points: Vec<(String, Option<f64>)> = Vec::with_capacity(7);
        if let Some(a) = analysis {
            for c in a.cues.iter().take(7) {
                let lbl = if c.label.trim().is_empty() {
                    format_mmss(c.time)
                } else {
                    c.label.clone()
                };
                points.push((lbl, Some(c.time)));
            }
            if points.is_empty() {
                for p in a.phrases.iter().take(7) {
                    points.push((p.label.clone(), Some(p.start)));
                }
            }
        }
        while points.len() < 7 {
            points.push((String::new(), None));
        }

        let make_pad = |idx: usize| {
            let (sub, target) = points[idx].clone();
            let border = match idx {
                0 if target.is_some() => rb_blue(),
                2 if target.is_some() => rb_green(),
                _ => rb_line(),
            };
            let title_col = if border == rb_line() { rb_sec() } else { rb_ink() };
            pad_button(
                letters[idx],
                sub,
                border,
                title_col,
                rb_dim(),
                format!("d2-pad-{idx}"),
                move |s| {
                    if let Some(sec) = target {
                        ensure_engine(s).seek(Deck::Two, sec);
                        publish_live_state(s);
                    }
                },
            )
        };

        let next_track_id = next_crate_track(s, s.practise.deck_tracks[1]);
        let top_row = row()
            .gap(4.0)
            .child(make_pad(0))
            .child(make_pad(1))
            .child(make_pad(2))
            .child(make_pad(3));
        let bot_row = row()
            .gap(4.0)
            .child(make_pad(4))
            .child(make_pad(5))
            .child(make_pad(6))
            .child(pad_button(
                "Next",
                "Cue",
                rb_amber(),
                rb_ink(),
                rb_amber(),
                "d2-pad-next".into(),
                move |s| {
                    if let Some(id) = next_track_id {
                        load_deck(s, Deck::Two, id, None);
                    }
                },
            ));
        col().grow(1.0).min_w(0.0).gap(4.0).child(top_row).child(bot_row)
    }
}

fn next_crate_track(s: &State, current: Option<Id>) -> Option<Id> {
    let ids = crate_track_ids(s);
    if ids.is_empty() {
        return s.data.as_ref()?.tracks.first().map(|t| t.id);
    }
    let pos = current
        .and_then(|cur| ids.iter().position(|&id| id == cur))
        .map_or(0, |i| (i + 1) % ids.len());
    ids.get(pos).copied()
}

fn coach_strip(s: &State) -> El {
    let summary = format!("{}, {} bars", s.practise.active_preset, s.practise.active_bars);
    let (note_text, note_color) = match &s.practise.live_coach {
        Some((msg, AttemptRating::Clash)) => (msg.clone(), rb_red()),
        Some((msg, AttemptRating::NeedsWork)) => (msg.clone(), rb_amber()),
        Some((msg, AttemptRating::Landed)) => (msg.clone(), rb_green()),
        Some((msg, AttemptRating::Unrated)) => (msg.clone(), rb_sec()),
        None => {
            if let Some(latest) = s.practise.attempts.first().filter(|a| !a.summary.is_empty()) {
                let col = match latest.rating {
                    AttemptRating::Clash => rb_red(),
                    AttemptRating::NeedsWork => rb_amber(),
                    AttemptRating::Landed => rb_green(),
                    AttemptRating::Unrated => rb_sec(),
                };
                (latest.summary.clone(), col)
            } else {
                ("Ready on Deck 1 and Deck 2.".into(), rb_sec())
            }
        }
    };
    let recording = recording_secs(s).is_some();

    row()
        .h(32.0)
        .px(12.0)
        .fill(rb_strip())
        .border_sides([1.0, 0.0, 1.0, 0.0], rb_line())
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .center_y()
                .gap(14.0)
                .child(
                    text(summary)
                        .font(TextStyle::new(11.5, 650.0).features("'tnum' 1"))
                        .color(rb_ink()),
                )
                .child(
                    text(note_text)
                        .font(TextStyle::new(11.5, 600.0).features("'tnum' 1"))
                        .color(note_color)
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(6.0)
                .child(clickable(
                    el().h(22.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(rb_ctrl())
                        .hover_fill(rb_hi())
                        .border(1.0, rb_line())
                        .child(
                            text("Ask Agent")
                                .font(TextStyle::new(11.0, 600.0))
                                .color(rb_sec()),
                        ),
                    "Ask Agent",
                    "coach-ask-agent",
                    |s| {
                        let latest = latest_attempt(s).or_else(|| learn::latest_attempt(s));
                        let prompt = if latest.is_some_and(|a| {
                            matches!(a.rating, AttemptRating::Clash | AttemptRating::NeedsWork)
                        }) {
                            "Review my last take and tell me what to fix on the next run"
                        } else if decks_context(s)[0].is_some() {
                            "Cue next for Deck 1"
                        } else {
                            "Help me set up a practice drill"
                        };
                        agent::open_with_prompt(s, prompt);
                    },
                ))
                .child(clickable(
                    el().h(22.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(rb_blue())
                        .child(
                            text("-8 Bars")
                                .font(TextStyle::new(11.0, 700.0).features("'tnum' 1"))
                                .color(Color::WHITE),
                        ),
                    "Rewind 8 bars",
                    "coach-rew8",
                    |s| {
                        ensure_engine(s).jump_bars(Deck::One, -8);
                        publish_live_state(s);
                    },
                ))
                .child(clickable(
                    el().h(22.0)
                        .px(9.0)
                        .center()
                        .radius(4.0)
                        .fill(if recording { rb_red() } else { rb_ctrl() })
                        .border(1.0, if recording { rb_red() } else { rb_hi() })
                        .child(
                            text(if recording { "Stop Take" } else { "Rec Take" })
                                .font(TextStyle::new(11.0, 650.0))
                                .color(Color::WHITE),
                        ),
                    if recording { "Stop Take" } else { "Rec Take" },
                    "coach-rec-take",
                    |s| {
                        if s.practise.active_attempt.is_some() {
                            stop_take(s);
                        } else {
                            start_take(s);
                        }
                    },
                ))
                .child(
                    row()
                        .h(22.0)
                        .padding(2.0)
                        .gap(2.0)
                        .radius(5.0)
                        .fill(rb_bg())
                        .border(1.0, rb_line())
                        .child(seg_pill(
                            "Performance",
                            s.practise.view_mode == ViewMode::Performance,
                            "view-perf",
                            |s| {
                                s.practise.view_mode = ViewMode::Performance;
                                publish_live_state(s);
                            },
                        ))
                        .child(seg_pill(
                            "Transition",
                            s.practise.view_mode == ViewMode::Transition,
                            "view-trans",
                            |s| {
                                s.practise.view_mode = ViewMode::Transition;
                                publish_live_state(s);
                            },
                        )),
                )
                .child(
                    row()
                        .h(22.0)
                        .padding(2.0)
                        .gap(2.0)
                        .radius(5.0)
                        .fill(rb_bg())
                        .border(1.0, rb_line())
                        .child(seg_pill(
                            "Drill",
                            s.practise.session_mode == SessionMode::Drill,
                            "mode-drill",
                            |s| {
                                s.practise.session_mode = SessionMode::Drill;
                                publish_live_state(s);
                            },
                        ))
                        .child(seg_pill(
                            "Run-Through",
                            s.practise.session_mode == SessionMode::RunThrough,
                            "mode-run",
                            |s| {
                                s.practise.session_mode = SessionMode::RunThrough;
                                publish_live_state(s);
                            },
                        )),
                ),
        )
}

fn seg_pill(label: &str, active: bool, key: &str, action: impl Fn(&mut State) + 'static) -> El {
    clickable(
        el().h(18.0)
            .px(8.0)
            .center()
            .radius(3.0)
            .fill(if active { rb_ctrl() } else { Color::TRANSPARENT })
            .child(
                text(label)
                    .font(TextStyle::new(10.5, 650.0))
                    .color(if active { rb_ink() } else { rb_dim() }),
            ),
        label,
        key,
        action,
    )
}

fn tree_item(
    name: &str,
    count: usize,
    active: bool,
    key: String,
    action: impl Fn(&mut State) + 'static,
) -> El {
    clickable(
        row()
            .px(8.0)
            .py(6.0)
            .radius(4.0)
            .justify_between()
            .center_y()
            .fill(if active { rb_ctrl() } else { Color::TRANSPARENT })
            .hover_fill(rb_ctrl())
            .child(
                text(name)
                    .font(TextStyle::new(12.0, if active { 650.0 } else { 500.0 }))
                    .color(if active { rb_ink() } else { rb_sec() })
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(
                text(count.to_string())
                    .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                    .color(rb_dim()),
            ),
        name,
        key,
        action,
    )
}

fn crate_browser(s: &State) -> El {
    let total_tracks = s.data.as_ref().map_or(0, |d| d.tracks.len());
    let playlists: Vec<(Id, String, usize)> = s
        .data
        .as_ref()
        .map(|d| {
            d.playlists
                .iter()
                .filter(|p| p.kind != PlaylistKind::Folder && p.count > 0)
                .map(|p| (p.id, p.name.clone(), p.count))
                .collect()
        })
        .unwrap_or_default();

    let mut tree = col()
        .padding(6.0)
        .gap(2.0)
        .child(tree_item(
            "Collection",
            total_tracks,
            s.practise.crate_tab == CrateTab::Collection,
            "crate-tree-collection".into(),
            |s| {
                s.practise.crate_tab = CrateTab::Collection;
                s.practise.selected_row = 0;
            },
        ))
        .child(tree_item(
            "Headphone cues",
            s.practise.headphone_cues.len(),
            s.practise.crate_tab == CrateTab::HeadphoneCues,
            "crate-tree-cues".into(),
            |s| {
                s.practise.crate_tab = CrateTab::HeadphoneCues;
                s.practise.selected_row = 0;
            },
        ))
        .child(tree_item(
            "Your takes",
            s.practise.attempts.len(),
            s.practise.crate_tab == CrateTab::YourTakes,
            "crate-tree-takes".into(),
            |s| {
                s.practise.crate_tab = CrateTab::YourTakes;
                s.practise.selected_row = 0;
            },
        ));
    for (pid, name, count) in &playlists {
        let pid = *pid;
        tree = tree.child(tree_item(
            name,
            *count,
            s.practise.crate_tab == CrateTab::Playlist(pid),
            format!("crate-tree-pl-{pid}"),
            move |s| {
                s.practise.crate_tab = CrateTab::Playlist(pid);
                s.practise.selected_row = 0;
            },
        ));
    }

    let left_pane = col()
        .w(184.0)
        .min_h(0.0)
        .fill(rb_bg())
        .scroll(ScrollSpec::default())
        .child(tree);

    let mut tab_bar = row()
        .h(30.0)
        .fill(srgb_color(0x14, 0x14, 0x18))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line());
    let add_tab = |bar: El, label: &str, active: bool, key: String, action: Box<dyn Fn(&mut State)>| {
        bar.child(clickable(
            row()
                .h(30.0)
                .px(14.0)
                .center_y()
                .fill(if active { rb_ctrl() } else { Color::TRANSPARENT })
                .border_sides([0.0, 1.0, 0.0, 0.0], rb_line())
                .child(
                    text(label)
                        .font(TextStyle::new(11.5, 600.0))
                        .color(if active { rb_ink() } else { rb_dim() }),
                ),
            label,
            key,
            move |s| action(s),
        ))
    };

    if playlists.is_empty() {
        tab_bar = add_tab(
            tab_bar,
            "Collection",
            s.practise.crate_tab == CrateTab::Collection,
            "crate-tab-col".into(),
            Box::new(|s| {
                s.practise.crate_tab = CrateTab::Collection;
                s.practise.selected_row = 0;
            }),
        );
    } else {
        for (pid, name, _) in playlists.iter().take(3) {
            let pid = *pid;
            tab_bar = add_tab(
                tab_bar,
                name,
                s.practise.crate_tab == CrateTab::Playlist(pid),
                format!("crate-tab-pl-{pid}"),
                Box::new(move |s| {
                    s.practise.crate_tab = CrateTab::Playlist(pid);
                    s.practise.selected_row = 0;
                }),
            );
        }
    }
    tab_bar = add_tab(
        tab_bar,
        "Headphone cues",
        s.practise.crate_tab == CrateTab::HeadphoneCues,
        "crate-tab-cues".into(),
        Box::new(|s| {
            s.practise.crate_tab = CrateTab::HeadphoneCues;
            s.practise.selected_row = 0;
        }),
    );
    tab_bar = add_tab(
        tab_bar,
        "Your takes",
        s.practise.crate_tab == CrateTab::YourTakes,
        "crate-tab-takes".into(),
        Box::new(|s| {
            s.practise.crate_tab = CrateTab::YourTakes;
            s.practise.selected_row = 0;
        }),
    );

    let right_body = if s.practise.crate_tab == CrateTab::YourTakes {
        takes_table(s)
    } else {
        track_table(s)
    };

    let right_pane = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(rb_bg())
        .child(tab_bar)
        .child(right_body);

    row()
        .grow(1.0)
        .min_h(0.0)
        .gap(1.0)
        .fill(rb_gap())
        .child(left_pane)
        .child(right_pane)
}

fn takes_table(s: &State) -> El {
    let header = row()
        .h(28.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(srgb_color(0x15, 0x15, 0x19))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(text("Pair").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.3).min_w(0.0))
        .child(text("Mode").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(86.0))
        .child(text("Note").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.8).min_w(0.0))
        .child(text("Actions").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(164.0));

    let mut rows = col().min_h(0.0);
    if s.practise.attempts.is_empty() {
        rows = rows.child(
            row()
                .px(12.0)
                .py(20.0)
                .child(
                    text("No takes yet. Hit Rec Take to record a transition.")
                        .font(TextStyle::new(12.0, 500.0))
                        .color(rb_dim()),
                ),
        );
    } else {
        for attempt in &s.practise.attempts {
            let from_name = track_meta(s, attempt.from_track_id).0;
            let to_name = track_meta(s, attempt.to_track_id).0;
            let pair = if attempt.to_track_id.is_some() {
                format!("{from_name} to {to_name}")
            } else {
                from_name
            };
            let mode = match attempt.mode {
                AttemptMode::Drill => "Drill",
                AttemptMode::RunThrough => "Run-Through",
                AttemptMode::Free => "Free",
            };
            let note_color = match attempt.rating {
                AttemptRating::Clash => rb_red(),
                AttemptRating::NeedsWork => rb_amber(),
                AttemptRating::Landed => rb_green(),
                AttemptRating::Unrated => rb_sec(),
            };
            let note = if attempt.summary.is_empty() {
                match attempt.rating {
                    AttemptRating::Landed => "Landed".into(),
                    AttemptRating::NeedsWork => "Needs work".into(),
                    AttemptRating::Clash => "Clash".into(),
                    AttemptRating::Unrated => "Recorded".into(),
                }
            } else {
                attempt.summary.clone()
            };
            let attempt_id = attempt.id;
            let from_id = attempt.from_track_id;
            let to_id = attempt.to_track_id;
            rows = rows.child(
                row()
                    .h(34.0)
                    .px(12.0)
                    .gap(12.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                    .child(
                        text(pair)
                            .font(TextStyle::new(12.0, 600.0))
                            .color(rb_ink())
                            .truncate()
                            .grow(1.3)
                            .min_w(0.0),
                    )
                    .child(
                        text(mode)
                            .font(TextStyle::new(11.5, 500.0))
                            .color(rb_sec())
                            .w(86.0),
                    )
                    .child(
                        text(note)
                            .font(TextStyle::new(11.5, 600.0))
                            .color(note_color)
                            .truncate()
                            .grow(1.8)
                            .min_w(0.0),
                    )
                    .child(
                        row()
                            .w(164.0)
                            .gap(6.0)
                            .justify_end()
                            .child(clickable(
                                el().h(22.0)
                                    .px(8.0)
                                    .center()
                                    .radius(3.0)
                                    .fill(rb_ctrl())
                                    .border(1.0, rb_hi())
                                    .child(
                                        text("Open in Learn")
                                            .font(TextStyle::new(10.5, 600.0))
                                            .color(rb_ink()),
                                    ),
                                "Open take in Learn",
                                format!("take-learn-{attempt_id}"),
                                move |s| learn::open_take(s, attempt_id),
                            ))
                            .child(clickable(
                                el().h(22.0)
                                    .px(8.0)
                                    .center()
                                    .radius(3.0)
                                    .fill(rb_blue())
                                    .child(
                                        text("Retry")
                                            .font(TextStyle::new(10.5, 700.0))
                                            .color(Color::WHITE),
                                    ),
                                "Retry take",
                                format!("take-retry-{attempt_id}"),
                                move |s| {
                                    if let Some(d1) = from_id {
                                        open_pair_on_flx4(s, d1, to_id, None, s.practise.active_bars);
                                    }
                                },
                            )),
                    ),
            );
        }
    }

    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(col().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(rows))
}

fn track_table(s: &State) -> El {
    let header = row()
        .h(26.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(srgb_color(0x15, 0x15, 0x19))
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(text("Deck").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(36.0))
        .child(text("Preview").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(132.0))
        .child(text("Artist").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.0).min_w(0.0))
        .child(text("Track Title").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.4).min_w(0.0))
        .child(text("BPM").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(54.0))
        .child(text("Key").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(42.0))
        .child(text("Load").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(56.0));

    let ids = Arc::new(crate_track_ids(s));
    let count = ids.len();
    let body = if count == 0 {
        let msg = if s.practise.crate_tab == CrateTab::HeadphoneCues {
            "No headphone cues yet. Click CUE on any track to queue it."
        } else {
            "No tracks in this crate."
        };
        col()
            .grow(1.0)
            .min_h(0.0)
            .px(12.0)
            .py(18.0)
            .child(text(msg).font(TextStyle::new(12.0, 500.0)).color(rb_dim()))
    } else {
        let ids_for_row = Arc::clone(&ids);
        col()
            .key("practise-crate-scroll")
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(
                col()
                    .key("practise-crate-rows")
                    .growth(GrowthSpec::default())
                    .virtual_overscan(0.5, 0.25)
                    .virtual_rows(
                        count,
                        31.0,
                        move |_: &State, i| format!("crate-row-{i}").into(),
                        move |s: &State, i| {
                            let id = ids_for_row[i];
                            let (title, artist, bpm, key, _) = track_meta(s, Some(id));
                            let on_d1 = s.practise.deck_tracks[0] == Some(id);
                            let on_d2 = s.practise.deck_tracks[1] == Some(id);
                            let loaded = on_d1 || on_d2;
                            let selected = s.practise.selected_row == i;
                            let is_cued = s.practise.headphone_cues.contains(&id);
                            let deck_label = if on_d1 {
                                "1"
                            } else if on_d2 {
                                "2"
                            } else {
                                "CUE"
                            };
                            let text_col = if loaded { rb_green() } else { rb_ink() };
                            let deck_col = if loaded {
                                rb_green()
                            } else if is_cued {
                                rb_blue()
                            } else {
                                rb_dim()
                            };
                            let bpm_str = bpm.map_or_else(|| "—".into(), |b| format!("{b:.2}"));
                            let key_str = keys::parse(key.as_deref())
                                .map_or_else(|| key.unwrap_or_else(|| "—".into()), |k| k.label());
                            let wave = s.overviews.get(&id).cloned();

                            row()
                                .h(31.0)
                                .px(12.0)
                                .gap(12.0)
                                .center_y()
                                .fill(if selected { rb_sel() } else { Color::TRANSPARENT })
                                .hover_fill(if selected { rb_sel() } else { rb_ctrl().alpha(0.55) })
                                .border_sides([0.0, 0.0, 1.0, 0.0], Color::WHITE.alpha(0.04))
                                .on_press(move |s: &mut State| s.practise.selected_row = i)
                                .child(clickable(
                                    text(deck_label)
                                        .font(TextStyle::new(11.5, 700.0).features("'tnum' 1"))
                                        .color(deck_col)
                                        .w(36.0),
                                    format!("Cue {title}"),
                                    format!("crate-cue-{id}"),
                                    move |s| {
                                        if let Some(pos) =
                                            s.practise.headphone_cues.iter().position(|x| *x == id)
                                        {
                                            s.practise.headphone_cues.remove(pos);
                                        } else {
                                            s.practise.headphone_cues.push(id);
                                        }
                                        s.player.play_or_toggle(id, s.backend.as_deref());
                                    },
                                ))
                                .child(mini_wave(wave))
                                .child(
                                    text(artist)
                                        .font(TextStyle::new(12.0, 500.0))
                                        .color(text_col)
                                        .truncate()
                                        .grow(1.0)
                                        .min_w(0.0),
                                )
                                .child(
                                    text(title)
                                        .font(TextStyle::new(12.0, 600.0))
                                        .color(text_col)
                                        .truncate()
                                        .grow(1.4)
                                        .min_w(0.0),
                                )
                                .child(
                                    text(bpm_str)
                                        .font(TextStyle::new(11.5, 500.0).features("'tnum' 1"))
                                        .color(text_col)
                                        .w(54.0),
                                )
                                .child(
                                    text(key_str)
                                        .font(TextStyle::new(11.5, 600.0))
                                        .color(text_col)
                                        .w(42.0),
                                )
                                .child(
                                    row()
                                        .w(56.0)
                                        .gap(4.0)
                                        .child(clickable(
                                            el().size(24.0, 20.0)
                                                .center()
                                                .radius(3.0)
                                                .fill(rb_ctrl())
                                                .border(
                                                    1.0,
                                                    if on_d1 { rb_blue() } else { rb_line() },
                                                )
                                                .child(
                                                    text("1")
                                                        .font(TextStyle::new(10.0, 700.0))
                                                        .color(if on_d1 {
                                                            rb_blue()
                                                        } else {
                                                            rb_sec()
                                                        }),
                                                ),
                                            "Load Deck 1",
                                            format!("crate-load1-{id}"),
                                            move |s| load_deck(s, Deck::One, id, None),
                                        ))
                                        .child(clickable(
                                            el().size(24.0, 20.0)
                                                .center()
                                                .radius(3.0)
                                                .fill(rb_ctrl())
                                                .border(
                                                    1.0,
                                                    if on_d2 { rb_blue() } else { rb_line() },
                                                )
                                                .child(
                                                    text("2")
                                                        .font(TextStyle::new(10.0, 700.0))
                                                        .color(if on_d2 {
                                                            rb_blue()
                                                        } else {
                                                            rb_sec()
                                                        }),
                                                ),
                                            "Load Deck 2",
                                            format!("crate-load2-{id}"),
                                            move |s| load_deck(s, Deck::Two, id, None),
                                        )),
                                )
                        },
                    ),
            )
    };

    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(body)
}

pub(crate) fn view(s: &State, _: &Kit) -> El {
    let snap = current_snapshot(s);
    let wave_h = if s.practise.view_mode == ViewMode::Transition {
        88.0
    } else {
        64.0
    };
    let d1_id = snap.decks[0].track_id.or(s.practise.deck_tracks[0]);
    let d2_id = snap.decks[1].track_id.or(s.practise.deck_tracks[1]);
    let d1_analysis = d1_id.and_then(|id| s.practise.deck_analyses.get(&id).cloned());
    let d2_analysis = d2_id.and_then(|id| s.practise.deck_analyses.get(&id).cloned());
    let d1_ov = d1_id.and_then(|id| s.overviews.get(&id).cloned());
    let d2_ov = d2_id.and_then(|id| s.overviews.get(&id).cloned());
    let (_, _, d1_fbpm, _, d1_fdur) = track_meta(s, d1_id);
    let (_, _, d2_fbpm, _, d2_fdur) = track_meta(s, d2_id);
    let d1_bpm = d1_fbpm.unwrap_or(snap.decks[0].bpm);
    let d2_bpm = d2_fbpm.unwrap_or(snap.decks[1].bpm);
    let d1_dur = snap.decks[0].duration_sec.max(d1_fdur);
    let d2_dur = snap.decks[1].duration_sec.max(d2_fdur);

    let d1_curve = (s.practise.view_mode == ViewMode::Transition).then(|| {
        let low = snap.decks[0].eq[0].clamp(0.08, 0.92);
        (
            vec![
                [0.0, 0.88],
                [0.36, 0.88],
                [0.54, low.max(0.42)],
                [0.60, 0.08],
                [1.0, 0.08],
            ],
            rb_red(),
        )
    });
    let d1_target = (s.practise.view_mode == ViewMode::Transition).then(|| {
        vec![[0.0, 0.88], [0.32, 0.88], [0.36, 0.08], [1.0, 0.08]]
    });
    let d2_curve = (s.practise.view_mode == ViewMode::Transition).then(|| {
        let low = snap.decks[1].eq[0].clamp(0.12, 0.92);
        (
            vec![[0.50, 0.12], [0.68, low.max(0.60)], [1.0, 0.86]],
            rb_blue(),
        )
    });

    let bars1 = bars_countdown(snap.decks[0].position_sec, d1_dur, d1_bpm, d1_analysis.as_deref());
    let bars2 = bars_countdown(snap.decks[1].position_sec, d2_dur, d2_bpm, d2_analysis.as_deref());

    let lane_w = s.practise.wave_width;
    let lane1 = el()
        .w_full()
        .h(wave_h)
        .on_layout(|s: &mut State, rect| {
            if rect[2] > 100.0 {
                s.practise.wave_width = rect[2];
            }
        })
        .child(zoomed_wave_lane(
            d1_analysis,
            d1_ov,
            snap.decks[0].position_sec,
            d1_dur,
            d1_bpm,
            wave_h,
            lane_w,
            d1_curve,
            d1_target,
        ))
        .child(
            row()
                .absolute(0.0, 4.0)
                .w_full()
                .justify_center()
                .child(
                    el().w(140.0)
                        .pr(72.0)
                        .child(
                            text(bars1)
                                .font(TextStyle::new(12.0, 700.0).features("'tnum' 1"))
                                .color(rb_blue()),
                        ),
                ),
        );

    let lane2 = el()
        .w_full()
        .h(wave_h)
        .border_sides([1.0, 0.0, 0.0, 0.0], Color::WHITE.alpha(0.08))
        .child(zoomed_wave_lane(
            d2_analysis,
            d2_ov,
            snap.decks[1].position_sec,
            d2_dur,
            d2_bpm,
            wave_h,
            lane_w,
            d2_curve,
            None,
        ))
        .child(
            row()
                .absolute(0.0, 4.0)
                .w_full()
                .justify_center()
                .child(
                    el().w(140.0)
                        .pr(72.0)
                        .child(
                            text(bars2)
                                .font(TextStyle::new(12.0, 700.0).features("'tnum' 1"))
                                .color(rb_red()),
                        ),
                ),
        );

    let wave_well = col()
        .w_full()
        .fill(rb_black())
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(lane1)
        .child(lane2);

    let decks = row()
        .w_full()
        .gap(2.0)
        .fill(rb_gap())
        .border_sides([0.0, 0.0, 2.0, 0.0], rb_gap())
        .child(deck_panel(s, Deck::One, &snap.decks[0]))
        .child(deck_panel(s, Deck::Two, &snap.decks[1]));

    col()
        .key("practice-view")
        .grow(1.0)
        .min_h(0.0)
        .fill(rb_black())
        .child(wave_well)
        .child(decks)
        .child(coach_strip(s))
        .child(crate_browser(s))
}
