use std::path::PathBuf;

use dj_backend::Id as TrackId;
use dj_backend::loudness_gain::AutoGain;
use dj_backend::prep::{Eq, Fx};

pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;

#[derive(Clone)]
pub struct ClipPlan {
    pub track: TrackId,
    pub path: PathBuf,
    pub start: f64,
    pub end: f64,
    pub source_start: f64,
    pub rate: f64,
    pub bpm: Option<f64>,
    pub gain: AutoGain,
}

impl ClipPlan {
    pub fn source_at(&self, time: f64) -> f64 {
        self.source_start + (time - self.start) * self.rate
    }
}

#[derive(Clone)]
pub struct TransitionPlan {
    pub outgoing: usize,
    pub incoming: usize,
    pub start: f64,
    pub end: f64,
    pub beat_sec: f64,
    pub eq: Eq,
    pub fx: Option<Fx>,
}

#[derive(Clone, Default)]
pub struct MixPlan {
    pub clips: Vec<ClipPlan>,
    pub transitions: Vec<TransitionPlan>,
    pub loop_range: Option<(f64, f64)>,
    pub auto_gain: bool,
}

pub struct StudioEngine {
    _plan: MixPlan,
}

impl StudioEngine {
    pub fn new() -> Self {
        todo!()
    }

    pub fn load(&mut self, _plan: MixPlan) {
        todo!()
    }

    pub fn play(&mut self, _time: f64) {
        todo!()
    }

    pub fn pause(&mut self) {
        todo!()
    }

    pub fn seek(&mut self, _time: f64) {
        todo!()
    }

    pub fn position(&self) -> f64 {
        todo!()
    }

    pub fn playing(&self) -> bool {
        todo!()
    }

    pub fn issue(&self) -> Option<String> {
        todo!()
    }
}
