use std::path::{Path, PathBuf};

use anyhow::Result;
use backend::Id as TrackId;
use midi::{Deck, Flx4Event, Flx4Led};
use serde::{Deserialize, Serialize};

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
    pub cue_sec: f64,
    pub loop_range: Option<(f64, f64)>,
    pub loop_bars: u8,
    pub loop_active: bool,
    pub sync_enabled: bool,
    pub is_master: bool,
    pub eq: [f32; 3],
    pub cfx: f32,
    pub fader: f32,
    pub trim: f32,
    pub headphone_cue: bool,
    pub echo_send: bool,
    pub stem_mutes: [bool; 4],
    pub peak_level: f32,
}

impl Default for LiveDeckSnapshot {
    fn default() -> Self {
        Self {
            track_id: None,
            playing: false,
            position_sec: 0.0,
            duration_sec: 0.0,
            bpm: 128.0,
            rate: 1.0,
            pitch_percent: 0.0,
            cue_sec: 0.0,
            loop_range: None,
            loop_bars: 8,
            loop_active: false,
            sync_enabled: false,
            is_master: false,
            eq: [0.5, 0.5, 0.5],
            cfx: 0.5,
            fader: 1.0,
            trim: 0.5,
            headphone_cue: false,
            echo_send: false,
            stem_mutes: [false; 4],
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

pub struct LiveMixer;

impl LiveMixer {
    pub fn render_4ch(&mut self, out_4ch: &mut [f32]) {
        out_4ch.fill(0.0);
    }

    pub fn render_stereo(&mut self, out_2ch: &mut [f32]) {
        out_2ch.fill(0.0);
    }
}

pub struct LiveDeckEngine {
    snapshot: LiveEngineSnapshot,
}

impl LiveDeckEngine {
    pub fn new() -> Self {
        Self::offline().0
    }

    pub fn offline() -> (Self, LiveMixer) {
        (
            Self {
                snapshot: LiveEngineSnapshot::default(),
            },
            LiveMixer,
        )
    }

    pub fn load_deck(&mut self, deck: Deck, track: LiveTrackLoad) -> Result<()> {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.track_id = Some(track.track_id);
        slot.bpm = track.bpm.unwrap_or(128.0);
        slot.duration_sec = track.duration_sec;
        slot.cue_sec = track.cue_sec;
        slot.position_sec = track.cue_sec;
        slot.playing = false;
        Ok(())
    }

    pub fn load_pcm(&mut self, deck: Deck, track_id: TrackId, stereo_48k: Vec<[f32; 2]>, bpm: f64) {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.track_id = Some(track_id);
        slot.bpm = bpm;
        slot.duration_sec = stereo_48k.len() as f64 / f64::from(crate::DEFAULT_SAMPLE_RATE);
        slot.cue_sec = 0.0;
        slot.position_sec = 0.0;
        slot.playing = false;
    }

    pub fn set_playing(&mut self, deck: Deck, playing: bool) {
        self.snapshot.decks[deck.index()].playing = playing;
    }

    pub fn toggle_play(&mut self, deck: Deck) {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.playing = !slot.playing;
    }

    pub fn cue(&mut self, deck: Deck) {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.playing = false;
        slot.position_sec = slot.cue_sec;
    }

    pub fn seek(&mut self, deck: Deck, seconds: f64) {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.position_sec = seconds.clamp(0.0, slot.duration_sec.max(0.0));
    }

    pub fn jump_bars(&mut self, deck: Deck, bars: i32) {
        let slot = &mut self.snapshot.decks[deck.index()];
        let beat_sec = if slot.bpm > 0.0 { 60.0 / slot.bpm } else { 0.5 };
        let delta = f64::from(bars) * 4.0 * beat_sec;
        slot.position_sec = (slot.position_sec + delta).clamp(0.0, slot.duration_sec.max(0.0));
    }

    pub fn set_loop_bars(&mut self, deck: Deck, bars: u8, active: bool) {
        let slot = &mut self.snapshot.decks[deck.index()];
        slot.loop_bars = bars.max(1);
        slot.loop_active = active;
    }

    pub fn set_eq(&mut self, deck: Deck, low: f32, mid: f32, high: f32) {
        self.snapshot.decks[deck.index()].eq = [
            low.clamp(0.0, 1.0),
            mid.clamp(0.0, 1.0),
            high.clamp(0.0, 1.0),
        ];
    }

    pub fn set_cfx(&mut self, deck: Deck, value: f32) {
        self.snapshot.decks[deck.index()].cfx = value.clamp(0.0, 1.0);
    }

    pub fn set_fader(&mut self, deck: Deck, value: f32) {
        self.snapshot.decks[deck.index()].fader = value.clamp(0.0, 1.0);
    }

    pub fn set_crossfader(&mut self, value: f32) {
        self.snapshot.crossfader = value.clamp(0.0, 1.0);
    }

    pub fn set_headphone_cue(&mut self, deck: Deck, enabled: bool) {
        self.snapshot.decks[deck.index()].headphone_cue = enabled;
    }

    pub fn set_headphone_mix(&mut self, mix: f32) {
        self.snapshot.headphone_mix = mix.clamp(0.0, 1.0);
    }

    pub fn set_echo(&mut self, deck: Deck, enabled: bool) {
        self.snapshot.decks[deck.index()].echo_send = enabled;
    }

    pub fn set_sync(&mut self, deck: Deck, enabled: bool) {
        self.snapshot.decks[deck.index()].sync_enabled = enabled;
    }

    pub fn set_stem_mute(&mut self, deck: Deck, stem: usize, muted: bool) {
        if let Some(slot) = self.snapshot.decks[deck.index()].stem_mutes.get_mut(stem) {
            *slot = muted;
        }
    }

    pub fn apply_flx4(&mut self, _event: Flx4Event) -> Vec<Flx4Led> {
        Vec::new()
    }

    pub fn start_capture(&mut self) {
        self.snapshot.recording = true;
    }

    pub fn stop_capture_to_wav(&mut self, _path: &Path) -> Result<f64> {
        self.snapshot.recording = false;
        Ok(self.snapshot.recorded_secs)
    }

    pub fn snapshot(&self) -> LiveEngineSnapshot {
        self.snapshot.clone()
    }
}

impl Default for LiveDeckEngine {
    fn default() -> Self {
        Self::new()
    }
}
