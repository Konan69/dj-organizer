use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use actions::{LiveStateReader, UiCommand};
use audio::live::{LiveDeckEngine, LiveDeckSnapshot, LiveEngineSnapshot, LiveTrackLoad, TEMPO_RANGES};
use backend::analysis::Analysis;
use backend::loudness_gain::AutoGain;
use backend::practice::{
    Attempt, AttemptEvent, AttemptMode, NewAttempt, NewAttemptEvent,
};
use backend::Id;
use midi::{Deck, EqBand, Flx4Event, Flx4Status};
use rune::Tx;
use serde_json::{Value, json};

use crate::agent::DeckContext;
use crate::views::{learn, set};
use crate::{State, Tab, keys, switch_tab};

use super::layout::{BrowserList, DecksMessage, JumpSize, KeyFmt, MsgTone, PopoverKind};
use super::theme::{format_mmss, format_pitch_pct};
use super::{ActiveTake, SessionMode};

pub(super) const PLAYHEAD_TICK: Duration = Duration::from_millis(33);
pub(super) const LIVE_PUBLISH_INTERVAL: Duration = Duration::from_millis(120);
const RECENT_CONTROLS: usize = 64;
const CONTROL_MERGE_MS: u64 = 500;

pub(super) struct SharedLiveState(pub(super) Arc<Mutex<Value>>);

impl LiveStateReader for SharedLiveState {
    fn read(&self) -> Option<Value> {
        Some(self.0.lock().unwrap().clone())
    }
}

pub(super) fn build_live_json(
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
        "tempo_range": d.tempo_range,
        "key_lock": d.key_lock,
        "cue_sec": d.cue_sec,
        "loop_bars": d.loop_bars,
        "loop_beats": d.loop_beats,
        "loop_active": d.loop_active,
        "sync_enabled": d.sync_enabled,
        "is_master": d.is_master,
        "eq": d.eq,
        "cfx": d.cfx,
        "fader": d.fader,
        "trim": d.trim,
        "headphone_cue": d.headphone_cue,
        "echo_send": d.echo_send,
        "echo_level": d.echo_level,
        "eq_kills": d.eq_kills,
        "stems_ready": d.stems_ready,
        "stem_gains": d.stem_gains,
        "stem_mutes": d.stem_mutes,
        "key_shift_semitones": d.key_shift_semitones,
        "hot_cues": d.hot_cues,
    })
}

pub(crate) fn ensure_engine(s: &mut State) -> &mut LiveDeckEngine {
    s.practise.engine.get_or_insert_with(LiveDeckEngine::new)
}

pub(crate) fn current_snapshot(s: &State) -> LiveEngineSnapshot {
    s.practise
        .engine
        .as_ref()
        .map_or_else(LiveEngineSnapshot::default, LiveDeckEngine::snapshot)
}

pub(crate) fn flx4_connected(s: &State) -> bool {
    s.practise.flx4_status.connected
}

pub(crate) fn recording_secs(s: &State) -> Option<f64> {
    let active = s.practise.active_attempt.as_ref();
    let audio_rec = s
        .practise
        .engine
        .as_ref()
        .map(LiveDeckEngine::snapshot)
        .filter(|snap| snap.recording)
        .map(|snap| snap.recorded_secs);
    match (audio_rec, active) {
        (Some(secs), Some(take)) => Some(secs.max(take.started_instant.elapsed().as_secs_f64())),
        (Some(secs), None) => Some(secs),
        (None, Some(take)) => Some(take.started_instant.elapsed().as_secs_f64()),
        (None, None) => None,
    }
}

pub(crate) fn beat_fx(s: &State) -> Option<f32> {
    s.practise.engine.as_ref()?.beat_fx()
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
    s.practise
        .attempts
        .iter()
        .find(|attempt| attempt.ended_at.is_some())
}

pub(super) fn publish_live_state(s: &mut State) {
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
        || snap.recording
        || s.practise.active_attempt.is_some())
    .then(Instant::now);
}

pub(super) fn set_msg(s: &mut State, text: impl Into<String>, tone: MsgTone) {
    s.practise.message = DecksMessage {
        text: text.into(),
        tone,
    };
}

pub(super) fn save_prefs(s: &State) {
    if let Some(backend) = &s.backend {
        s.practise.prefs.save(backend.data_dir());
    }
}

pub(super) fn load_prefs_once(s: &mut State) {
    if s.practise.prefs_loaded {
        return;
    }
    if let Some(backend) = &s.backend {
        s.practise.prefs = super::layout::DecksPrefs::load(backend.data_dir());
        s.practise.prefs_loaded = true;
    }
}

pub(super) fn track_meta(
    s: &State,
    id: Option<Id>,
) -> (String, String, Option<f64>, Option<String>, f64) {
    let Some(id) = id else {
        return (String::new(), String::new(), None, None, 0.0);
    };
    let track = s
        .data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == id));
    let facts = s.facts.get(&id);
    let title = track.map_or_else(|| format!("Track {id}"), |t| t.name().to_owned());
    let artist = track.and_then(|t| t.artist.clone()).unwrap_or_default();
    let bpm = facts.and_then(|f| f.bpm);
    let key = facts.and_then(|f| f.key.clone());
    let dur = track.and_then(|t| t.duration).unwrap_or(0.0);
    (title, artist, bpm, key, dur)
}

