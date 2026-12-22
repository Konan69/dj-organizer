pub(crate) mod sequence;

use std::collections::{HashMap, HashSet, VecDeque};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use actions::{LiveStateReader, UiCommand};
use audio::live::{LiveDeckEngine, LiveDeckSnapshot, LiveEngineSnapshot, LiveTrackLoad};
use backend::analysis::Analysis;
use backend::loudness_gain::AutoGain;
use backend::practice::{
    Attempt, AttemptEvent, AttemptMode, AttemptRating, NewAttempt, NewAttemptEvent,
};
use backend::{Id, PlaylistKind};
use midi::{Deck, EqBand, Flx4Bridge, Flx4Event, Flx4Status};
use rune::{
    Align, Color, El, GrowthSpec, ScrollSpec, Shape, TextEdit, TextStyle, Tx, canvas_with, col, el,
    row, text,
};
use rune_kit::{Kit, TextInput};
use serde_json::{Value, json};

use crate::agent::{self, DeckContext};
use crate::kit::{cover, icon, key_badge};
use crate::views::{learn, perform, set};
use crate::{State, Tab, clickable, keys, switch_tab};

const PLAYHEAD_TICK: Duration = Duration::from_millis(33);
const LIVE_PUBLISH_INTERVAL: Duration = Duration::from_millis(120);
const RECENT_CONTROLS: usize = 64;
const CONTROL_MERGE_MS: u64 = 500;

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
    crate::BG
}

pub(crate) fn rb_panel() -> Color {
    crate::SURFACE
}

pub(crate) fn rb_hdr() -> Color {
    crate::RAISED
}

pub(crate) fn rb_well() -> Color {
    srgb_color(0x0c, 0x0c, 0x0f)
}

pub(crate) fn rb_ctrl() -> Color {
    crate::CONTROL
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
    crate::MUTED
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
        "intro" | "in" => (srgb_color(0x3b, 0x9b, 0xe8), dark),
        "verse" | "verse1" | "verse2" | "v1" | "v2" => (srgb_color(0x3b, 0x7b, 0xe8), light),
        "pre-chorus" | "prechorus" => (srgb_color(0xc8, 0x6b, 0xe8), light),
        "up" | "build" | "buildup" => (srgb_color(0xf2, 0xa2, 0x38), dark),
        "chorus" | "drop" => (srgb_color(0xff, 0x4b, 0x5c), light),
        "post-chorus" | "postchorus" => (srgb_color(0xe8, 0x6a, 0x42), dark),
        "groove" => (srgb_color(0x2c, 0xc7, 0x7a), dark),
        "bridge" | "breakdown" | "down" => (srgb_color(0x9b, 0x59, 0xe8), light),
        "break" => (srgb_color(0xd6, 0xc8, 0x3a), dark),
        "instrumental" | "inst" => (srgb_color(0x28, 0xb8, 0xc2), dark),
        "outro" | "out" => (srgb_color(0x5a, 0x64, 0x75), light),
        "trim" => (srgb_color(0x38, 0x3c, 0x48), light),
        _ => (srgb_color(0x3b, 0x7b, 0xe8), light),
    }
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
    directory: std::path::PathBuf,
    started_at: i64,
    from_track: Option<Id>,
    to_track: Option<Id>,
    set_id: Option<String>,
    mode: AttemptMode,
    bpm: f64,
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
    projector: Option<std::process::Child>,
    engine: Option<LiveDeckEngine>,
    flx4: Flx4Bridge,
    flx4_status: Flx4Status,
    show_controls: bool,
    restart: Option<[(f64, bool); 2]>,
    session_mode: SessionMode,
    crate_tab: CrateTab,
    crate_search: TextEdit,
    wave_bars: f64,
    spectra: [Option<Arc<Vec<[f32; 3]>>>; 2],
    selected_row: usize,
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
    live_coach: Option<(String, AttemptRating)>,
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
            crate_tab: CrateTab::Collection,
            crate_search: TextEdit::default(),
            wave_bars: 2.0,
            spectra: [None, None],
            selected_row: 0,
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
            live_coach: None,
            recent_controls: VecDeque::new(),
            last_live_publish: None,
            auto_loaded: false,
        }
    }
}

fn build_live_json(
    snapshot: &LiveEngineSnapshot,
    flx4: &Flx4Status,
    deck_tracks: [Option<Id>; 2],
    session_mode: SessionMode,
    recording: bool,
    recorded_secs: f64,
    recent_controls: &VecDeque<Value>,
) -> Value {
    json!({
        "available": true,
        "now_unix_ms": unix_ms(),
        "recent_controls": recent_controls,
        "captured_at": SystemTime::now(),
        "flx4": flx4,
        "view_mode": "performance",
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
        "bpm": (d.bpm > 0.0).then_some(d.bpm),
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
        "eq_kills": d.eq_kills,
        "stems_ready": d.stems_ready,
        "stem_gains": d.stem_gains,
        "stem_mutes": d.stem_mutes,
        "key_shift_semitones": d.key_shift_semitones,
        "hot_cues": d.hot_cues,
    })
}

pub(crate) fn live_state_reader(s: &State) -> Arc<dyn LiveStateReader> {
    Arc::new(SharedLiveState(Arc::clone(&s.practise.live_state_shared)))
}

pub(crate) fn flx4_connected(s: &State) -> bool {
    s.practise.flx4_status.connected
}

pub(crate) fn recording_secs(s: &State) -> Option<f64> {
    s.practise
        .engine
        .as_ref()
        .map(LiveDeckEngine::snapshot)
        .filter(|snap| snap.recording)
        .map(|snap| snap.recorded_secs)
}

fn ensure_engine(s: &mut State) -> &mut LiveDeckEngine {
    s.practise.engine.get_or_insert_with(LiveDeckEngine::new)
}

pub(crate) fn beat_fx(s: &State) -> Option<f32> {
    s.practise.engine.as_ref()?.beat_fx()
}

pub(crate) fn current_snapshot(s: &State) -> LiveEngineSnapshot {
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
        s.practise.session_mode,
        rec_secs.is_some(),
        rec_secs.unwrap_or(0.0),
        &s.practise.recent_controls,
    );
    *s.practise.live_state_shared.lock().unwrap() = value;
    s.practise.last_live_publish = (snap.decks.iter().any(|deck| deck.playing)
        || snap.recording || s.practise.active_attempt.is_some()).then(Instant::now);
}

pub(crate) fn deck_tab(s: &State) -> Tab {
    match s.practise.session_mode {
        SessionMode::Drill => Tab::Practise,
        SessionMode::RunThrough => Tab::Perform,
    }
}

pub(crate) fn on_open(s: &mut State) {
    if s.tab == Tab::Perform {
        learn::challenge::end(s);
        s.practise.run = None;
        s.practise.review_take = None;
    }
    s.practise.session_mode = if s.tab == Tab::Perform {
        SessionMode::RunThrough
    } else {
        SessionMode::Drill
    };
    set::ensure_loaded(s);
    connect_controller(s);
    ensure_engine(s);
    refresh_attempts(s);
    auto_load_initial_pair(s);
    publish_live_state(s);
}

pub(crate) fn connect_controller(s: &mut State) {
    if !s.practise.flx4_status.connected {
        if let Ok(status) = s.practise.flx4.connect_auto() {
            s.practise.flx4_status = status;
        }
    }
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
                s.practise.attempts = attempts.into_iter().filter(|a| a.ended_at.is_some()).collect();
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
                for deck in [Deck::One, Deck::Two] {
                    if s.practise.deck_tracks[deck.index()] == Some(track_id) {
                        apply_deck_analysis(s, deck, track_id);
                    }
                }
                publish_live_state(s);
            }
        },
    );
}

fn apply_deck_analysis(s: &mut State, deck: Deck, id: Id) {
    let Some(a) = s.practise.deck_analyses.get(&id).cloned() else { return };
    let bpm = s.facts.get(&id).and_then(|f| f.bpm).or_else(|| a.beats.first().map(|beat| beat.bpm));
    ensure_engine(s).apply_analysis(deck, bpm, &a.cues);
    for (index, cue) in current_snapshot(s).decks[deck.index()].hot_cues.into_iter().enumerate() {
        s.practise.flx4.send_led(midi::Flx4Led::Pad {
            deck, mode: midi::PadMode::HotCue, index: index as u8, on: cue.is_some(),
        });
    }
}

