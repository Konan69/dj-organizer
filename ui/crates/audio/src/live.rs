use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use backend::Id as TrackId;
use midi::{Deck, EqBand, Flx4Event, Flx4Led, PadMode};
use serde::{Deserialize, Serialize};
use triple_buffer::{Input, Output, triple_buffer};

use crate::DEFAULT_SAMPLE_RATE;
use crate::decode::decode_pcm;
use crate::output::Output as AudioOutput;

mod capture;
mod render;
#[cfg(test)]
mod tests;

use capture::Capture;
pub use capture::take_peaks;
pub use render::LiveMixer;

const SAMPLE_RATE: f64 = DEFAULT_SAMPLE_RATE as f64;
const DECKS: [Deck; 2] = [Deck::One, Deck::Two];
pub const TEMPO_RANGES: [f32; 8] = [4.0, 6.0, 8.0, 10.0, 16.0, 25.0, 50.0, 75.0];
pub const LOOP_BEATS_STEPS: [f32; 8] = [0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoutingMode {
    Split4Ch,
    StereoDownmix,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LiveDeckSnapshot {
    pub track_id: Option<TrackId>,
    pub playing: bool,
    pub position_sec: f64,
    pub duration_sec: f64,
    pub bpm: f64,
    pub rate: f64,
    pub pitch_percent: f32,
    pub tempo_range: f32,
    pub key_lock: bool,
    pub cue_sec: f64,
    pub loop_range: Option<(f64, f64)>,
    pub loop_bars: u8,
    pub loop_beats: f32,
    pub loop_pending_in: Option<f64>,
    pub loop_active: bool,
    pub loop_repeated: bool,
    pub sync_enabled: bool,
    pub is_master: bool,
    pub eq: [f32; 3],
    pub cfx: f32,
    pub fader: f32,
    pub trim: f32,
    pub headphone_cue: bool,
    pub echo_send: bool,
    pub echo_level: f32,
    pub eq_kills: [bool; 3],
    /// Live 4-stem gains (`[bass, drums, harmonic, vocals]`, 0.0..1.0).
    pub stem_gains: [f32; 4],
    /// Live 4-stem mutes (`[bass, drums, harmonic, vocals]`).
    pub stem_mutes: [bool; 4],
    /// Whether separated 4-stem buffers are loaded on this deck.
    pub stems_ready: bool,
    /// Live pitch transposition in semitones (`-12.0..=+12.0`, 0.0 = off).
    pub key_shift_semitones: f32,
    pub hot_cues: [Option<f64>; 8],
    pub peak_level: f32,
}

impl Default for LiveDeckSnapshot {
    fn default() -> Self {
        Self {
            track_id: None,
            playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            bpm: 0.0,
            rate: 1.0,
            pitch_percent: 0.0,
            tempo_range: 10.0,
            key_lock: true,
            cue_sec: 0.0,
            loop_range: None,
            loop_bars: 8,
            loop_beats: 4.0,
            loop_pending_in: None,
            loop_active: false,
            loop_repeated: false,
            sync_enabled: false,
            is_master: false,
            eq: [0.5, 0.5, 0.5],
            cfx: 0.5,
            fader: 1.0,
            trim: 0.5,
            headphone_cue: false,
            echo_send: false,
            echo_level: 0.0,
            eq_kills: [false; 3],
            stem_gains: [1.0; 4],
            stem_mutes: [false; 4],
            stems_ready: false,
            key_shift_semitones: 0.0,
            hot_cues: [None; 8],
            peak_level: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LiveEngineSnapshot {
    pub decks: [LiveDeckSnapshot; 2],
    pub crossfader: f32,
    pub master_cue: bool,
    pub headphone_mix: f32,
    pub headphone_level: f32,
    pub master_level: f32,
    pub routing: RoutingMode,
    pub recording: bool,
    pub recorded_secs: f64,
}

impl Default for LiveEngineSnapshot {
    fn default() -> Self {
        let mut deck_one = LiveDeckSnapshot::default();
        deck_one.is_master = true;
        deck_one.loop_bars = 32;
        Self {
            decks: [deck_one, LiveDeckSnapshot::default()],
            crossfader: 0.5,
            master_cue: false,
            headphone_mix: 0.5,
            headphone_level: 0.85,
            master_level: 0.85,
            routing: RoutingMode::StereoDownmix,
            recording: false,
            recorded_secs: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LiveTrackLoad {
    pub track_id: TrackId,
    pub path: PathBuf,
    pub bpm: Option<f64>,
    pub duration_sec: f64,
    pub cue_sec: f64,
    pub gain_linear: f32,
}

#[derive(Clone, Copy, Default)]
struct Progress {
    frame: f64,
    position_revision: u64,
    playing: bool,
    play_revision: u64,
    peak: f32,
    loop_repeated: bool,
}

#[derive(Clone)]
struct DeckControl {
    pcm: Arc<Vec<[f32; 2]>>,
    /// Optional separated 4-stem buffers (`[bass, drums, harmonic, vocals]`) resampled to 48 kHz.
    stems: Option<Arc<[Vec<[f32; 2]>; 4]>>,
    gain: f32,
    track_revision: u64,
    position_revision: u64,
    hard_seek: bool,
    play_revision: u64,
    pitch: f32,
    held: bool,
    loop_in: Option<f64>,
    shot: Option<(f64, f64)>,
    shot_revision: u64,
}

impl Default for DeckControl {
    fn default() -> Self {
        Self {
            pcm: Arc::default(),
            stems: None,
            gain: 1.0,
            track_revision: 0,
            position_revision: 0,
            hard_seek: false,
            play_revision: 0,
            pitch: 0.0,
            held: false,
            loop_in: None,
            shot: None,
            shot_revision: 0,
        }
    }
}

#[derive(Clone, Default)]
struct LiveControls {
    snapshot: LiveEngineSnapshot,
    decks: [DeckControl; 2],
    beat_fx: bool,
    beat_fx_level: f32,
}

pub struct LiveDeckEngine {
    controls: LiveControls,
    input: Input<LiveControls>,
    feedback: Mutex<Output<[Progress; 2]>>,
    split: Arc<AtomicBool>,
    output: AudioOutput,
    capture: Capture,
}

impl LiveDeckEngine {
    pub fn new() -> Self {
        let (mut engine, mixer) = Self::offline();
        engine.output = AudioOutput::start_live(mixer, Arc::clone(&engine.split));
        engine
    }

    pub fn offline() -> (Self, LiveMixer) {
        let mut controls = LiveControls::default();
        controls.beat_fx_level = 0.5;
        let (input, output) = triple_buffer(&controls);
        let (progress, feedback) = triple_buffer(&[Progress::default(); 2]);
        let (capture, writer) = Capture::new();
        (
            Self {
                controls,
                input,
                feedback: Mutex::new(feedback),
                split: Arc::new(AtomicBool::new(false)),
                output: AudioOutput::default(),
                capture,
            },
            LiveMixer::new(output, progress, writer),
        )
    }

    pub fn load_deck(&mut self, deck: Deck, track: LiveTrackLoad) -> Result<()> {
        let pcm = decode_pcm(&track.path)?;
        anyhow::ensure!(!pcm.is_empty(), "The file contains no audio frames");
        anyhow::ensure!(track.cue_sec < pcm.len() as f64 / SAMPLE_RATE, "Cue is past the end of the track");
        self.install(
            deck,
            track.track_id,
            pcm,
            track.bpm.unwrap_or_default(),
            track.cue_sec,
            track.gain_linear,
        );
        Ok(())
    }

    pub fn load_pcm(&mut self, deck: Deck, track_id: TrackId, stereo_48k: Vec<[f32; 2]>, bpm: f64) {
        self.install(deck, track_id, stereo_48k, bpm, 0.0, 1.0);
    }

    fn install(
        &mut self,
        deck: Deck,
        track: TrackId,
        pcm: Vec<[f32; 2]>,
        bpm: f64,
        cue: f64,
        gain: f32,
    ) {
        let i = deck.index();
        let control = &mut self.controls.decks[i];
        let state = &mut self.controls.snapshot.decks[i];
        state.track_id = Some(track);
        state.duration_sec = pcm.len() as f64 / SAMPLE_RATE;
        state.bpm = if bpm.is_finite() && bpm > 0.0 {
            bpm
        } else {
            0.0
        };
        state.cue_sec = cue.clamp(0.0, state.duration_sec);
        state.position_sec = state.cue_sec;
        state.playing = false;
        state.loop_range = None;
        state.loop_pending_in = None;
        state.loop_active = false;
        state.peak_level = 0.0;
        state.stem_gains = [1.0; 4];
        state.stem_mutes = [false; 4];
        state.stems_ready = false;
        state.key_shift_semitones = 0.0;
        state.echo_send = false;
        state.echo_level = 0.0;
        control.pcm = Arc::new(pcm);
        control.stems = None;
        control.gain = gain;
        control.pitch = 0.0;
        control.track_revision += 1;
        control.position_revision += 1;
        control.play_revision += 1;
        control.shot_revision += 1;
        state.hot_cues = [None; 8];
        control.loop_in = None;
        control.shot = None;
        self.publish();
    }

    pub fn apply_analysis(&mut self, deck: Deck, bpm: Option<f64>, cues: &[backend::analysis::Cue]) {
        let state = &mut self.controls.snapshot.decks[deck.index()];
        if let Some(bpm) = bpm.filter(|b| b.is_finite() && *b > 0.0) {
            state.bpm = bpm;
        }
        for cue in cues {
            if cue.kind == backend::analysis::CueKind::Hot
                && let Some(index @ 1..=8) = cue.index
                && (0.0..state.duration_sec).contains(&cue.time)
            {
                state.hot_cues[usize::from(index - 1)] = Some(cue.time);
            }
        }
        self.publish();
    }

    pub fn set_playing(&mut self, deck: Deck, playing: bool) {
        let i = deck.index();
        self.controls.snapshot.decks[i].playing = playing && !self.controls.decks[i].pcm.is_empty();
        self.controls.decks[i].play_revision += 1;
        self.publish();
    }

    pub fn toggle_play(&mut self, deck: Deck) {
        let playing = !self.deck_state(deck).playing;
        self.set_playing(deck, playing);
    }

    pub fn cue(&mut self, deck: Deck) {
        let state = &mut self.controls.snapshot.decks[deck.index()];
        state.playing = false;
        let cue = state.cue_sec;
        self.controls.decks[deck.index()].play_revision += 1;
        self.seek(deck, cue);
    }

    pub fn set_cue(&mut self, deck: Deck, sec: f64) {
        let i = deck.index();
        let dur = self.controls.snapshot.decks[i].duration_sec;
        self.controls.snapshot.decks[i].cue_sec = sec.clamp(0.0, dur);
        self.publish();
    }

    pub fn jump_to_cue(&mut self, deck: Deck) {
        let cue = self.controls.snapshot.decks[deck.index()].cue_sec;
        self.seek(deck, cue);
    }

    pub fn cdj_cue(&mut self, deck: Deck) {
        let state = self.deck_state(deck);
        if state.track_id.is_none() {
            return;
        }
        if state.playing {
            self.cue(deck);
        } else {
            self.set_cue(deck, state.position_sec);
        }
    }

    pub fn set_hot_cue(&mut self, deck: Deck, slot: usize, sec: f64) {
        if slot >= 8 {
            return;
        }
        let i = deck.index();
        let dur = self.controls.snapshot.decks[i].duration_sec;
        self.controls.snapshot.decks[i].hot_cues[slot] = Some(sec.clamp(0.0, dur));
        self.publish();
    }

    pub fn clear_hot_cue(&mut self, deck: Deck, slot: usize) {
        if slot >= 8 {
            return;
        }
        self.controls.snapshot.decks[deck.index()].hot_cues[slot] = None;
        self.publish();
    }

    pub fn seek(&mut self, deck: Deck, seconds: f64) {
        let i = deck.index();
        let state = &mut self.controls.snapshot.decks[i];
        state.position_sec = seconds.clamp(0.0, state.duration_sec);
        if state
            .loop_range
            .is_some_and(|(start, end)| !(start..end).contains(&state.position_sec))
        {
            state.loop_active = false;
        }
        self.controls.decks[i].position_revision += 1;
        self.controls.decks[i].hard_seek = true;
        self.publish();
    }

    fn nudge_position(&mut self, deck: Deck, delta_sec: f64) {
        let i = deck.index();
        let current = self.deck_state(deck);
        let target = if let Some((start, end)) = current.loop_range.filter(|_| current.loop_active)
        {
            let span = (end - start).max(1e-6);
            start + (current.position_sec + delta_sec - start).rem_euclid(span)
        } else {
            (current.position_sec + delta_sec).clamp(0.0, current.duration_sec)
        };
        self.controls.snapshot.decks[i].position_sec = target;
        self.controls.decks[i].position_revision += 1;
        self.controls.decks[i].hard_seek = false;
        self.publish();
    }

    pub fn jump_bars(&mut self, deck: Deck, bars: i32) {
        self.jump_beats(deck, f64::from(bars) * 4.0);
    }

    pub fn jump_beats(&mut self, deck: Deck, beats: f64) {
        let state = self.deck_state(deck);
        if state.bpm <= 0.0 {
            return;
        }
        self.seek(deck, state.position_sec + beats * 60.0 / state.bpm);
    }

    pub fn set_loop_bars(&mut self, deck: Deck, bars: u8, active: bool) {
        let bars = bars.max(1);
        self.set_loop_beats(deck, f32::from(bars) * 4.0, active);
    }

    pub fn set_loop_beats(&mut self, deck: Deck, beats: f32, active: bool) {
        let i = deck.index();
        let current = self.deck_state(deck);
        let beats = beats.clamp(0.25, 128.0);
        self.controls.snapshot.decks[i].loop_beats = beats;
        self.controls.snapshot.decks[i].loop_bars = (beats / 4.0).round().clamp(1.0, 64.0) as u8;
        self.controls.snapshot.decks[i].loop_pending_in = None;
        self.controls.decks[i].loop_in = None;
        if active && current.bpm > 0.0 {
            let start = current
                .loop_range
                .filter(|_| current.loop_active)
                .map_or(current.position_sec, |range| range.0);
            let span = f64::from(beats) * 60.0 / current.bpm;
            let start = start.min((current.duration_sec - 0.05).max(0.0));
            self.set_loop(deck, start, start + span);
        } else {
            self.controls.snapshot.decks[i].loop_active = false;
            self.publish();
        }
    }

    pub fn set_loop_in(&mut self, deck: Deck) {
        let i = deck.index();
        let pos = self.deck_state(deck).position_sec;
        self.controls.decks[i].loop_in = Some(pos);
        self.controls.snapshot.decks[i].loop_pending_in = Some(pos);
        self.publish();
    }

    pub fn set_loop_out(&mut self, deck: Deck) {
        let i = deck.index();
        let pos = self.deck_state(deck).position_sec;
        if let Some(start) = self.controls.decks[i].loop_in {
            self.controls.decks[i].loop_in = None;
            self.controls.snapshot.decks[i].loop_pending_in = None;
            if pos > start + 0.05 {
                let bpm = self.controls.snapshot.decks[i].bpm;
                if bpm > 0.0 {
                    let beats = ((pos - start) * bpm / 60.0) as f32;
                    self.controls.snapshot.decks[i].loop_beats = beats.clamp(0.25, 128.0);
                    self.controls.snapshot.decks[i].loop_bars =
                        (beats / 4.0).round().clamp(1.0, 64.0) as u8;
                }
                self.set_loop(deck, start, pos);
            } else {
                self.publish();
            }
        }
    }

    pub fn halve_loop(&mut self, deck: Deck) {
        let cur = self.deck_state(deck);
        let next = (cur.loop_beats * 0.5).max(0.25);
        self.set_loop_beats(deck, next, cur.loop_active);
    }

    pub fn double_loop(&mut self, deck: Deck) {
        let cur = self.deck_state(deck);
        let next = (cur.loop_beats * 2.0).min(32.0);
        self.set_loop_beats(deck, next, cur.loop_active);
    }

    fn set_loop(&mut self, deck: Deck, start: f64, end: f64) {
        let state = &mut self.controls.snapshot.decks[deck.index()];
        let end = end.min(state.duration_sec);
        state.loop_range = (end > start).then_some((start, end));
        state.loop_active = state.loop_range.is_some();
        self.publish();
    }

    pub fn set_eq(&mut self, deck: Deck, low: f32, mid: f32, high: f32) {
        self.controls.snapshot.decks[deck.index()].eq = [low, mid, high].map(unit);
        self.publish();
    }

    pub fn set_cfx(&mut self, deck: Deck, value: f32) {
        self.controls.snapshot.decks[deck.index()].cfx = unit(value);
        self.publish();
    }

    pub fn set_fader(&mut self, deck: Deck, value: f32) {
        self.controls.snapshot.decks[deck.index()].fader = unit(value);
        self.publish();
    }

    pub fn set_trim(&mut self, deck: Deck, value: f32) {
        self.controls.snapshot.decks[deck.index()].trim = unit(value);
        self.publish();
    }

    pub fn set_crossfader(&mut self, value: f32) {
        self.controls.snapshot.crossfader = unit(value);
        self.publish();
    }

    pub fn set_headphone_cue(&mut self, deck: Deck, enabled: bool) {
        self.controls.snapshot.decks[deck.index()].headphone_cue = enabled;
        self.publish();
    }

    pub fn set_headphone_mix(&mut self, mix: f32) {
        self.controls.snapshot.headphone_mix = unit(mix);
        self.publish();
    }

    pub fn set_echo(&mut self, deck: Deck, enabled: bool) {
        self.controls.snapshot.decks[deck.index()].echo_send = enabled;
        self.publish();
    }

    pub fn set_echo_level(&mut self, deck: Deck, value: f32) {
        self.controls.snapshot.decks[deck.index()].echo_level = unit(value);
        self.publish();
    }

    pub fn set_key_lock(&mut self, deck: Deck, enabled: bool) {
        self.controls.snapshot.decks[deck.index()].key_lock = enabled;
        self.publish();
    }

    pub fn set_tempo_range(&mut self, deck: Deck, range: f32) {
        let i = deck.index();
        let range = range.clamp(4.0, 75.0);
        self.controls.snapshot.decks[i].tempo_range = range;
        if self.controls.snapshot.decks[i].sync_enabled
            && self.controls.snapshot.decks[i].pitch_percent.abs() > range
        {
            self.controls.snapshot.decks[i].sync_enabled = false;
        }
        self.controls.decks[i].pitch = self.controls.decks[i].pitch.clamp(-range, range);
        self.publish();
    }

    pub fn set_pitch(&mut self, deck: Deck, norm: f32) {
        let i = deck.index();
        let range = self.controls.snapshot.decks[i].tempo_range;
        self.controls.snapshot.decks[i].sync_enabled = false;
        self.controls.decks[i].pitch = norm.clamp(-1.0, 1.0) * range;
        self.publish();
    }

    pub fn set_pitch_percent(&mut self, deck: Deck, pct: f32) {
        let i = deck.index();
        let pct = pct.clamp(-75.0, 75.0);
        let cur_range = self.controls.snapshot.decks[i].tempo_range;
        if pct.abs() > cur_range {
            let widened = TEMPO_RANGES
                .iter()
                .copied()
                .find(|&r| r >= pct.abs())
                .unwrap_or(75.0);
            self.controls.snapshot.decks[i].tempo_range = widened;
        }
        self.controls.snapshot.decks[i].sync_enabled = false;
        self.controls.decks[i].pitch = pct;
        self.publish();
    }

    pub fn set_deck_bpm(&mut self, deck: Deck, bpm: f64) {
        if !bpm.is_finite() || bpm < 20.0 || bpm > 400.0 {
            return;
        }
        self.controls.snapshot.decks[deck.index()].bpm = bpm;
        self.publish();
    }

    pub fn set_master(&mut self, deck: Deck) {
        let i = deck.index();
        let decks = &mut self.controls.snapshot.decks;
        decks[i].is_master = true;
        decks[1 - i].is_master = false;
        decks[i].sync_enabled = false;
        self.publish();
    }

    pub fn set_sync(&mut self, deck: Deck, enabled: bool) {
        let i = deck.index();
        let decks = &mut self.controls.snapshot.decks;
        let enabled = enabled && decks.iter().all(|d| d.bpm > 0.0);
        decks[i].sync_enabled = enabled;
        if enabled && decks[i].is_master && decks[1 - i].track_id.is_some() {
            decks[1 - i].sync_enabled = false;
            decks[i].is_master = false;
            decks[1 - i].is_master = true;
        }
        self.publish();
    }

    pub fn set_eq_kill(&mut self, deck: Deck, band: usize, muted: bool) {
        if let Some(slot) = self.controls.snapshot.decks[deck.index()]
            .eq_kills
            .get_mut(band)
        {
            *slot = muted;
            self.publish();
        }
    }

    /// Install separated 4-stem buffers (`[bass, drums, harmonic, vocals]`) on a deck.
    /// Resamples cleanly from `stem_sample_rate` (e.g. 44.1 kHz) to match `DEFAULT_SAMPLE_RATE` (48 kHz)
    /// so stem mixing stays sample-accurate and allocation-free on the real-time audio thread.
    pub fn set_deck_stems(
        &mut self,
        deck: Deck,
        track_id: TrackId,
        stem_sample_rate: u32,
        stems: [Vec<[f32; 2]>; 4],
    ) {
        let i = deck.index();
        if self.controls.snapshot.decks[i].track_id != Some(track_id) {
            return;
        }
        let target_len = self.controls.decks[i].pcm.len();
        let aligned = if stem_sample_rate == DEFAULT_SAMPLE_RATE && stems[0].len() == target_len {
            stems
        } else {
            let ratio = f64::from(stem_sample_rate) / SAMPLE_RATE;
            stems.map(|buf| {
                if buf.is_empty() || target_len == 0 {
                    return vec![[0.0; 2]; target_len];
                }
                let last = buf.len() - 1;
                (0..target_len)
                    .map(|idx| {
                        let pos = idx as f64 * ratio;
                        let lo = (pos.floor() as usize).min(last);
                        let hi = (lo + 1).min(last);
                        let frac = (pos - lo as f64) as f32;
                        [
                            buf[lo][0] + frac * (buf[hi][0] - buf[lo][0]),
                            buf[lo][1] + frac * (buf[hi][1] - buf[lo][1]),
                        ]
                    })
                    .collect()
            })
        };
        self.controls.decks[i].stems = Some(Arc::new(aligned));
        self.controls.snapshot.decks[i].stems_ready = true;
        self.publish();
    }

    pub fn set_stem_gain(&mut self, deck: Deck, stem_idx: usize, gain: f32) {
        if let Some(slot) = self.controls.snapshot.decks[deck.index()]
            .stem_gains
            .get_mut(stem_idx)
        {
            *slot = unit(gain);
            self.publish();
        }
    }

    pub fn toggle_stem_mute(&mut self, deck: Deck, stem_idx: usize) {
        if let Some(slot) = self.controls.snapshot.decks[deck.index()]
            .stem_mutes
            .get_mut(stem_idx)
        {
            *slot = !*slot;
            self.publish();
        }
    }

    pub fn set_key_shift(&mut self, deck: Deck, semitones: f32) {
        self.controls.snapshot.decks[deck.index()].key_shift_semitones =
            semitones.clamp(-12.0, 12.0);
        self.publish();
    }

    pub fn apply_flx4(&mut self, event: Flx4Event) -> Vec<Flx4Led> {
        use Flx4Event::*;

        let led = match event {
            PlayPause {
                deck,
                pressed: true,
            } => {
                self.toggle_play(deck);
                Some(Flx4Led::Play {
                    deck,
                    on: self.deck_state(deck).playing,
                })
            }
            Cue { deck, pressed } => {
                if pressed {
                    self.cue(deck);
                }
                return vec![
                    Flx4Led::Cue { deck, on: pressed },
                    Flx4Led::Play {
                        deck,
                        on: self.deck_state(deck).playing,
                    },
                ];
            }
            BeatSync {
                deck,
                pressed: true,
            } => {
                let on = !self.deck_state(deck).sync_enabled;
                self.set_sync(deck, on);
                Some(Flx4Led::BeatSync { deck, on: self.deck_state(deck).sync_enabled })
            }
            HeadphoneCue {
                deck,
                pressed: true,
            } => {
                let on = !self.deck_state(deck).headphone_cue;
                self.set_headphone_cue(deck, on);
                Some(Flx4Led::HeadphoneCue { deck, on })
            }
            MasterCue { pressed: true } => {
                self.controls.snapshot.master_cue ^= true;
                self.publish();
                Some(Flx4Led::MasterCue {
                    on: self.controls.snapshot.master_cue,
                })
            }
            ChannelFader { deck, value } => {
                self.set_fader(deck, value);
                None
            }
            Crossfader { value } => {
                self.set_crossfader(value);
                None
            }
            Eq { deck, band, value } => {
                let index = match band {
                    EqBand::Low => 0,
                    EqBand::Mid => 1,
                    EqBand::High => 2,
                };
                self.controls.snapshot.decks[deck.index()].eq[index] = unit(value);
                self.publish();
                None
            }
            Trim { deck, value } => {
                self.controls.snapshot.decks[deck.index()].trim = unit(value);
                self.publish();
                None
            }
            Cfx { deck, value } => {
                self.set_cfx(deck, value);
                None
            }
            TempoFader { deck, value } => {
                self.set_pitch(deck, value);
                None
            }
            JogTouch { deck, touched } => {
                self.controls.decks[deck.index()].held = touched;
                self.publish();
                None
            }
            JogTurn {
                deck,
                delta,
                touched,
            } => {
                let step = if touched { 0.003 } else { 0.0005 };
                self.nudge_position(deck, f64::from(delta) * step);
                None
            }
            LoopIn {
                deck,
                pressed: true,
            } => {
                self.set_loop_in(deck);
                None
            }
            LoopOut {
                deck,
                pressed: true,
            } => {
                self.set_loop_out(deck);
                Some(self.loop_led(deck))
            }
            LoopToggle {
                deck,
                pressed: true,
            } => {
                let state = self.deck_state(deck);
                if !state.loop_active
                    && let Some((start, end)) = state.loop_range
                {
                    self.set_loop(deck, start, end);
                } else {
                    self.set_loop_bars(deck, state.loop_bars, !state.loop_active);
                }
                Some(self.loop_led(deck))
            }
            LoopHalve { deck } | LoopDouble { deck } => {
                let state = self.deck_state(deck);
                let halve = matches!(event, LoopHalve { .. });
                let bars = if halve {
                    state.loop_bars / 2
                } else {
                    state.loop_bars.saturating_mul(2)
                }
                .max(1);
                if let Some((start, end)) = state.loop_range.filter(|_| state.loop_active) {
                    self.controls.snapshot.decks[deck.index()].loop_bars = bars;
                    let factor = if halve { 0.5 } else { 2.0 };
                    self.set_loop(deck, start, start + (end - start) * factor);
                } else {
                    self.set_loop_bars(deck, bars, false);
                }
                Some(self.loop_led(deck))
            }
            Pad {
                deck,
                mode,
                index,
                pressed,
            } => return self.pad(deck, mode, index, pressed),
            BeatFxToggle { pressed: true } => {
                self.controls.beat_fx ^= true;
                self.publish();
                Some(Flx4Led::BeatFx {
                    on: self.controls.beat_fx,
                })
            }
            BeatFxLevel { value } => {
                self.controls.beat_fx_level = unit(value);
                self.publish();
                None
            }
            HeadphoneMix { value } => {
                self.set_headphone_mix(value);
                None
            }
            HeadphoneLevel { value } => {
                self.controls.snapshot.headphone_level = unit(value);
                self.publish();
                None
            }
            MasterLevel { value } => {
                self.controls.snapshot.master_level = unit(value);
                self.publish();
                None
            }
            LoadDeck { .. }
            | BrowseEncoder { .. }
            | BrowsePush { .. }
            | PlayPause { pressed: false, .. }
            | BeatSync { pressed: false, .. }
            | HeadphoneCue { pressed: false, .. }
            | MasterCue { pressed: false }
            | LoopIn { pressed: false, .. }
            | LoopOut { pressed: false, .. }
            | LoopToggle { pressed: false, .. }
            | BeatFxToggle { pressed: false } => None,
        };
        led.into_iter().collect()
    }

    fn pad(&mut self, deck: Deck, mode: PadMode, index: u8, pressed: bool) -> Vec<Flx4Led> {
        if index >= 8 {
            return Vec::new();
        }
        let i = deck.index();
        let slot = usize::from(index);
        let state = self.deck_state(deck);
        if state.bpm <= 0.0 && mode != PadMode::HotCue {
            return Vec::new();
        }
        let beat = 60.0 / state.bpm;
        let mut leds = Vec::new();
        let on = match mode {
            PadMode::HotCue => {
                if !pressed || state.track_id.is_none() {
                    return leds;
                }
                if let Some(cue) = state.hot_cues[slot] {
                    self.seek(deck, cue);
                    self.set_playing(deck, true);
                    leds.push(Flx4Led::Play { deck, on: true });
                } else {
                    self.controls.snapshot.decks[i].hot_cues[slot] = Some(state.position_sec);
                }
                true
            }
            PadMode::BeatLoop if pressed => {
                let beats = [0.125, 0.25, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0][slot];
                self.set_loop(deck, state.position_sec, state.position_sec + beats * beat);
                leds.push(self.loop_led(deck));
                self.controls.snapshot.decks[i].loop_active
            }
            PadMode::BeatLoop => return leds,
            PadMode::BeatJump => {
                if pressed {
                    let beats = [-16.0, -8.0, -4.0, -1.0, 1.0, 4.0, 8.0, 16.0][slot];
                    self.seek(deck, state.position_sec + beats * beat);
                }
                pressed
            }
            PadMode::Sampler => {
                if pressed && state.track_id.is_some() {
                    let control = &mut self.controls.decks[i];
                    let start =
                        state.hot_cues[slot].unwrap_or(state.cue_sec + f64::from(index) * beat);
                    let end = (start + beat).min(state.duration_sec);
                    if start >= end {
                        return leds;
                    }
                    control.shot = Some((start * SAMPLE_RATE, end * SAMPLE_RATE));
                    control.shot_revision += 1;
                    self.publish();
                }
                pressed && state.track_id.is_some()
            }
        };
        leds.push(Flx4Led::Pad {
            deck,
            mode,
            index,
            on,
        });
        leds
    }

    fn loop_led(&self, deck: Deck) -> Flx4Led {
        Flx4Led::LoopActive {
            deck,
            on: self.controls.snapshot.decks[deck.index()].loop_active,
        }
    }

    fn publish(&mut self) {
        let decks = &mut self.controls.snapshot.decks;
        let lead = usize::from(decks[1].is_master);
        let follower = 1 - lead;
        let rates = self
            .controls
            .decks
            .each_ref()
            .map(|deck| 1.0 + f64::from(deck.pitch) / 100.0);
        if decks.iter().any(|d| d.bpm <= 0.0) {
            decks[follower].sync_enabled = false;
        }
        decks[lead].rate = rates[lead];
        decks[follower].rate = if decks[follower].sync_enabled {
            let mut target = decks[lead].bpm * rates[lead] / decks[follower].bpm;
            let hi = std::f64::consts::SQRT_2;
            let lo = std::f64::consts::FRAC_1_SQRT_2;
            while target > hi {
                target *= 0.5;
            }
            while target < lo {
                target *= 2.0;
            }
            let target = target.clamp(0.25, 1.75);
            let need = ((target - 1.0) * 100.0).abs() as f32;
            if need > decks[follower].tempo_range {
                decks[follower].tempo_range = TEMPO_RANGES
                    .iter()
                    .copied()
                    .find(|&r| r >= need)
                    .unwrap_or(75.0);
            }
            target
        } else {
            rates[follower]
        };
        for deck in decks {
            deck.pitch_percent = ((deck.rate - 1.0) * 100.0) as f32;
        }
        self.input.write(self.controls.clone());
    }

    fn deck_state(&self, deck: Deck) -> LiveDeckSnapshot {
        let i = deck.index();
        self.with_progress(i, self.feedback.lock().unwrap().read()[i])
    }

    fn with_progress(&self, i: usize, progress: Progress) -> LiveDeckSnapshot {
        let mut deck = self.controls.snapshot.decks[i];
        let control = &self.controls.decks[i];
        if control.position_revision == progress.position_revision {
            deck.position_sec = progress.frame / SAMPLE_RATE;
            deck.peak_level = progress.peak;
            deck.loop_repeated = deck.loop_active && progress.loop_repeated;
        }
        if control.play_revision == progress.play_revision {
            deck.playing = progress.playing;
        }
        deck
    }

    pub fn start_capture(&mut self) {
        self.capture.start();
    }

    pub fn stop_capture_to_wav(&mut self, path: &Path) -> Result<f64> {
        self.capture.stop_to_wav(path)
    }

    pub fn beat_fx(&self) -> Option<f32> {
        self.controls.beat_fx.then_some(self.controls.beat_fx_level)
    }

    pub fn deck_pcm(&self, deck: Deck) -> Arc<Vec<[f32; 2]>> {
        Arc::clone(&self.controls.decks[deck.index()].pcm)
    }

    pub fn snapshot(&self) -> LiveEngineSnapshot {
        let mut snapshot = self.controls.snapshot.clone();
        let mut feedback = self.feedback.lock().unwrap();
        let progress = feedback.read();
        snapshot.decks = DECKS.map(|deck| self.with_progress(deck.index(), progress[deck.index()]));
        snapshot.routing = if self.split.load(Ordering::Acquire) {
            RoutingMode::Split4Ch
        } else {
            RoutingMode::StereoDownmix
        };
        snapshot.recording = self.capture.recording();
        snapshot.recorded_secs = self.capture.seconds();
        snapshot
    }
}

fn unit(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

impl Drop for LiveDeckEngine {
    fn drop(&mut self) {
        self.output.stop();
    }
}

impl Default for LiveDeckEngine {
    fn default() -> Self {
        Self::new()
    }
}