pub(super) fn master_deck_index(s: &State, snap: &LiveEngineSnapshot) -> Option<usize> {
    let playing: Vec<usize> = (0..2)
        .filter(|&i| snap.decks[i].track_id.or(s.practise.deck_tracks[i]).is_some() && snap.decks[i].playing)
        .collect();
    if let Some(&i) = playing.iter().find(|&&i| !snap.decks[i].sync_enabled) {
        return Some(i);
    }
    if let Some(&i) = playing.first() {
        return Some(i);
    }
    (0..2).find(|&i| snap.decks[i].track_id.or(s.practise.deck_tracks[i]).is_some())
}

pub(super) fn effective_bpm(s: &State, snap: &LiveEngineSnapshot, idx: usize) -> f64 {
    let d = &snap.decks[idx];
    let id = d.track_id.or(s.practise.deck_tracks[idx]);
    let base = if d.bpm > 0.0 {
        d.bpm
    } else {
        id.and_then(|i| s.facts.get(&i)?.bpm).unwrap_or(0.0)
    };
    base * d.rate
}

pub(super) fn base_bpm(s: &State, snap: &LiveEngineSnapshot, idx: usize) -> f64 {
    let d = &snap.decks[idx];
    let id = d.track_id.or(s.practise.deck_tracks[idx]);
    if d.bpm > 0.0 {
        d.bpm
    } else {
        id.and_then(|i| s.facts.get(&i)?.bpm).unwrap_or(0.0)
    }
}

pub(super) fn deck_current_key(s: &State, snap: &LiveEngineSnapshot, idx: usize) -> Option<keys::Camelot> {
    let d = &snap.decks[idx];
    let id = d.track_id.or(s.practise.deck_tracks[idx])?;
    let raw = s.facts.get(&id)?.key.as_deref()?;
    let base = keys::parse(Some(raw))?;
    let rate_st = if d.key_lock || d.rate <= 0.0 {
        0
    } else {
        (12.0 * d.rate.log2()).round() as i32
    };
    let shift = d.key_shift_semitones.round() as i32 + rate_st;
    Some(base.shift(shift))
}

pub(super) fn format_key(camelot: keys::Camelot, fmt: KeyFmt) -> String {
    match fmt {
        KeyFmt::Camelot => camelot.label(),
        KeyFmt::Musical => camelot.musical_label().to_owned(),
    }
}

pub(super) fn deck_pitch_text(d: &LiveDeckSnapshot) -> String {
    format_pitch_pct(d.pitch_percent)
}

pub(super) fn next_set_track(s: &State, snap: &LiveEngineSnapshot) -> Option<(Id, Option<Id>)> {
    let draft = set::draft(s).filter(|d| !d.track_ids.is_empty())?;
    let master = master_deck_index(s, snap);
    let cur_idx = master
        .and_then(|i| snap.decks[i].track_id.or(s.practise.deck_tracks[i]))
        .filter(|id| draft.track_ids.contains(id))
        .or_else(|| {
            (0..2)
                .filter_map(|i| snap.decks[i].track_id.or(s.practise.deck_tracks[i]))
                .find(|id| draft.track_ids.contains(id))
        });
    let next_pos = cur_idx
        .and_then(|id| draft.track_ids.iter().position(|&t| t == id).map(|p| p + 1))
        .unwrap_or(0);
    let next_id = *draft.track_ids.get(next_pos)?;
    Some((next_id, cur_idx))
}

pub(crate) fn connect_controller(s: &mut State) {
    if !s.practise.flx4_status.connected
        && let Ok(status) = s.practise.flx4.connect_auto()
    {
        s.practise.flx4_status = status;
    }
}