fn load_deck(s: &mut State, deck: Deck, track_id: Id, cue_sec: Option<f64>) -> bool {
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
    let Some(path) = audio_path else {
        s.notice = Some(format!("Deck {} couldn't load this track. Locate the audio file in Library.", deck.number()));
        return false;
    };
    let load = LiveTrackLoad { track_id, path, bpm, duration_sec: duration, cue_sec: cue, gain_linear };
    if let Err(err) = ensure_engine(s).load_deck(deck, load) {
        s.notice = Some(format!("Could not load deck {}: {err}", deck.number()));
        return false;
    }
    s.player.pause();
    learn::challenge::end(s);
    s.practise.restart = None;
    s.practise.run = None;
    s.practise.review_take = None;
    s.practise.deck_tracks[deck.index()] = Some(track_id);
    s.practise.stems_loading[deck.index()] = false;
    let i = deck.index();
    let pcm = ensure_engine(s).deck_pcm(deck);
    if s.practise.deck_tracks[1-i] == Some(track_id) {
        s.practise.spectra[i] = s.practise.spectra[1-i].clone();
    } else {
        s.practise.spectra[i] = None;
        s.request(move |_| {
            let mut eq = audio::eq::Isolator::new(audio::DEFAULT_SAMPLE_RATE);
            let mut envelope = [0.0f32; 3];
            let bands: Vec<_> = pcm.chunks(audio::DEFAULT_SAMPLE_RATE as usize / 1000).map(|block| {
                let mut energy = [0.0f32; 3];
                for &sample in block {
                    for (bin, [l,r]) in energy.iter_mut().zip(eq.split(sample)) {
                        *bin += l*l+r*r;
                    }
                }
                for j in 0..3 {
                    let rms = (energy[j] / (2*block.len()) as f32).sqrt();
                    envelope[j] = rms.max(envelope[j] * [0.88,0.76,0.56][j]);
                }
                envelope
            }).collect();
            Ok(Arc::new(bands))
        }, move |s, result| {
            if let Ok(bands) = result {
                for (id, spectrum) in s.practise.deck_tracks.iter().zip(&mut s.practise.spectra) {
                    if *id == Some(track_id) { *spectrum = Some(bands.clone()); }
                }
            }
        });
    }
    s.practise.live_coach = None;
    ensure_analysis(s, track_id);
    apply_deck_analysis(s, deck, track_id);
    publish_live_state(s);
    true
}

pub(crate) fn open_pair_on_flx4(
    s: &mut State,
    deck1: Id,
    deck2: Option<Id>,
    preset: Option<String>,
    bars: u8,
    cues: [Option<f64>; 2],
) -> bool {
    s.practise.auto_loaded = true;
    switch_tab(s, Tab::Practise);
    s.practise.active_preset = preset.unwrap_or_default();
    s.practise.active_bars = bars.clamp(1, 64);
    if !load_deck(s, Deck::One, deck1, cues[0]) { return false; }
    if let Some(deck2) = deck2 {
        if !load_deck(s, Deck::Two, deck2, cues[1]) { return false; }
        if cues.iter().any(Option::is_some) {
            s.practise.restart = Some(current_snapshot(s).decks.map(|d| (d.position_sec, false)));
        }
    }
    publish_live_state(s);
    true
}

pub(crate) fn load_and_open(s: &mut State, deck: Deck, track: Id, cue_sec: Option<f64>) {
    s.practise.auto_loaded = true;
    switch_tab(s, Tab::Practise);
    load_deck(s, deck, track, cue_sec);
}