pub(super) fn auto_load_initial_pair(s: &mut State) {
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
            let preset = tr.and_then(|t| t.preset).map(|p| p.label().to_owned());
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
        load_deck_inner(s, Deck::One, first, None, true);
        if let Some(second) = second {
            load_deck_inner(s, Deck::Two, second, None, true);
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
                s.practise.attempts = attempts
                    .into_iter()
                    .filter(|a| a.ended_at.is_some())
                    .collect();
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

pub(super) fn ensure_analysis(s: &mut State, track_id: Id) {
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
    let Some(a) = s.practise.deck_analyses.get(&id).cloned() else {
        return;
    };
    let bpm = s
        .facts
        .get(&id)
        .and_then(|f| f.bpm)
        .or_else(|| a.beats.first().map(|beat| beat.bpm));
    ensure_engine(s).apply_analysis(deck, bpm, &a.cues);
    for (index, cue) in current_snapshot(s).decks[deck.index()]
        .hot_cues
        .into_iter()
        .enumerate()
    {
        s.practise.flx4.send_led(midi::Flx4Led::Pad {
            deck,
            mode: midi::PadMode::HotCue,
            index: index as u8,
            on: cue.is_some(),
        });
    }
}

pub(super) fn load_deck(s: &mut State, deck: Deck, track_id: Id, cue_sec: Option<f64>) -> bool {
    load_deck_inner(s, deck, track_id, cue_sec, false)
}

pub(super) fn load_deck_keep(s: &mut State, deck: Deck, track_id: Id, cue_sec: Option<f64>) -> bool {
    load_deck_inner(s, deck, track_id, cue_sec, true)
}

fn load_deck_inner(
    s: &mut State,
    deck: Deck,
    track_id: Id,
    cue_sec: Option<f64>,
    keep: bool,
) -> bool {
    let snap = current_snapshot(s);
    if !keep && snap.decks[deck.index()].playing {
        set_msg(s, format!("Deck {} is playing", deck.number()), MsgTone::Warn);
        return false;
    }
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
        set_msg(
            s,
            format!("Deck {} couldn't load this track", deck.number()),
            MsgTone::Warn,
        );
        return false;
    };
    let load = LiveTrackLoad {
        track_id,
        path,
        bpm,
        duration_sec: duration,
        cue_sec: cue,
        gain_linear,
    };
    if let Err(err) = ensure_engine(s).load_deck(deck, load) {
        set_msg(s, format!("Deck {}: {err}", deck.number()), MsgTone::Warn);
        return false;
    }
    s.player.pause();
    let other_deck = if deck == Deck::One { Deck::Two } else { Deck::One };
    let other_was_sync = snap.decks[other_deck.index()].sync_enabled
        && snap.decks[other_deck.index()].track_id.is_some();
    if other_was_sync {
        ensure_engine(s).set_sync(other_deck, false);
        ensure_engine(s).set_sync(deck, true);
    } else if snap.decks[deck.index()].sync_enabled {
        ensure_engine(s).set_sync(deck, true);
    }

    if !keep {
        learn::challenge::end(s);
        s.practise.restart = None;
        s.practise.run = None;
        s.practise.review_take = None;
        set_msg(s, "", MsgTone::Neutral);
    }
    let i = deck.index();
    s.practise.deck_tracks[i] = Some(track_id);
    s.practise.stems_loading[i] = false;
    s.practise.deck_ui[i].cue_tag.clear();
    let pcm = ensure_engine(s).deck_pcm(deck);
    if s.practise.deck_tracks[1 - i] == Some(track_id) {
        s.practise.spectra[i] = s.practise.spectra[1 - i].clone();
    } else {
        s.practise.spectra[i] = None;
        s.request(
            move |_| {
                let mut eq = audio::eq::Isolator::new(audio::DEFAULT_SAMPLE_RATE);
                let mut envelope = [0.0f32; 3];
                let bands: Vec<_> = pcm
                    .chunks(audio::DEFAULT_SAMPLE_RATE as usize / 1000)
                    .map(|block| {
                        let mut energy = [0.0f32; 3];
                        for &sample in block {
                            for (bin, [l, r]) in energy.iter_mut().zip(eq.split(sample)) {
                                *bin += l * l + r * r;
                            }
                        }
                        for j in 0..3 {
                            let rms = (energy[j] / (2 * block.len()) as f32).sqrt();
                            envelope[j] = rms.max(envelope[j] * [0.88, 0.76, 0.56][j]);
                        }
                        envelope
                    })
                    .collect();
                Ok(Arc::new(bands))
            },
            move |s, result| {
                if let Ok(bands) = result {
                    for (id, spectrum) in
                        s.practise.deck_tracks.iter().zip(&mut s.practise.spectra)
                    {
                        if *id == Some(track_id) {
                            *spectrum = Some(bands.clone());
                        }
                    }
                }
            },
        );
    }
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
    if !load_deck_keep(s, Deck::One, deck1, cues[0]) {
        return false;
    }
    if let Some(deck2) = deck2 {
        if !load_deck_keep(s, Deck::Two, deck2, cues[1]) {
            return false;
        }
        if cues.iter().any(Option::is_some) {
            s.practise.restart = Some(current_snapshot(s).decks.map(|d| (d.position_sec, false)));
        }
    }
    if !s.practise.active_preset.is_empty() {
        let txt = format!("{}   /   {} bars", s.practise.active_preset, s.practise.active_bars);
        set_msg(s, txt, MsgTone::Neutral);
    }
    publish_live_state(s);
    true
}

pub(crate) fn load_and_open(s: &mut State, deck: Deck, track: Id, cue_sec: Option<f64>) {
    s.practise.auto_loaded = true;
    switch_tab(s, Tab::Practise);
    load_deck(s, deck, track, cue_sec);
}

pub(super) fn request_deck_stems(s: &mut State, deck: Deck, track_id: Id) {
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
                    set_msg(s, format!("Stems unavailable: {err}"), MsgTone::Warn);
                }
            }
        },
    );
}