pub(crate) fn apply_command(s: &mut State, cmd: UiCommand) {
    match cmd {
        UiCommand::RecordAttempt { recording } => {
            if recording { start_take(s); } else { stop_take(s); }
        }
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
            trim,
            cfx,
            fader,
            echo,
            echo_level,
            key_lock,
            key_shift,
            separate_stems,
            stem_mutes,
            stem_gains,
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
                if let Some(trim) = trim {
                    ensure_engine(s).set_trim(deck, trim);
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
                if let Some(level) = echo_level {
                    ensure_engine(s).set_echo_level(deck, level);
                }
                if let Some(lock) = key_lock {
                    ensure_engine(s).set_key_lock(deck, lock);
                }
                if let Some(shift) = key_shift {
                    ensure_engine(s).set_key_shift(deck, shift);
                }
                if separate_stems == Some(true)
                    && let Some(tid) = cur.track_id
                {
                    request_deck_stems(s, deck, tid);
                }
                if let Some(mutes) = stem_mutes {
                    let engine = ensure_engine(s);
                    for (idx, muted) in mutes.into_iter().enumerate() {
                        if engine.snapshot().decks[deck.index()].stem_mutes[idx] != muted {
                            engine.toggle_stem_mute(deck, idx);
                        }
                    }
                }
                if let Some(gains) = stem_gains {
                    let engine = ensure_engine(s);
                    for (idx, gain) in gains.into_iter().enumerate() {
                        engine.set_stem_gain(deck, idx, gain);
                    }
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
            open_pair_on_flx4(s, from_track, Some(to_track), preset, bars, [None; 2]);
            if matches!(mode.as_str(), "run_through" | "run-through") {
                switch_tab(s, Tab::Perform);
            }
        }
        _ => {}
    }
}

pub(crate) fn open_playlist(s: &mut State, id: Id) {
    s.player.pause();
    learn::challenge::end(s);
    s.practise.auto_loaded = true;
    s.practise.crate_tab = CrateTab::Playlist(id);
    s.practise.crate_search = TextEdit::default();
    s.practise.selected_row = 0;
    switch_tab(s, Tab::Practise);
}

fn crate_track_ids(s: &State) -> Vec<Id> {
    let Some(data) = &s.data else {
        return Vec::new();
    };
    if deck_tab(s) == Tab::Perform {
        if let Some(draft) = set::draft(s).filter(|d| !d.track_ids.is_empty()) {
            return draft.track_ids.clone();
        }
        return data.tracks.iter().map(|t| t.id).collect();
    }
    let query = s.practise.crate_search.text.trim().to_lowercase();
    let matches = |t: &backend::Track| query.is_empty() || t.name().to_lowercase().contains(&query)
        || t.artist.as_ref().is_some_and(|a| a.to_lowercase().contains(&query));
    match &s.practise.crate_tab {
        CrateTab::YourTakes => Vec::new(),
        CrateTab::HeadphoneCues => s.practise.headphone_cues.iter().copied()
            .filter(|id| data.tracks.iter().any(|t| t.id == *id && matches(t))).collect(),
        CrateTab::Playlist(pid) => {
            let visible: HashSet<_> = data.tracks.iter()
                .filter(|t| t.playlists.contains(pid) && matches(t)).map(|t| t.id).collect();
            data.playlists.iter().find(|p| p.id == *pid).into_iter()
                .flat_map(|p| p.track_ids.iter().copied()).filter(|id| visible.contains(id)).collect()
        }
        CrateTab::Collection => data.tracks.iter().filter(|t| matches(t)).map(|t| t.id).collect(),
    }
}

fn record_manual_event(s: &mut State, deck: Deck, kind: &str, value: f64) {
    let elapsed = recording_secs(s).unwrap_or_default();
    let Some(active) = &mut s.practise.active_attempt else {
        return;
    };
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
    let elapsed = recording_secs(s).unwrap_or_default();
    let Some(active) = &mut s.practise.active_attempt else {
        return;
    };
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
    let elapsed = snap.recorded_secs;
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
        Flx4Event::PlayPause { deck, pressed: true } | Flx4Event::Pad { deck, mode: midi::PadMode::HotCue, pressed: true, .. } => {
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
            push(&mut active.events, deck.number(), "eq_low", if snap.decks[deck.index()].eq_kills[0] { 0.0 } else { f64::from(value) });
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
    let Some(backend) = &s.backend else {
        s.notice = Some("Open your library to record takes.".into());
        return;
    };
    let directory = backend.data_dir().join("takes");
    if s.notice.as_deref().is_some_and(|message| message.starts_with("Take wasn't saved.")) {
        s.notice = None;
    }
    s.practise.live_coach = None;
    let bpm = snap.decks[0].bpm;
    let from_track = s.practise.deck_tracks[0];
    let to_track = s.practise.deck_tracks[1];
    let mode = s.practise.session_mode.attempt_mode();
    let mut initial_events = Vec::new();
    let set_id = if let Some(run) = s.practise.run.as_ref().filter(|_| mode == AttemptMode::Drill) {
        initial_events.push(run.event());
        s.practise.review_take = None;
        Some(run.set_id.clone())
    } else {
        set::draft(s).map(|d| d.set_id.clone())
    };
    for (idx, deck) in [Deck::One, Deck::Two].into_iter().enumerate() {
        let d = snap.decks[idx];
        initial_events.push(NewAttemptEvent {
            time_sec: 0.0,
            bar: Some(1.0),
            deck: deck.number(),
            kind: "position".into(),
            value: d.position_sec,
            extra: None,
        });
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
            value: if d.eq_kills[0] { 0.0 } else { f64::from(d.eq[0]) },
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
        directory,
        started_at: SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64,
        from_track,
        to_track,
        set_id,
        mode,
        bpm,
        events: initial_events,
        last_sample: now,
    });
    publish_live_state(s);
}

fn stop_take(s: &mut State) {
    let Some(mut active) = s.practise.active_attempt.take() else {
        return;
    };
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    let path = active.directory.join(format!("take-{ts}.wav"));
    let elapsed = match ensure_engine(s).stop_capture_to_wav(&path) {
        Ok(seconds) => seconds,
        Err(err) => {
            s.notice = Some(format!("Take wasn't saved. {err}"));
            publish_live_state(s);
            return;
        }
    };
    let bars = elapsed * active.bpm / 240.0;
    active.events.push(NewAttemptEvent {
        time_sec: elapsed,
        bar: Some(1.0 + bars),
        deck: 0,
        kind: "end".into(),
        value: 0.0,
        extra: None,
    });
    let eval_events: Vec<AttemptEvent> = active
        .events
        .iter()
        .enumerate()
        .map(|(i, e)| AttemptEvent {
            id: i as i64,
            attempt_id: 0,
            time_sec: e.time_sec,
            bar: e.bar,
            deck: e.deck,
            kind: e.kind.clone(),
            value: e.value,
            extra: e.extra.clone(),
        })
        .collect();
    let diagnostics = analyze::analyze_attempt_events(&eval_events, active.bpm, bars.floor() as u8);
    let studio_take = active.events.iter().any(|e| e.kind == "studio_run");
    let events = active.events;
    let take = NewAttempt {
        started_at: Some(active.started_at),
        set_id: active.set_id,
        from_track_id: active.from_track,
        to_track_id: active.to_track,
        mode: active.mode,
        notes: String::new(),
    };
    s.request(
        move |backend| {
            let id = backend.create_attempt(&take)?.id;
            backend.record_attempt_events(id, &events)?;
            backend.finish_attempt(id, Some(&path.to_string_lossy()), &diagnostics)
        },
        move |s, result| {
            match result {
                Ok(saved) => {
                    learn::challenge::saved_take(s, &saved);
                    if studio_take && s.practise.active_attempt.is_none()
                        && s.practise.run.as_ref().map(|r| &r.set_id) == saved.set_id.as_ref()
                        && s.practise.deck_tracks == [saved.from_track_id, saved.to_track_id]
                    {
                        s.practise.review_take = Some(saved.id);
                    }
                    s.practise.live_coach = Some(("Take saved in Learn".into(), AttemptRating::Unrated));
                    refresh_attempts(s);
                    learn::refresh_attempts(s);
                }
                Err(err) => s.notice = Some(err),
            }
        },
    );
    publish_live_state(s);
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn note_recent_control(s: &mut State, event: Flx4Event, snap: &LiveEngineSnapshot) {
    let now = unix_ms();
    let control = serde_json::to_value(event).unwrap_or_default();
    let same_control = |a: &Value, b: &Value| {
        a.as_object().zip(b.as_object()).is_some_and(|(a, b)| {
            a.len() == b.len() && a.iter().all(|(k, v)| matches!(k.as_str(), "value" | "delta") || b.get(k) == Some(v))
        })
    };
    let decks: Vec<Value> = snap.decks.iter().zip(s.practise.deck_tracks).enumerate().map(|(i, (d, track))| json!({
        "deck": i + 1,
        "track_id": d.track_id.or(track),
        "playing": d.playing,
        "position_sec": d.position_sec,
        "bpm": (d.bpm > 0.0).then_some(d.bpm),
    })).collect();
    let recording_sec = snap.recording.then_some(snap.recorded_secs);
    let recent = &mut s.practise.recent_controls;
    if let Some(last) = recent.back_mut()
        && same_control(&last["control"], &control)
        && last["last_unix_ms"].as_u64().is_some_and(|t| now.saturating_sub(t) <= CONTROL_MERGE_MS)
    {
        last["control"] = control;
        last["last_unix_ms"] = now.into();
        last["count"] = (last["count"].as_u64().unwrap_or(1) + 1).into();
        last["decks"] = decks.into();
        last["recording_sec"] = json!(recording_sec);
        return;
    }
    if recent.len() == RECENT_CONTROLS {
        recent.pop_front();
    }
    recent.push_back(json!({
        "at_unix_ms": now,
        "last_unix_ms": now,
        "count": 1,
        "control": control,
        "recording_sec": recording_sec,
        "decks": decks,
    }));
}

fn apply_control(s: &mut State, event: Flx4Event) {
    for led in ensure_engine(s).apply_flx4(event) {
        s.practise.flx4.send_led(led);
    }
    let snap = current_snapshot(s);
    note_recent_control(s, event, &snap);
    record_flx4_event(s, event, &snap);
    learn::challenge::on_control(s, event, &snap);
    publish_live_state(s);
}

pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(child) = &mut s.practise.projector {
        match child.try_wait() {
            Ok(None) => { tx.wake_after(LIVE_PUBLISH_INTERVAL); }
            result => {
                s.practise.projector = None;
                if !matches!(result, Ok(Some(status)) if status.success()) {
                    s.notice = Some("AV stopped unexpectedly".into());
                }
                changed = true;
            }
        }
    }
    let events = s.practise.flx4.poll_events();
    if !events.is_empty() {
        changed = true;
        let ids = crate_track_ids(s);
        for event in events {
            match event {
                Flx4Event::BrowsePush { pressed: true } if learn::challenge::guided(s) => retry(s),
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
                    apply_control(s, event);
                }
            }
        }
    }

    let snap = current_snapshot(s);
    changed |= learn::challenge::observe(s, &snap);
    let any_playing = snap.decks[0].playing || snap.decks[1].playing;
    let recording = s.practise.active_attempt.is_some() || snap.recording;

    if let Some(active) = &mut s.practise.active_attempt
        && active.last_sample.elapsed() >= Duration::from_millis(500)
    {
        active.last_sample = Instant::now();
        let elapsed = snap.recorded_secs;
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
                value: if d.eq_kills[0] { 0.0 } else { f64::from(d.eq[0]) },
                extra: None,
            });
        }
    }

    let midi_changed = changed;
    if any_playing {
        if let Some(clip) = &mut s.learn.playback && clip.playing() { clip.pause(); }
        s.player.pause();
    }
    if flx4_connected(s) { tx.wake_after(PLAYHEAD_TICK); }
    if any_playing || recording {
        tx.wake_after(PLAYHEAD_TICK);
        changed = true;
    }

    let publish_due = s
        .practise
        .last_live_publish
        .is_none_or(|t| t.elapsed() >= LIVE_PUBLISH_INTERVAL);
    let active = any_playing || recording;
    let stopped = !active && s.practise.last_live_publish.is_some();
    if midi_changed || stopped || (active && publish_due) {
        publish_live_state(s);
        changed = true;
    }

    if matches!(s.tab, Tab::Practise | Tab::Perform) && !s.practise.auto_loaded && s.data.is_some() {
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

fn phrase_meter(analysis: &Analysis, position: f64) -> El {
    let position = position + 0.5 / f64::from(audio::DEFAULT_SAMPLE_RATE);
    let mut meter = col().w(104.0).h(50.0).center().gap(1.0).fill(rb_well());
    if let Some(p) = analysis.phrases.iter().find(|p| p.start <= position && position < p.end) {
        let (color, _) = phrase_palette(&p.label);
        let mut label = p.label.to_lowercase();
        if let Some(initial) = label.get_mut(..1) { initial.make_ascii_uppercase(); }
        meter = meter.child(text(label).font(TextStyle::new(13.0,650.0))
            .color(color.mix(Color::WHITE,0.44)).truncate());
        let start = analysis.beats.partition_point(|b| b.time < p.start - 0.05);
        let bars = analysis.beats[start..].iter().take_while(|b| b.time < p.end - 0.05).filter(|b| b.beat==1);
        let total = bars.clone().count();
        if total > 0 {
            let current = bars.take_while(|b| b.time <= position).count().max(1);
            meter = meter.child(text(format!("{current} / {total}"))
                .font(TextStyle::new(16.0,650.0).features("'tnum' 1")).color(rb_ink()));
        }
    }
    meter
}

fn zoomed_wave_lane(
    analysis: Option<Arc<Analysis>>,
    pcm: Option<Arc<Vec<[f32; 2]>>>,
    spectrum: Option<Arc<Vec<[f32; 3]>>>,
    position_sec: f64,
    bpm: f64,
    height: f32,
    bars: f64,
) -> El {
    let bar_sec = if bpm > 0.0 { 240.0 / bpm } else { 2.0 };
    let half_window = bar_sec * bars / 2.0;
    let view_start = position_sec - half_window;
    let view_end = position_sec + half_window;
    let span = (view_end - view_start).max(1.0);
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        shape = shape.rect([0.0, 0.0, w, h], rb_black());
        if w <= 2.0 || h <= 2.0 {
            return shape;
        }
        let plot_h = h;
        let mid = plot_h * 0.5;

        let to_x = |t: f64| ((t - view_start) / span) as f32 * w;
        let to_t = |x: f32| view_start + f64::from(x / w) * span;

        if let Some(samples) = pcm.as_deref().filter(|v| !v.is_empty()) {
            let rate = f64::from(audio::DEFAULT_SAMPLE_RATE);
            let frame = |x| ((to_t(x).max(0.0) * rate) as usize).min(samples.len());
            let limit = mid - 5.0;
            for i in 0..w.ceil() as usize {
                let x = i as f32;
                let slice = &samples[frame(x)..frame(x+1.0)];
                if slice.is_empty() { continue; }
                let mut energy = 0.0;
                let mut peak = 0.0f32;
                for &[l,r] in slice {
                    energy += l*l+r*r;
                    peak = peak.max(l.abs()).max(r.abs());
                }
                let rms = (energy / (2 * slice.len()) as f32).sqrt();
                if peak < 0.0001 { continue; }
                let t = to_t(x+0.5).max(0.0);
                let bands = spectrum.as_ref().and_then(|data| {
                    let ms = t * 1000.0;
                    let k = ms as usize;
                    let a = data.get(k)?;
                    let b = data.get(k+1).unwrap_or(a);
                    Some(std::array::from_fn(|j| a[j] + (b[j] - a[j]) * ms.fract() as f32))
                }).or_else(|| {
                    let b = analysis.as_ref()?.bands.as_ref()?;
                    let k = (t * b.rate) as usize;
                    Some([*b.low.get(k)?, *b.mid.get(k)?, *b.high.get(k)?])
                });
                let (color, brightness) = bands.map_or((rb_sec(), 0.0), crate::kit::spectrum_color);
                let outer = (0.52 * peak + 0.65 * rms).min(1.0) * limit;
                let inner = (rms * (0.50 + 0.52 * brightness)).min(1.0) * limit;
                shape = shape.rect([x, mid-outer, 1.0, outer*2.0], color)
                    .rect([x,mid-inner,1.0,inner*2.0],color.mix(Color::WHITE,0.23+brightness*0.5));
            }
        }

        let draw_beat = |mut layer: Shape, x: f32, downbeat: bool| {
            let x = x.round();
            let width = if downbeat { 1.75 } else { 1.0 };
            let color = if downbeat { srgb_color(255, 179, 123) } else { Color::WHITE.alpha(0.68) };
            layer = layer
                .rect([x-1.0,0.0,width+2.0,plot_h], Color::BLACK.alpha(0.45))
                .rect([x,0.0,width,plot_h], color)
                .rect([x-1.0,0.0,width+2.0,4.0],color)
                .rect([x-1.0,plot_h-4.0,width+2.0,4.0],color);
            if downbeat {
                layer = layer.fill([[x-4.0,0.0],[x+6.0,0.0],[x+1.0,7.0]], color);
            }
            layer
        };
        if let Some(a) = analysis.as_ref().filter(|a| !a.beats.is_empty()) {
            let first = a.beats.partition_point(|b| b.time < view_start);
            for beat in a.beats[first..].iter().take_while(|b| b.time <= view_end) {
                shape = draw_beat(shape, to_x(beat.time), beat.beat == 1);
            }
        }

        if let Some(a) = analysis.as_ref() {
            for p in a.phrases.iter().filter(|p| (view_start..view_end).contains(&p.start)) {
                let x = to_x(p.start);
                let (color, _) = phrase_palette(&p.label);
                shape = shape.rect([x, h-4.0, 16.0, 4.0], color.mix(Color::WHITE, 0.25));
            }
        }

        if let Some(a) = analysis.as_ref() {
            for cue in a.cues.iter().filter(|c| (view_start..view_end).contains(&c.time)) {
                let x = to_x(cue.time);
                let color = if cue.index.is_some() { rb_blue() } else { rb_amber() };
                shape = shape.rect([x,0.,1.5,plot_h],color)
                    .fill([[x,0.],[x+9.,0.],[x,9.]],color);
            }
            if let Some(tb) = &a.track_brain {
                for mc in tb.magic_cues.iter().filter(|c| (view_start..view_end).contains(&c.time_sec)) {
                    let x = to_x(mc.time_sec);
                    let col = srgb_color(0x38, 0xd9, 0xa9);
                    shape = shape
                        .rect([x, plot_h - 10.0, 1.5, 10.0], col.alpha(0.85))
                        .fill([[x, plot_h], [x + 6.0, plot_h], [x, plot_h - 6.0]], col);
                }
            }
        }
        let px = w * 0.5;
        shape = shape.rect([px - 2.5, 0.0, 5.0, h], Color::BLACK.alpha(0.75))
            .rect([px - 1.0, 0.0, 2.0, h], Color::WHITE);
        shape
    })
    .w_full()
    .h(height)
    .shrink()
}