// High-level DJ controls used across UI modules and keyboard shortcuts
pub(super) fn toggle_play(s: &mut State, deck: Deck) {
    let snap = current_snapshot(s).decks[deck.index()];
    if snap.track_id.is_none() {
        return;
    }
    if snap.position_sec >= snap.duration_sec - 0.01 && snap.duration_sec > 0.1 {
        ensure_engine(s).seek(deck, 0.0);
    }
    apply_control(s, Flx4Event::PlayPause { deck, pressed: true });
}

pub(super) fn cdj_cue(s: &mut State, deck: Deck) {
    let snap = current_snapshot(s).decks[deck.index()];
    if snap.track_id.is_none() {
        return;
    }
    if !snap.playing {
        s.practise.deck_ui[deck.index()].cue_tag.clear();
    }
    ensure_engine(s).cdj_cue(deck);
    record_manual_event(s, deck, "pause", 0.0);
    publish_live_state(s);
}

pub(super) fn set_cue_here(s: &mut State, deck: Deck) {
    let pos = current_snapshot(s).decks[deck.index()].position_sec;
    ensure_engine(s).set_cue(deck, pos);
    s.practise.deck_ui[deck.index()].cue_tag.clear();
    publish_live_state(s);
}

pub(super) fn set_cue_point(s: &mut State, deck: Deck, sec: f64, tag: String) {
    ensure_engine(s).set_cue(deck, sec);
    s.practise.deck_ui[deck.index()].cue_tag = tag;
    publish_live_state(s);
}

pub(super) fn jump_to_cue(s: &mut State, deck: Deck) {
    ensure_engine(s).jump_to_cue(deck);
    publish_live_state(s);
}

pub(super) fn toggle_sync(s: &mut State, deck: Deck) {
    let snap = current_snapshot(s);
    if snap.decks.iter().any(|d| d.bpm <= 0.0) {
        set_msg(s, "Tempo sync needs a BPM on both decks", MsgTone::Warn);
        return;
    }
    let next = !snap.decks[deck.index()].sync_enabled;
    ensure_engine(s).set_sync(deck, next);
    publish_live_state(s);
}

pub(super) fn set_tempo_range(s: &mut State, deck: Deck, range: f32) {
    ensure_engine(s).set_tempo_range(deck, range);
    publish_live_state(s);
}

pub(super) fn nudge_tempo(s: &mut State, deck: Deck, delta_pct: f32) {
    let cur = current_snapshot(s).decks[deck.index()];
    if cur.track_id.is_none() {
        return;
    }
    ensure_engine(s).set_pitch_percent(deck, cur.pitch_percent + delta_pct);
    publish_live_state(s);
}

pub(super) fn reset_tempo(s: &mut State, deck: Deck) {
    ensure_engine(s).set_pitch(deck, 0.0);
    publish_live_state(s);
}

pub(super) fn set_target_bpm(s: &mut State, deck: Deck, target: f64) {
    let snap = current_snapshot(s);
    let base = base_bpm(s, &snap, deck.index());
    if base <= 0.0 || !target.is_finite() || target <= 20.0 {
        return;
    }
    let pct = ((target / base - 1.0) * 100.0) as f32;
    let cur_range = snap.decks[deck.index()].tempo_range;
    if pct.abs() > cur_range {
        let widened = TEMPO_RANGES
            .iter()
            .copied()
            .find(|&r| r >= pct.abs() - 1e-4)
            .unwrap_or(75.0);
        ensure_engine(s).set_tempo_range(deck, widened);
    }
    ensure_engine(s).set_pitch_percent(deck, pct);
    publish_live_state(s);
}

pub(super) fn scale_track_bpm(s: &mut State, deck: Deck, factor: f64) {
    let snap = current_snapshot(s);
    let base = base_bpm(s, &snap, deck.index());
    if base <= 0.0 {
        return;
    }
    let next = (base * factor).clamp(40.0, 300.0);
    ensure_engine(s).set_deck_bpm(deck, next);
    publish_live_state(s);
}

pub(super) fn tap_track_bpm(s: &mut State, deck: Deck) {
    let now = Instant::now();
    let taps = &mut s.practise.deck_ui[deck.index()].taps;
    taps.retain(|t| now.duration_since(*t) < Duration::from_secs(8));
    if taps
        .last()
        .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2))
    {
        taps.clear();
    }
    taps.push(now);
    if taps.len() >= 4 {
        let span = now.duration_since(taps[0]).as_secs_f64();
        if span > 0.2 {
            let bpm = (60.0 * (taps.len() - 1) as f64 / span).clamp(40.0, 300.0);
            ensure_engine(s).set_deck_bpm(deck, bpm);
            publish_live_state(s);
        }
    }
}

pub(super) fn toggle_key_lock(s: &mut State, deck: Deck) {
    let next = !current_snapshot(s).decks[deck.index()].key_lock;
    ensure_engine(s).set_key_lock(deck, next);
    publish_live_state(s);
}

pub(super) fn set_key_lock(s: &mut State, deck: Deck, enabled: bool) {
    ensure_engine(s).set_key_lock(deck, enabled);
    publish_live_state(s);
}

pub(super) fn shift_key(s: &mut State, deck: Deck, delta: i32) {
    let cur = current_snapshot(s).decks[deck.index()].key_shift_semitones.round() as i32;
    let next = (cur + delta).clamp(-12, 12) as f32;
    ensure_engine(s).set_key_shift(deck, next);
    publish_live_state(s);
}

pub(super) fn set_key_shift(s: &mut State, deck: Deck, semitones: f32) {
    ensure_engine(s).set_key_shift(deck, semitones.clamp(-12.0, 12.0));
    publish_live_state(s);
}

pub(super) fn suggested_key_shift(s: &State, deck: Deck) -> Option<i8> {
    let idx = deck.index();
    let mine = s.practise.deck_tracks[idx].and_then(|id| s.facts.get(&id)?.key.as_deref())?;
    let other = s.practise.deck_tracks[1 - idx].and_then(|id| s.facts.get(&id)?.key.as_deref())?;
    backend::analysis::camelot_key_shift(other, mine)
}

pub(super) fn toggle_loop(s: &mut State, deck: Deck) {
    let cur = current_snapshot(s).decks[deck.index()];
    if cur.track_id.is_none() {
        return;
    }
    ensure_engine(s).set_loop_beats(deck, cur.loop_beats, !cur.loop_active);
    publish_live_state(s);
}

pub(super) fn loop_half(s: &mut State, deck: Deck) {
    ensure_engine(s).halve_loop(deck);
    publish_live_state(s);
}

pub(super) fn loop_double(s: &mut State, deck: Deck) {
    ensure_engine(s).double_loop(deck);
    publish_live_state(s);
}

pub(super) fn loop_beats_toggle(s: &mut State, deck: Deck, beats: f32) {
    let cur = current_snapshot(s).decks[deck.index()];
    if cur.loop_active && (cur.loop_beats - beats).abs() < 0.05 {
        ensure_engine(s).set_loop_beats(deck, beats, false);
    } else {
        ensure_engine(s).set_loop_beats(deck, beats, true);
    }
    publish_live_state(s);
}

pub(super) fn loop_in(s: &mut State, deck: Deck) {
    ensure_engine(s).set_loop_in(deck);
    publish_live_state(s);
}

pub(super) fn loop_out(s: &mut State, deck: Deck) {
    ensure_engine(s).set_loop_out(deck);
    publish_live_state(s);
}

pub(super) fn jump_step(s: &mut State, deck: Deck, forward: bool) {
    let snap = current_snapshot(s);
    let d = &snap.decks[deck.index()];
    let Some(tid) = d.track_id.or(s.practise.deck_tracks[deck.index()]) else {
        return;
    };
    match s.practise.deck_ui[deck.index()].jump {
        JumpSize::Beats(n) => {
            let signed = if forward { f64::from(n) } else { -f64::from(n) };
            ensure_engine(s).jump_beats(deck, signed);
        }
        JumpSize::Phrase => {
            if let Some(a) = s.practise.deck_analyses.get(&tid).filter(|a| !a.phrases.is_empty()) {
                let pos = d.position_sec;
                let cur_i = a
                    .phrases
                    .iter()
                    .position(|p| pos < p.end)
                    .unwrap_or(a.phrases.len() - 1);
                let target = if forward {
                    if cur_i + 1 < a.phrases.len() {
                        a.phrases[cur_i + 1].start
                    } else {
                        d.position_sec
                    }
                } else if pos - a.phrases[cur_i].start > 1.0 || cur_i == 0 {
                    a.phrases[cur_i].start
                } else {
                    a.phrases[cur_i - 1].start
                };
                ensure_engine(s).seek(deck, target);
            } else {
                let signed = if forward { 32.0 } else { -32.0 };
                ensure_engine(s).jump_beats(deck, signed);
            }
        }
    }
    publish_live_state(s);
}

pub(super) fn jump_beats(s: &mut State, deck: Deck, beats: f64) {
    ensure_engine(s).jump_beats(deck, beats);
    publish_live_state(s);
}

pub(super) fn hot_cue_press(s: &mut State, deck: Deck, slot: usize, clear: bool) {
    if clear {
        ensure_engine(s).clear_hot_cue(deck, slot);
        s.practise.flx4.send_led(midi::Flx4Led::Pad {
            deck,
            mode: midi::PadMode::HotCue,
            index: slot as u8,
            on: false,
        });
        publish_live_state(s);
        return;
    }
    let cur = current_snapshot(s).decks[deck.index()];
    if cur.track_id.is_none() {
        return;
    }
    if let Some(target) = cur.hot_cues.get(slot).copied().flatten() {
        ensure_engine(s).seek(deck, target);
        ensure_engine(s).set_playing(deck, true);
        record_manual_event(s, deck, "play", 1.0);
    } else {
        ensure_engine(s).set_hot_cue(deck, slot, cur.position_sec);
        s.practise.flx4.send_led(midi::Flx4Led::Pad {
            deck,
            mode: midi::PadMode::HotCue,
            index: slot as u8,
            on: true,
        });
    }
    publish_live_state(s);
}