pub(crate) fn overview_wave(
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
        let bands = analysis.as_ref().and_then(|a| a.bands.as_ref());
        let n = bands.map_or(0, |b| b.low.len().min(b.mid.len()).min(b.high.len()));
        for x in 0..w.ceil() as usize {
            let (low, midrange, high) = if let Some(b) = bands.filter(|_| n>0) {
                let start = (x*n / w.ceil() as usize).min(n-1);
                let end = ((x+1)*n / w.ceil() as usize).max(start+1).min(n);
                let level = |v: &[f32]| {
                    (v[start..end].iter().map(|v| v * v).sum::<f32>() / (end-start) as f32).sqrt() / 100.0
                };
                (level(&b.low),level(&b.mid),level(&b.high))
            } else if let Some(rgb) = overview.as_deref().filter(|r| !r.is_empty()) {
                let [r,g,b] = rgb[x*rgb.len()/w.ceil() as usize];
                (f32::from(r)/255.0, f32::from(g)/255.0, f32::from(b)/255.0)
            } else {
                break;
            };
            let amp = low.max(midrange).max(high).min(1.0);
            shape = crate::kit::wave_column(shape, x as f32, 1.0, mid,
                amp * (mid - 3.0).max(0.0), [low, midrange, high], 0.96);
        }
        if let Some(a) = analysis.as_ref().filter(|a| a.duration > 0.0) {
            for cue in &a.cues {
                let x = (cue.time / a.duration) as f32 * w;
                shape = shape.fill([[x, 0.0], [x+6.0, 0.0], [x, 6.0]], rb_ink())
                    .rect([x, 0.0, 1.0, h], rb_ink().alpha(0.65));
            }
            if let Some(tb) = &a.track_brain {
                if tb.automix_in_sec > 0.0 && tb.automix_in_sec < a.duration {
                    let x = (tb.automix_in_sec / a.duration) as f32 * w;
                    shape = shape.rect([x, 0.0, 1.5, h], rb_green().alpha(0.75));
                }
                if tb.automix_out_sec > tb.automix_in_sec && tb.automix_out_sec < a.duration {
                    let x = (tb.automix_out_sec / a.duration) as f32 * w;
                    shape = shape.rect([x, 0.0, 1.5, h], rb_red().alpha(0.75));
                }
            }
        }
        let px = (w * played_frac.clamp(0.0, 1.0)).clamp(1.0, w - 1.0);
        shape.rect([0.0,0.0,px,h],Color::BLACK.alpha(0.32)).rect([px - 0.8, 0.0, 1.6, h], Color::WHITE)
    })
    .w_full()
    .h(height)
}

fn mini_wave(overview: Option<Arc<Vec<[u8; 3]>>>) -> El {
    let wave = match overview {
        Some(rgb) => crate::kit::waveform_canvas(rgb, None, false),
        None => el().center_y().child(el().h(1.0).w_full().fill(rb_line())),
    };
    wave.w(132.0).h(24.0).clip_rounded(2.0)
}