pub(super) fn solo_stem(s: &mut State, deck: Deck, stem_idx: usize) {
    let cur = current_snapshot(s).decks[deck.index()].stem_mutes;
    let already_solo = !cur[stem_idx] && (0..4).all(|i| i == stem_idx || cur[i]);
    let engine = ensure_engine(s);
    for i in 0..4 {
        let want_mute = if already_solo { false } else { i != stem_idx };
        if engine.snapshot().decks[deck.index()].stem_mutes[i] != want_mute {
            engine.toggle_stem_mute(deck, i);
        }
    }
    publish_live_state(s);
}

pub(super) fn all_stems_on(s: &mut State, deck: Deck) {
    let engine = ensure_engine(s);
    for i in 0..4 {
        if engine.snapshot().decks[deck.index()].stem_mutes[i] {
            engine.toggle_stem_mute(deck, i);
        }
    }
    publish_live_state(s);
}

pub(super) fn set_start(s: &mut State) {
    let decks = current_snapshot(s).decks;
    s.practise.restart = Some(decks.map(|d| (d.position_sec, d.playing)));
    set_msg(
        s,
        format!(
            "Start saved    1   {}     2   {}",
            format_mmss(decks[0].position_sec),
            format_mmss(decks[1].position_sec)
        ),
        MsgTone::Neutral,
    );
}

pub(super) fn flag_take(s: &mut State) {
    if let Some(active) = &mut s.practise.active_attempt {
        active.flags += 1;
    }
    record_manual_event(s, Deck::One, "mark", 1.0);
    set_msg(s, "Flag saved for review", MsgTone::Neutral);
}

pub(super) fn active_flags(s: &State) -> usize {
    s.practise.active_attempt.as_ref().map_or(0, |a| a.flags)
}

pub(super) fn toggle_recording(s: &mut State) {
    if s.practise.active_attempt.is_some() {
        stop_take(s);
    } else {
        start_take(s);
    }
}

pub(super) fn export_run_sheet(s: &mut State) {
    set::export_run_sheet(s);
    s.practise.sheet_saved_until = Some(Instant::now() + Duration::from_millis(2400));
}

pub(super) fn sheet_saved_active(s: &State) -> bool {
    s.practise
        .sheet_saved_until
        .is_some_and(|t| Instant::now() < t)
}

pub(crate) fn retry(s: &mut State) {
    learn::challenge::restart(s);
    if learn::challenge::guided(s) {
        let active = current_snapshot(s).decks[0];
        if active.loop_active {
            ensure_engine(s).set_loop_bars(Deck::One, active.loop_bars, false);
            s.practise.flx4.send_led(midi::Flx4Led::LoopActive {
                deck: Deck::One,
                on: false,
            });
        }
    }
    if s.practise.restart.is_none()
        && current_snapshot(s)
            .decks
            .iter()
            .any(|d| d.track_id.is_some() && d.bpm <= 0.0)
    {
        set_msg(s, "Analyze the tracks first or use Set start", MsgTone::Warn);
        return;
    }
    let targets = s.practise.restart.unwrap_or_else(|| {
        current_snapshot(s).decks.map(|d| {
            (
                (d.position_sec - 8.0 * 240.0 / d.bpm.max(1.0)).max(0.0),
                d.playing,
            )
        })
    });
    for deck in [Deck::One, Deck::Two] {
        let (position, playing) = targets[deck.index()];
        let engine = ensure_engine(s);
        engine.seek(deck, position);
        engine.set_playing(deck, playing);
        s.practise
            .flx4
            .send_led(midi::Flx4Led::Play { deck, on: playing });
    }
    publish_live_state(s);
}

pub(super) fn toggle_projector(s: &mut State) {
    if s.practise.projector.is_some() {
        s.practise.stop_projector();
        return;
    }
    if s.mcp_http.is_none() {
        set_msg(s, "AV needs the live deck connection", MsgTone::Warn);
        return;
    }
    let launch = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe).arg("--av").spawn()
    });
    match launch {
        Ok(child) => s.practise.projector = Some(child),
        Err(error) => set_msg(s, format!("Couldn't open AV: {error}"), MsgTone::Warn),
    }
}

pub(super) fn toggle_queue(s: &mut State, track_id: Id) {
    if let Some(pos) = s.practise.headphone_cues.iter().position(|&id| id == track_id) {
        s.practise.headphone_cues.remove(pos);
    } else {
        s.practise.headphone_cues.push(track_id);
    }
}

pub(crate) fn open_playlist(s: &mut State, id: Id) {
    s.player.pause();
    learn::challenge::end(s);
    s.practise.auto_loaded = true;
    s.practise.browser.list = BrowserList::Playlist(id);
    s.practise.browser.search = rune::TextEdit::default();
    s.practise.browser.filter_key = false;
    s.practise.browser.filter_bpm = false;
    s.practise.browser.filter_vibes.clear();
    s.practise.browser.sort_col = None;
    s.practise.browser.selected_id = None;
    s.practise.browser.selected_row = 0;
    s.practise.popover = None;
    switch_tab(s, Tab::Practise);
}

pub(super) fn jump_to_next_in_set(s: &mut State) {
    let snap = current_snapshot(s);
    let Some((next_id, _)) = next_set_track(s, &snap) else {
        return;
    };
    s.practise.browser.list = BrowserList::Set;
    s.practise.browser.search = rune::TextEdit::default();
    s.practise.browser.filter_key = false;
    s.practise.browser.filter_bpm = false;
    s.practise.browser.filter_vibes.clear();
    s.practise.browser.sort_col = None;
    s.practise.browser.selected_id = Some(next_id);
    s.practise.popover = None;
}

pub(crate) fn apply_command(s: &mut State, cmd: UiCommand) {
    match cmd {
        UiCommand::RecordAttempt { recording } => {
            if recording {
                start_take(s);
            } else {
                stop_take(s);
            }
        }
        UiCommand::DeckLoad {
            deck,
            track,
            cue_sec,
        } => {
            if let Some(deck) = Deck::from_number(deck) {
                load_deck_keep(s, deck, track, cue_sec);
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
                    record_manual_event(
                        s,
                        deck,
                        if play { "play" } else { "pause" },
                        if play { 1.0 } else { 0.0 },
                    );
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

pub(super) fn record_manual_event(s: &mut State, deck: Deck, kind: &str, value: f64) {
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

pub(super) fn record_crossfader_event(s: &mut State, value: f64) {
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
    let elapsed = snap.recorded_secs.max(active.started_instant.elapsed().as_secs_f64());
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
        Flx4Event::PlayPause { deck, pressed: true }
        | Flx4Event::Pad {
            deck,
            mode: midi::PadMode::HotCue,
            pressed: true,
            ..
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
            push(
                &mut active.events,
                deck.number(),
                "eq_low",
                if snap.decks[deck.index()].eq_kills[0] {
                    0.0
                } else {
                    f64::from(value)
                },
            );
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

pub(super) fn start_take(s: &mut State) {
    if s.practise.active_attempt.is_some() {
        return;
    }
    let snap = current_snapshot(s);
    let Some(backend) = &s.backend else {
        set_msg(s, "Open your library to record takes", MsgTone::Warn);
        return;
    };
    let directory = backend.data_dir().join("takes");
    set_msg(s, "", MsgTone::Neutral);
    let bpm = snap.decks[0].bpm;
    let from_track = s.practise.deck_tracks[0];
    let to_track = s.practise.deck_tracks[1];
    let mode = if learn::challenge::guided(s) {
        AttemptMode::Drill
    } else if s.practise.run.is_some() {
        AttemptMode::RunThrough
    } else {
        s.practise.session_mode.attempt_mode()
    };
    let mut initial_events = Vec::new();
    let set_id = if let Some(run) = s.practise.run.as_ref().filter(|_| s.tab == Tab::Practise) {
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
        started_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs() as i64,
        started_instant: now,
        from_track,
        to_track,
        set_id,
        mode,
        bpm,
        flags: 0,
        events: initial_events,
        last_sample: now,
    });
    publish_live_state(s);
}

pub(super) fn stop_take(s: &mut State) {
    let Some(mut active) = s.practise.active_attempt.take() else {
        return;
    };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = active.directory.join(format!("take-{ts}.wav"));
    let elapsed = match ensure_engine(s).stop_capture_to_wav(&path) {
        Ok(seconds) => seconds.max(active.started_instant.elapsed().as_secs_f64()),
        Err(err) => {
            set_msg(s, format!("Take wasn't saved. {err}"), MsgTone::Warn);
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
        move |s, result| match result {
            Ok(saved) => {
                learn::challenge::saved_take(s, &saved);
                if studio_take
                    && s.practise.active_attempt.is_none()
                    && s.practise.run.as_ref().map(|r| &r.set_id) == saved.set_id.as_ref()
                    && s.practise.deck_tracks == [saved.from_track_id, saved.to_track_id]
                {
                    s.practise.review_take = Some(saved.id);
                }
                set_msg(s, "Take saved in Learn", MsgTone::Good);
                refresh_attempts(s);
                learn::refresh_attempts(s);
            }
            Err(err) => set_msg(s, err, MsgTone::Warn),
        },
    );
    publish_live_state(s);
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn note_recent_control(s: &mut State, event: Flx4Event, snap: &LiveEngineSnapshot) {
    let now = unix_ms();
    let control = serde_json::to_value(event).unwrap_or_default();
    let same_control = |a: &Value, b: &Value| {
        a.as_object().zip(b.as_object()).is_some_and(|(a, b)| {
            a.len() == b.len()
                && a.iter()
                    .all(|(k, v)| matches!(k.as_str(), "value" | "delta") || b.get(k) == Some(v))
        })
    };
    let decks: Vec<Value> = snap
        .decks
        .iter()
        .zip(s.practise.deck_tracks)
        .enumerate()
        .map(|(i, (d, track))| {
            json!({
                "deck": i + 1,
                "track_id": d.track_id.or(track),
                "playing": d.playing,
                "position_sec": d.position_sec,
                "bpm": (d.bpm > 0.0).then_some(d.bpm),
            })
        })
        .collect();
    let recording_sec = snap.recording.then_some(snap.recorded_secs);
    let recent = &mut s.practise.recent_controls;
    if let Some(last) = recent.back_mut()
        && same_control(&last["control"], &control)
        && last["last_unix_ms"]
            .as_u64()
            .is_some_and(|t| now.saturating_sub(t) <= CONTROL_MERGE_MS)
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

pub(super) fn apply_control(s: &mut State, event: Flx4Event) {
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
            Ok(None) => {
                tx.wake_after(LIVE_PUBLISH_INTERVAL);
            }
            result => {
                s.practise.projector = None;
                if !matches!(result, Ok(Some(status)) if status.success()) {
                    set_msg(s, "AV stopped unexpectedly", MsgTone::Warn);
                }
                changed = true;
            }
        }
    }
    if let Some(until) = s.practise.sheet_saved_until {
        if Instant::now() >= until {
            s.practise.sheet_saved_until = None;
            changed = true;
        } else {
            tx.wake_after(until.saturating_duration_since(Instant::now()));
        }
    }

    let events = s.practise.flx4.poll_events();
    if !events.is_empty() {
        changed = true;
        let ids = super::browser::visible_track_ids(s);
        for event in events {
            match event {
                Flx4Event::BrowsePush { pressed: true } if learn::challenge::guided(s) => retry(s),
                Flx4Event::BrowseEncoder { delta } if !ids.is_empty() => {
                    let next = (s.practise.browser.selected_row as isize + isize::from(delta))
                        .clamp(0, ids.len().saturating_sub(1) as isize)
                        as usize;
                    s.practise.browser.selected_row = next;
                    s.practise.browser.selected_id = ids.get(next).copied();
                }
                Flx4Event::LoadDeck { deck } => {
                    if let Some(&track_id) = ids.get(s.practise.browser.selected_row) {
                        load_deck(s, deck, track_id, None);
                    }
                }
                _ => apply_control(s, event),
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
        let elapsed = snap
            .recorded_secs
            .max(active.started_instant.elapsed().as_secs_f64());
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
                value: if d.eq_kills[0] {
                    0.0
                } else {
                    f64::from(d.eq[0])
                },
                extra: None,
            });
        }
    }

    let midi_changed = changed;
    if any_playing {
        if let Some(clip) = &mut s.learn.playback
            && clip.playing()
        {
            clip.pause();
        }
        s.player.pause();
    }
    if flx4_connected(s) {
        tx.wake_after(PLAYHEAD_TICK);
    }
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

pub(super) fn toggle_popover(s: &mut State, kind: PopoverKind) {
    if s.practise.popover.as_ref() == Some(&kind) {
        s.practise.popover = None;
    } else {
        if let PopoverKind::Tempo(deck) = kind {
            let snap = current_snapshot(s);
            let bpm = effective_bpm(s, &snap, deck.index());
            let txt = if bpm > 0.0 {
                format!("{bpm:.2}")
            } else {
                String::new()
            };
            s.practise.deck_ui[deck.index()].bpm_input = rune::TextEdit::new(&txt);
        }
        s.practise.popover = Some(kind);
    }
}

pub(super) fn close_popover(s: &mut State) {
    s.practise.popover = None;
}

pub(super) fn section_at<'a>(analysis: &'a Analysis, pos: f64) -> Option<(usize, &'a backend::analysis::AnalysisPhrase)> {
    if analysis.phrases.is_empty() {
        return None;
    }
    for (i, p) in analysis.phrases.iter().enumerate() {
        if pos < p.end {
            return Some((i, p));
        }
    }
    analysis.phrases.last().map(|p| (analysis.phrases.len() - 1, p))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(matches!(
            s.practise.flx4.sent_leds(),
            [
                midi::Flx4Led::Play {
                    deck: Deck::One,
                    on: true
                },
                midi::Flx4Led::Play {
                    deck: Deck::Two,
                    on: false
                }
            ]
        ));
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
        apply_control(
            &mut s,
            Flx4Event::PlayPause {
                deck: Deck::One,
                pressed: true,
            },
        );
        let live = s.practise.live_state_shared.lock().unwrap().clone();
        let recent = live["recent_controls"].as_array().unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(
            recent[0]["control"],
            json!({"kind": "channel_fader", "deck": "one", "value": 0.9f32})
        );
        assert_eq!(recent[0]["count"], 3);
        assert_eq!(recent[1]["control"]["kind"], "play_pause");
        assert_eq!(recent[1]["decks"][0]["playing"], true);
        assert_eq!(recent[1]["recording_sec"], Value::Null);
        assert!(
            live["now_unix_ms"].as_u64().unwrap() >= recent[1]["at_unix_ms"].as_u64().unwrap()
        );
    }
}