fn phrase_ribbon(
    s: &State,
    track_id: Option<Id>,
    analysis: Option<&Analysis>,
    duration: f64,
) -> El {
    let mut strip = row().w_full().h(6.0).gap(1.0).fill(rb_black()).pt(1.0);
    if let Some(a) = analysis.filter(|a| !a.phrases.is_empty()) {
        let total = duration.max(a.duration).max(1.0);
        for p in &a.phrases {
            let weight = ((p.end - p.start) / total).max(0.0) as f32;
            let (bg, _) = phrase_palette(&p.label);
            strip = strip.child(el().grow(weight).min_w(0.0).h(5.0).fill(bg.alpha(0.7)));
        }
    } else {
        strip = strip.h(20.0);
        let analyzing = track_id.is_some() && s.analysis_status.active == track_id;
        let label = if analyzing {
            "Analyzing…"
        } else if track_id.is_some() {
            "Analyze track"
        } else {
            ""
        };
        let empty = row()
            .grow(1.0)
            .h(19.0)
            .pl(8.0)
            .center_y()
            .fill(srgb_color(0x1b, 0x1b, 0x22))
            .child(
                text(label)
                    .font(TextStyle::new(12.0, 600.0))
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
    let bpm_str = if bpm > 0.0 { format!("{bpm:.2}") } else { "—".into() };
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

fn request_deck_stems(s: &mut State, deck: Deck, track_id: Id) {
    let idx = deck.index();
    if s.practise.stems_loading[idx] {
        return;
    }
    s.practise.stems_loading[idx] = true;
    s.request(
        move |backend| {
            let path = backend
                .audio_path(track_id)
                .ok_or_else(|| anyhow::anyhow!("Audio file unavailable"))?;
            let models_dir = backend.models_dir();
            analyze::stems::separate_file(&path, &models_dir, 0.25)
        },
        move |s, result| {
            s.practise.stems_loading[idx] = false;
            match result {
                Ok(stems) => {
                    ensure_engine(s).set_deck_stems(
                        deck,
                        track_id,
                        stems.sample_rate,
                        [stems.bass, stems.drums, stems.harmonic, stems.vocals],
                    );
                    publish_live_state(s);
                }
                Err(err) => {
                    s.notice = Some(format!("Stems unavailable: {err}"));
                }
            }
        },
    );
}

fn deck_panel(s: &State, deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let idx = deck.index();
    let track_id = snap.track_id.or(s.practise.deck_tracks[idx]);
    let other_id = s.practise.deck_tracks[1 - idx];
    let (title, artist, fact_bpm, fact_key, fact_dur) = track_meta(s, track_id);
    let other_key = other_id.and_then(|id| s.facts.get(&id)?.key.clone());
    let analysis = track_id.and_then(|id| s.practise.deck_analyses.get(&id).cloned());
    let tb_meta = analysis.as_ref().and_then(|a| a.track_brain.as_ref());
    let energy_val = tb_meta
        .map(|m| m.energy_1_10)
        .or_else(|| track_id.and_then(|id| s.facts.get(&id)?.energy_1_10));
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
    let tint = if idx == 0 { srgb_color(93, 190, 255) } else { srgb_color(255, 133, 98) };

    // 0-ms-overhead 160 ms Vocal & Kick live indicators from pre-analyzed TrackBrain curves!
    let frame_6hz = (elapsed * 6.25).floor().max(0.0) as usize;
    let vocal_now = tb_meta
        .and_then(|m| m.vocal_curve_6hz.get(frame_6hz).copied())
        .unwrap_or(0);
    let kick_now = tb_meta
        .and_then(|m| m.kick_curve_6hz.get(frame_6hz).copied())
        .unwrap_or(0);
    let has_6hz = tb_meta.is_some_and(|m| !m.vocal_curve_6hz.is_empty());

    // 1-click Key Match shift to match the opposite deck harmonically!
    let suggested_shift = other_key
        .as_deref()
        .zip(fact_key.as_deref())
        .and_then(|(other, mine)| backend::analysis::camelot_key_shift(other, mine));
    let shift_active = snap.key_shift_semitones.abs() >= 0.05;
    let key_match_label = if shift_active {
        format!("Key {:+.0}st", snap.key_shift_semitones)
    } else if let Some(sh @ (1 | -1 | 2 | -2)) = suggested_shift {
        format!("Key {sh:+}st")
    } else {
        "Key Match".into()
    };

    let mut sub_row = row()
        .center_y()
        .gap(6.0)
        .child(key_badge(Some(key_str), true));
    if let Some(e) = energy_val {
        sub_row = sub_row.child(
            el().h(18.0)
                .px(5.0)
                .center()
                .radius(4.0)
                .fill(crate::kit::energy_color(e).alpha(0.16))
                .child(
                    text(format!("E{e:.1}"))
                        .font(TextStyle::new(10.5, 700.0).features("'tnum' 1"))
                        .color(crate::kit::energy_color(e)),
                ),
        );
    }
    if has_6hz {
        let voc_on = vocal_now >= 64;
        let kick_on = kick_now >= 76;
        sub_row = sub_row
            .child(
                el().h(17.0)
                    .px(5.0)
                    .center()
                    .radius(3.0)
                    .fill(if voc_on {
                        srgb_color(0xd8, 0x45, 0xc8).alpha(0.28)
                    } else {
                        rb_well()
                    })
                    .child(
                        text("VOC")
                            .font(TextStyle::new(9.0, 750.0))
                            .color(if voc_on {
                                srgb_color(0xff, 0x85, 0xf2)
                            } else {
                                rb_dim()
                            }),
                    ),
            )
            .child(
                el().h(17.0)
                    .px(5.0)
                    .center()
                    .radius(3.0)
                    .fill(if kick_on {
                        rb_blue().alpha(0.28)
                    } else {
                        rb_well()
                    })
                    .child(
                        text("KICK")
                            .font(TextStyle::new(9.0, 750.0))
                            .color(if kick_on { rb_blue() } else { rb_dim() }),
                    ),
            );
    }
    sub_row = sub_row.child(
        text(artist)
            .font(TextStyle::new(12.0, 500.0))
            .color(rb_sec())
            .truncate()
            .shrink(),
    );

    let header = row().h(70.0).px(14.0).gap(10.0).center_y().fill(rb_hdr())
        .child(text(deck.number().to_string()).font(TextStyle::new(24.0, 700.0)).color(tint))
        .child(match track_id {
            Some(id) => cover(s, id, 44.0),
            None => el().size(44.0, 44.0).fill(rb_well()),
        })
        .child(col().grow(1.0).min_w(0.0).gap(3.0)
            .child(text(title).font(TextStyle::new(16.0, 700.0)).color(rb_ink()).truncate())
            .child(sub_row))
        .child(col().gap(2.0)
            .child(text(format_deck_time(remaining, true)).font(TextStyle::new(17.0, 650.0).features("'tnum' 1")).color(rb_ink()))
            .child(text(format_deck_time(elapsed, false)).font(TextStyle::new(12.0, 550.0).features("'tnum' 1")).color(rb_sec())))
        .child(col().gap(1.0)
            .child(text(if effective_bpm > 0.0 { format!("{effective_bpm:.2}") } else { "—".into() })
                .font(TextStyle::new(22.0, 700.0).features("'tnum' 1")).color(tint))
            .child(text(format!("BPM  {:+.1}%", snap.pitch_percent)).font(TextStyle::new(10.0, 600.0)).color(rb_sec())))
        .child(clickable(
            el().h(28.0)
                .px(8.0)
                .center()
                .radius(4.0)
                .fill(if shift_active {
                    rb_green().alpha(0.24)
                } else {
                    rb_ctrl()
                })
                .border(
                    1.0,
                    if shift_active {
                        rb_green().alpha(0.75)
                    } else {
                        rb_line()
                    },
                )
                .child(
                    text(key_match_label)
                        .font(TextStyle::new(10.5, 650.0))
                        .color(if shift_active { rb_green() } else { rb_sec() }),
                ),
            format!("Key Match deck {}", deck.number()),
            format!("deck-{}-keymatch", deck.number()),
            move |s| {
                let cur = current_snapshot(s).decks[idx].key_shift_semitones;
                let next = if cur.abs() >= 0.05 {
                    0.0
                } else {
                    f32::from(suggested_shift.unwrap_or(0))
                };
                if next == 0.0 && cur.abs() < 0.05 && suggested_shift.is_none() {
                    s.notice = Some("Load tracks with detected keys on both decks for Key Match.".into());
                    return;
                }
                ensure_engine(s).set_key_shift(deck, next);
                publish_live_state(s);
            },
        ))
        .child(clickable(el().h(28.0).px(8.0).center().radius(4.0).fill(rb_ctrl())
            .child(text(if snap.is_master { "Master" } else { "Tempo sync" }).font(TextStyle::new(11.0, 650.0))
                .color(if snap.sync_enabled { tint } else if snap.is_master { rb_amber() } else { rb_sec() })),
            format!("Sync deck {}", deck.number()), format!("deck-{}-sync", deck.number()), move |s| {
                if current_snapshot(s).decks.iter().any(|d| d.bpm <= 0.0) {
                    s.notice = Some("Tempo sync needs a BPM on both decks.".into());
                    return;
                }
                let enabled = !current_snapshot(s).decks[idx].sync_enabled;
                ensure_engine(s).set_sync(deck, enabled);
                publish_live_state(s);
            }));
    let played_frac = if duration > 0.0 { (elapsed / duration) as f32 } else { 0.0 };
    let has_phrases = analysis.as_ref().is_some_and(|a| !a.phrases.is_empty());
    let overview = col().grow(1.0).min_w(0.0)
        .child(overview_wave(analysis.clone(), overview, played_frac, if has_phrases { 44.0 } else { 30.0 })
            .key(format!("deck-{}-seek", deck.number()))
            .on_drag(move |s: &mut State, drag, _| {
                if !drag.cancelled() && drag.w > 0.0 && duration > 0.0 {
                    ensure_engine(s).seek(deck, duration * f64::from(drag.x / drag.w));
                    publish_live_state(s);
                }
            }))
        .child(phrase_ribbon(s, track_id, analysis.as_deref(), duration));

    let mut row_overview = row().center_y().fill(rb_black());
    if let Some(a) = analysis.as_deref().filter(|a| !a.phrases.is_empty()) {
        let meter = phrase_meter(a, elapsed);
        row_overview = if idx == 0 {
            row_overview.child(overview).child(meter)
        } else {
            row_overview.child(meter).child(overview)
        };
    } else {
        row_overview = row_overview.child(overview);
    }
    let mut panel = col().grow(1.0).min_w(0.0).fill(rb_panel()).child(header).child(row_overview);

    let bands = [
        ("Low", srgb_color(0xb5, 0x3a, 0x54)),
        ("Mid", srgb_color(0xb5, 0x84, 0x2a)),
        ("High", srgb_color(0x2b, 0x6c, 0xc4)),
    ];
    let mut cuts = row()
        .h(28.0)
        .center_y()
        .gap(6.0);
    if deck == Deck::One {
        cuts = cuts.justify_end();
    }
    cuts = cuts.child(
        text("EQ CUT")
            .font(TextStyle::new(9.5, 700.0))
            .color(rb_dim()),
    );
    for (band, (label, border_col)) in bands.into_iter().enumerate() {
        let muted = snap.eq_kills[band];
        cuts = cuts.child(clickable(
            el().h(24.0)
                .px(9.0)
                .center()
                .radius(3.0)
                .fill(if muted { border_col } else { rb_ctrl() })
                .hover_fill(if muted { border_col } else { rb_hdr() })
                .child(
                    text(label)
                        .font(TextStyle::new(10.0, 650.0))
                        .color(if muted { rb_ink() } else { rb_sec() }),
                ),
            format!("Cut {label} EQ"),
            format!("deck-{}-eq-{band}", deck.number()),
            move |s| {
                let next = !current_snapshot(s).decks[idx].eq_kills[band];
                ensure_engine(s).set_eq_kill(deck, band, next);
                if band == 0 {
                    let low = current_snapshot(s).decks[idx].eq[0];
                    record_manual_event(s, deck, "eq_low", if next { 0.0 } else { f64::from(low) });
                }
                publish_live_state(s);
            },
        ));
    }



    let tp_col = row().gap(6.0).center_y()
        .child(clickable(el().h(28.0).px(10.0).radius(4.0).center().fill(rb_ctrl())
            .child(text("Cue").font(TextStyle::new(12.0, 650.0)).color(rb_amber())),
            format!("Cue deck {}", deck.number()), format!("deck-{}-cue", deck.number()), move |s| {
                apply_control(s, Flx4Event::Cue { deck, pressed: true });
                apply_control(s, Flx4Event::Cue { deck, pressed: false });
            }))
        .child(clickable(el().size(38.0, 28.0).radius(4.0).center()
            .fill(if snap.playing { tint } else { rb_ctrl() })
            .child(icon(if snap.playing { "pause" } else { "play" }, 16.0, if snap.playing { rb_black() } else { tint })),
            format!("{} deck {}", if snap.playing { "Pause" } else { "Play" }, deck.number()), format!("deck-{}-play", deck.number()), move |s| {
                apply_control(s, Flx4Event::PlayPause { deck, pressed: true });
            }));
    // Live 4-Stem Neural Mix strip (`VOC / DRM / BAS / HRM` — studio distilled ONNX!)
    let mut stems_strip = row().h(28.0).center_y().gap(5.0);
    if snap.stems_ready {
        stems_strip = stems_strip.child(
            text("STEMS")
                .font(TextStyle::new(9.5, 700.0))
                .color(rb_dim()),
        );
        // Display order: Vocals(3), Drums(1), Bass(0), Harmonic(2)
        let stem_specs = [
            (3usize, "VOC", srgb_color(0xd8, 0x45, 0xc8)),
            (1usize, "DRM", srgb_color(0xf2, 0xa2, 0x38)),
            (0usize, "BAS", srgb_color(0xe0, 0x4a, 0x5c)),
            (2usize, "HRM", srgb_color(0x2b, 0x9c, 0xd8)),
        ];
        for (stem_idx, label, accent_col) in stem_specs {
            let muted = snap.stem_mutes[stem_idx];
            stems_strip = stems_strip.child(clickable(
                el().h(24.0)
                    .px(7.0)
                    .center()
                    .radius(3.0)
                    .fill(if muted { rb_well() } else { accent_col.alpha(0.24) })
                    .border(
                        1.0,
                        if muted {
                            rb_line()
                        } else {
                            accent_col.alpha(0.75)
                        },
                    )
                    .child(
                        text(label)
                            .font(TextStyle::new(9.5, 700.0))
                            .color(if muted { rb_dim() } else { rb_ink() }),
                    ),
                format!("Toggle {label} stem"),
                format!("deck-{}-stem-{stem_idx}", deck.number()),
                move |s| {
                    ensure_engine(s).toggle_stem_mute(deck, stem_idx);
                    publish_live_state(s);
                },
            ));
        }
    } else if let Some(tid) = track_id {
        let loading = s.practise.stems_loading[idx];
        stems_strip = stems_strip.child(clickable(
            el().h(24.0)
                .px(9.0)
                .center()
                .radius(3.0)
                .fill(if loading { rb_blue().alpha(0.22) } else { rb_ctrl() })
                .border(1.0, if loading { rb_blue().alpha(0.6) } else { rb_line() })
                .child(
                    text(if loading { "Separating…" } else { "Stems" })
                        .font(TextStyle::new(10.0, 650.0))
                        .color(if loading { rb_blue() } else { rb_sec() }),
                ),
            "Separate stems",
            format!("deck-{}-stems-load", deck.number()),
            move |s| request_deck_stems(s, deck, tid),
        ));
    }

    let peak = snap.peak_level.clamp(0.0, 1.0);
    panel = panel.child(row().center_y().px(12.0).h(42.0).gap(10.0)
        .child(tp_col)
        .child(el().grow(1.0).min_w(0.0).h(4.0).fill(rb_well())
            .child(canvas_with(move |[w,h],_| Shape::new().view_box(w,h)
                .rect([0.0,0.0,w*peak,h], if peak >= 0.98 { rb_red() } else { tint })).w_full().h_full()))
        .child(stems_strip)
        .child(cuts));
    if !s.practise.show_controls {
        return panel;
    }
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
        .child([("IN", Flx4Event::LoopIn { deck, pressed: true }),
                ("OUT", Flx4Event::LoopOut { deck, pressed: true })]
            .into_iter().fold(row().gap(4.0).justify_center(), |r, (label, event)| {
                r.child(clickable(
                    el().px(4.0).py(3.0).radius(3.0).fill(rb_ctrl())
                        .child(text(label).font(TextStyle::new(9.0, 700.0)).color(rb_sec())),
                    format!("Loop {label}"), format!("deck-{}-loop-{label}", deck.number()),
                    move |s| apply_control(s, event),
                ))
            }));

    let pads = build_pads(s, deck, snap, analysis.as_deref());
    let rot = (elapsed * snap.rate * (33.33 / 60.0)) as f32 * TAU
        + if deck == Deck::One { -0.5 } else { 0.35 };
    let jog = jog_wheel(effective_bpm, snap.pitch_percent, rot);

    let mut controls = row().px(12.0).py(8.0).center_y().gap(12.0).fill(rb_strip());
    controls = if deck == Deck::One {
        controls.child(pads).child(loop_box).child(jog)
    } else {
        controls.child(jog).child(loop_box).child(pads)
    };
    panel.child(controls)
}

fn build_pads(s: &State, deck: Deck, snap: &LiveDeckSnapshot, analysis: Option<&Analysis>) -> El {
    if deck == Deck::One {
        let section = |names: &[&str]| {
            let a = analysis?;
            let matches = |label: &str| names.iter().any(|n| label.to_lowercase().contains(n));
            a.phrases.iter().find(|p| matches(&p.label)).map(|p| (p.label.clone(), p.start))
                .or_else(|| a.cues.iter().find(|c| matches(&c.label)).map(|c| (c.label.clone(), c.time)))
        };
        let (intro, intro_time) = section(&["intro"]).unwrap_or_else(|| ("Start".into(), 0.0));
        let (drop, drop_time) = section(&["drop", "chorus"]).unwrap_or_else(|| ("Cue".into(), snap.cue_sec));
        let echo_on = snap.echo_send;
        let top_row = row()
            .gap(4.0)
            .child(pad_button(
                if s.practise.restart.is_some() { "Retry" } else { "-8 Bars" },
                "Both decks",
                rb_amber(),
                rb_ink(),
                rb_amber(),
                "d1-pad-rew8".into(),
                |s| {
                    retry(s);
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
                intro,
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
                drop,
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
                if s.practise.active_attempt.is_some() { "Flag" } else { "Set start" },
                if s.practise.active_attempt.is_some() { "This take" } else { "Both decks" },
                rb_line(), rb_sec(), rb_dim(), "d1-pad-mark".into(),
                |s| {
                    if s.practise.active_attempt.is_some() {
                        record_manual_event(s, Deck::One, "mark", 1.0);
                        s.practise.live_coach = Some(("Flag added to this take".into(), AttemptRating::Unrated));
                    } else {
                        s.practise.restart = Some(current_snapshot(s).decks.map(|d| (d.position_sec, d.playing)));
                    }
                },
            ));
        col().grow(1.0).min_w(0.0).gap(4.0).child(top_row).child(bot_row)
    } else {
        let letters = ["A", "B", "C", "D", "E", "F", "G"];
        let make_pad = |idx: usize| {
            let target = snap.hot_cues[idx];
            pad_button(
                letters[idx],
                target.map_or_else(|| "Set cue".into(), format_mmss),
                if target.is_some() { rb_blue() } else { rb_line() },
                if target.is_some() { rb_ink() } else { rb_sec() },
                rb_dim(),
                format!("d2-pad-{idx}"),
                move |s| apply_control(s, Flx4Event::Pad {
                    deck, mode: midi::PadMode::HotCue, index: idx as u8, pressed: true,
                }),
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
                "Load",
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

#[test]
fn retry_returns_both_decks_to_their_saved_positions_and_transport() {
    let mut s = State::default();
    let (mut engine, _mixer) = LiveDeckEngine::offline();
    for deck in [Deck::One, Deck::Two] {
        engine.load_pcm(deck, deck.number().into(), vec![[0.0; 2]; 48_000], 120.0);
    }
    engine.set_playing(Deck::Two, true);
    s.practise.engine = Some(engine);
    s.practise.restart = Some([(0.25, true), (0.75, false)]);
    retry(&mut s);
    let [a, b] = current_snapshot(&s).decks;
    assert_eq!((a.position_sec, a.playing), (0.25, true));
    assert_eq!((b.position_sec, b.playing), (0.75, false));
    assert!(matches!(s.practise.flx4.sent_leds(), [
        midi::Flx4Led::Play { deck: Deck::One, on: true },
        midi::Flx4Led::Play { deck: Deck::Two, on: false }
    ]));
}

#[test]
fn live_status_lists_recent_controller_moves_without_recording() {
    let mut s = State::default();
    let (mut engine, _mixer) = LiveDeckEngine::offline();
    engine.load_pcm(Deck::One, 1, vec![[0.0; 2]; 48_000], 120.0);
    s.practise.engine = Some(engine);
    for value in [0.2, 0.6, 0.9] {
        apply_control(&mut s, Flx4Event::ChannelFader { deck: Deck::One, value });
    }
    apply_control(&mut s, Flx4Event::PlayPause { deck: Deck::One, pressed: true });
    let live = s.practise.live_state_shared.lock().unwrap().clone();
    let recent = live["recent_controls"].as_array().unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0]["control"], json!({"kind": "channel_fader", "deck": "one", "value": 0.9f32}));
    assert_eq!(recent[0]["count"], 3);
    assert_eq!(recent[1]["control"]["kind"], "play_pause");
    assert_eq!(recent[1]["decks"][0]["playing"], true);
    assert_eq!(recent[1]["recording_sec"], Value::Null);
    assert!(live["now_unix_ms"].as_u64().unwrap() >= recent[1]["at_unix_ms"].as_u64().unwrap());
}

pub(crate) fn retry(s: &mut State) {
    learn::challenge::restart(s);
    if learn::challenge::guided(s) {
        let active = current_snapshot(s).decks[0];
        if active.loop_active {
            ensure_engine(s).set_loop_bars(Deck::One, active.loop_bars, false);
            s.practise.flx4.send_led(midi::Flx4Led::LoopActive { deck: Deck::One, on: false });
        }
    }
    if s.practise.restart.is_none() && current_snapshot(s).decks.iter().any(|d| d.track_id.is_some() && d.bpm <= 0.0) {
        s.notice = Some("Analyze the tracks first or use Set start.".into());
        return;
    }
    let targets = s.practise.restart.unwrap_or_else(|| {
        current_snapshot(s).decks.map(|d| ((d.position_sec - 8.0 * 240.0 / d.bpm.max(1.0)).max(0.0), d.playing))
    });
    for deck in [Deck::One, Deck::Two] {
        let (position, playing) = targets[deck.index()];
        let engine = ensure_engine(s);
        engine.seek(deck, position);
        engine.set_playing(deck, playing);
        s.practise.flx4.send_led(midi::Flx4Led::Play { deck, on: playing });
    }
    publish_live_state(s);
}

pub(crate) fn control(label: &str, glyph: &str, active: bool, key: &str, action: impl Fn(&mut State) + 'static) -> El {
    let ink = if active { rb_black() } else { rb_ink() };
    clickable(row().h(30.0).px(11.0).center_y().gap(7.0).radius(5.0)
        .fill(if active { crate::ACCENT } else { Color::TRANSPARENT })
        .hover_fill(if active { srgb_color(255, 135, 98) } else { crate::CONTROL })
        .child(icon(glyph, 15.0, ink))
        .child(text(label).font(TextStyle::new(12.0, 650.0)).color(ink)), label, key, action)
}

impl PractiseState {
    fn stop_projector(&mut self) {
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

fn toggle_projector(s: &mut State) {
    if s.practise.projector.is_some() {
        s.practise.stop_projector();
        return;
    }
    if s.mcp_http.is_none() {
        s.notice = Some("AV needs the live deck connection".into());
        return;
    }
    let launch = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe).arg("--av").spawn()
    });
    match launch {
        Ok(child) => s.practise.projector = Some(child),
        Err(error) => s.notice = Some(format!("Couldn't open Headroom AV: {error}")),
    }
}

fn coach_strip(s: &State, snap: &LiveEngineSnapshot) -> El {
    let perform = s.tab == Tab::Perform;
    let rec = recording_secs(s);
    let mut bar = row().h(50.0).px(14.0).gap(8.0).center_y().fill(rb_panel())
        .border_sides([1.0, 0.0, 1.0, 0.0], rb_line())
        .child(row().gap(2.0)
            .child(control("Practice", "practise", !perform, "mode-drill", |s| switch_tab(s, Tab::Practise)))
            .child(control("Perform", "perform", perform, "mode-run", |s| switch_tab(s, Tab::Perform))));
    if learn::challenge::guided(s) {
        bar = bar.child(el().grow(1.0))
            .child(control("Retry","undo",false,"coach-rew8",retry))
            .child(control("Free play","x",false,"end-guide",learn::challenge::end));
    } else if perform {
        bar = bar.child(perform::running_order(s, snap))
            .child(control("Run sheet", "export", false, "perform-export", set::export_run_sheet));
    } else {
        let (message, tint) = match &s.practise.live_coach {
            Some((note, rating)) => (note.clone(), match rating {
                AttemptRating::Clash | AttemptRating::NeedsWork => rb_amber(),
                AttemptRating::Landed => rb_green(),
                _ => rb_sec(),
            }),
            None if s.practise.run.is_some() => (String::new(), rb_sec()),
            None => (if s.practise.active_preset.is_empty() { String::new() } else {
                format!("{}   /   {} bars", s.practise.active_preset, s.practise.active_bars)
            }, rb_sec()),
        };
        bar = bar.child(text(message).font(TextStyle::new(12.5, 600.0)).color(tint)
                .pl(8.0).grow(1.0).min_w(0.0).truncate())
            .child(control("Ask agent", "sparkle", false, "coach-ask-agent", |s| {
                let prompt = if latest_attempt(s).is_some() {
                    "What should I change on my next take?"
                } else {
                    "Help me practice this transition"
                };
                agent::open_with_prompt(s, prompt);
            }))
            .child(control(if s.practise.restart.is_some() { "Reset start" } else { "Set start" },
                "history", false, "coach-mark", |s| {
                    let decks = current_snapshot(s).decks;
                    s.practise.restart = Some(decks.map(|d| (d.position_sec, d.playing)));
                    s.practise.live_coach = Some((format!("Start saved    1   {}     2   {}",
                        format_mmss(decks[0].position_sec), format_mmss(decks[1].position_sec)), AttemptRating::Unrated));
                }))
            .child(control(if s.practise.restart.is_some() { "Retry" } else { "Back 8 bars" },
                "undo", false, "coach-rew8", retry));
    }
    if rec.is_some() {
        bar = bar.child(control("Flag", "star", false, "coach-flag", |s| {
            record_manual_event(s, Deck::One, "mark", 1.0);
            s.practise.live_coach = Some(("Flag saved for review".into(), AttemptRating::Unrated));
        }));
    }
    bar.child(control("AV", "visualize", s.practise.projector.is_some(), "toggle-av", toggle_projector))
        .child(control("Pads", "grid", s.practise.show_controls, "toggle-pads",
            |s| s.practise.show_controls = !s.practise.show_controls))
        .child(clickable(row().h(30.0).px(12.0).gap(8.0).center_y().radius(5.0)
            .fill(if rec.is_some() { rb_red().alpha(0.2) } else { rb_ctrl() })
            .child(el().size(9.0, 9.0).radius(if rec.is_some() { 1.0 } else { 5.0 }).fill(rb_red()))
            .child(text(rec.map_or_else(|| "Record".to_owned(), |t| format!("Stop  {}", format_mmss(t))))
                .font(TextStyle::new(12.0, 650.0).features("'tnum' 1")).color(rb_ink())),
            if rec.is_some() { "Stop recording" } else { "Record take" }, "coach-rec-take", |s| {
                if s.practise.active_attempt.is_some() { stop_take(s); } else { start_take(s); }
            }))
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

fn crate_browser(s: &State, k: &Kit) -> El {
    let total_tracks = s.data.as_ref().map_or(0, |d| d.tracks.len());
    let playlists = s.data.as_ref().map_or(&[][..], |d| d.playlists.as_slice());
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
            "Queue",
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
    for (kind, group) in [(PlaylistKind::Playlist, "Playlists"), (PlaylistKind::Smart, "Smart lists"), (PlaylistKind::History, "History")] {
        let mut entries = playlists.iter().filter(|p| p.kind == kind && p.count > 0).peekable();
        if entries.peek().is_none() { continue; }
        tree = tree.child(text(group).font(TextStyle::new(11.5, 650.0)).color(rb_dim()).px(8.0).mt(12.0));
        for playlist in entries {
            let pid = playlist.id;
            tree = tree.child(tree_item(
                &playlist.name, playlist.count, s.practise.crate_tab == CrateTab::Playlist(pid),
                format!("crate-tree-pl-{pid}"), move |s| {
                    s.practise.crate_tab = CrateTab::Playlist(pid);
                    s.practise.selected_row = 0;
                },
            ));
        }
    }

    let left_pane = col()
        .w(184.0)
        .min_h(0.0)
        .fill(rb_bg())
        .scroll(ScrollSpec::default())
        .child(tree);

    let right_body = if s.practise.crate_tab == CrateTab::YourTakes {
        takes_table(s)
    } else {
        let name = match s.practise.crate_tab {
            CrateTab::Playlist(id) => playlists.iter().find(|p| p.id == id).map_or("Playlist", |p| p.name.as_str()),
            CrateTab::HeadphoneCues => "Queue",
            _ => "Collection",
        };
        col().grow(1.0).min_h(0.0)
            .child(row().h(40.0).px(12.0).gap(8.0).center_y().fill(rb_panel())
                .child(text(name).font(TextStyle::new(14.0, 650.0)).color(rb_ink()).truncate().grow(1.0))
                .child(TextInput::new(&s.practise.crate_search)
                    .label("Search this crate").placeholder("Search title or artist").height(28.0)
                    .on_edit(|s: &mut State| &mut s.practise.crate_search)
                    .on_change(|s: &mut State, _| s.practise.selected_row = 0)
                    .build(k).key("crate-search").w(224.0))
                .children((!s.practise.crate_search.text.is_empty()).then(|| clickable(
                    el().size(24.0,24.0).center().child(icon("x",14.0,rb_sec())),
                    "Clear search", "clear-crate-search", |s| {
                        s.practise.crate_search = TextEdit::default();
                        s.practise.selected_row = 0;
                    }))))
            .child(track_table(s))
    };

    let right_pane = col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(0.0)
        .fill(rb_bg())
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
                    text("Choose Record to save a take.")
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
                                        text("Load tracks")
                                            .font(TextStyle::new(10.5, 700.0))
                                            .color(Color::WHITE),
                                    ),
                                "Load tracks",
                                format!("take-retry-{attempt_id}"),
                                move |s| {
                                    s.request(move |db| db.get_attempt(attempt_id), |s, result| match result {
                                        Ok(Some((take, events))) => sequence::replay(s, &take, &events, false),
                                        Ok(None) => s.notice = Some("Take unavailable".into()),
                                        Err(err) => s.notice = Some(err),
                                    });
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
    let perform = s.tab == Tab::Perform;
    let height = if perform { 58.0 } else { 40.0 };
    let header = row()
        .h(28.0)
        .px(12.0)
        .gap(12.0)
        .center_y()
        .fill(rb_panel())
        .border_sides([0.0, 0.0, 1.0, 0.0], rb_line())
        .child(text("Deck").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(36.0))
        .child(text("Preview").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(132.0))
        .child(el().w(if perform { 38.0 } else { 24.0 }))
        .child(text("Artist").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.0).min_w(0.0))
        .child(text("Track Title").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).grow(1.4).min_w(0.0))
        .child(text("BPM").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(54.0))
        .child(text("Key").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(42.0))
        .child(text("Load").font(TextStyle::new(11.0, 600.0)).color(rb_dim()).w(56.0));

    let ids = Arc::new(crate_track_ids(s));
    let count = ids.len();
    let body = if count == 0 {
        let msg = if !perform && !s.practise.crate_search.text.is_empty() {
            "No tracks match"
        } else if s.practise.crate_tab == CrateTab::HeadphoneCues {
            "Click + on a track to add it to the queue."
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
                        height,
                        move |_: &State, i| format!("crate-row-{i}").into(),
                        move |s: &State, i| {
                            let id = ids_for_row[i];
                            let (title, artist, bpm, key, _) = track_meta(s, Some(id));
                            let on_d1 = s.practise.deck_tracks[0] == Some(id);
                            let on_d2 = s.practise.deck_tracks[1] == Some(id);
                            let selected = s.practise.selected_row == i;
                            let is_cued = s.practise.headphone_cues.contains(&id);
                            let deck_label = if on_d1 {
                                "1"
                            } else if on_d2 {
                                "2"
                            } else {
                                if is_cued { "−" } else { "+" }
                            };
                            let text_col = rb_ink();
                            let deck_col = if on_d1 {
                                srgb_color(93, 190, 255)
                            } else if on_d2 {
                                srgb_color(255, 133, 98)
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
                                .h(height)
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
                                    format!("{} {title}", if is_cued { "Remove from queue" } else { "Queue" }),
                                    format!("crate-cue-{id}"),
                                    move |s| {
                                        if let Some(pos) =
                                            s.practise.headphone_cues.iter().position(|x| *x == id)
                                        {
                                            s.practise.headphone_cues.remove(pos);
                                        } else {
                                            s.practise.headphone_cues.push(id);
                                        }
                                    },
                                ))
                                .child(mini_wave(wave))
                                .child(cover(s, id, if perform { 38.0 } else { 24.0 }))
                                .child(
                                    text(artist)
                                        .font(TextStyle::new(if perform { 15.0 } else { 12.0 }, 500.0))
                                        .color(text_col)
                                        .truncate()
                                        .grow(1.0)
                                        .min_w(0.0),
                                )
                                .child(
                                    text(title)
                                        .font(TextStyle::new(if perform { 16.0 } else { 13.0 }, 650.0))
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
                                            move |s| { load_deck(s, Deck::One, id, None); },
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
                                            move |s| { load_deck(s, Deck::Two, id, None); },
                                        )),
                                )
                        },
                    ),
            )
    };

    col()
        .grow(1.0)
        .min_h(0.0)
        .fill(rb_bg())
        .child(header)
        .child(body)
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let snap = current_snapshot(s);
    let lane = |deck: Deck| {
        let d = &snap.decks[deck.index()];
        let id = d.track_id.or(s.practise.deck_tracks[deck.index()]);
        let analysis = id.and_then(|i| s.practise.deck_analyses.get(&i).cloned());
        let pcm = s.practise.engine.as_ref().map(|e| e.deck_pcm(deck));
        let bpm = id.and_then(|i| s.facts.get(&i)?.bpm).unwrap_or(d.bpm);
        zoomed_wave_lane(analysis, pcm, s.practise.spectra[deck.index()].clone(), d.position_sec, bpm, 96.0, s.practise.wave_bars)
    };
    let wave_well = col().w_full().fill(rb_black())
        .shrink().min_h(49.0)
        .key("deck-waves")
        .on_wheel(move |s: &mut State, e, _| {
            s.practise.wave_bars = (s.practise.wave_bars * (f64::from(e.dy) * 0.005).exp()).clamp(1.0, 8.0);
            true
        })
        .on_double_press(|s: &mut State| s.practise.wave_bars = 2.0)
        .child(lane(Deck::One))
        .child(el().w_full().h(1.0).fill(rb_hi()))
        .child(lane(Deck::Two));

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
        .scroll(ScrollSpec::default())
        .fill(rb_black())
        .child(coach_strip(s, &snap))
        .children(s.practise.run.as_ref().filter(|_| s.tab == Tab::Practise).map(|run| run.strip(s)))
        .child(wave_well)
        .child(decks)
        .child(if learn::challenge::guided(s) {
            learn::challenge::guide(s, &snap)
        } else if s.tab == Tab::Perform {
            track_table(s).min_h(86.0)
        } else {
            crate_browser(s, k).min_h(108.0)
        })
}
