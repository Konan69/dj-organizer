use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use rtrb::RingBuffer;
use triple_buffer::Input;

use crate::decode::{DecodeIssue, DecodeRequest};
use crate::mixer::{ActiveMixState, Mixer, Playhead};

mod decode;
pub mod echo;
pub mod eq;
pub mod limiter;
pub mod live;
pub mod mixer;
mod output;
pub mod stretch;

use backend::Id as TrackId;
use backend::loudness_gain::AutoGain;
use backend::prep::{Eq, Fx};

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

#[derive(Clone, Copy, Default)]
struct Timeline {
    end: u64,
    loop_range: Option<(u64, u64)>,
}

impl Timeline {
    fn new(plan: &MixPlan) -> Self {
        let end = plan
            .clips
            .iter()
            .map(|clip| to_frame(clip.end))
            .max()
            .unwrap_or(0);
        let loop_range = plan
            .loop_range
            .map(|(start, stop)| (to_frame(start), to_frame(stop).min(end)))
            .filter(|(start, stop)| start < stop);
        Self { end, loop_range }
    }

    fn will_loop(self, frame: u64) -> bool {
        self.loop_range.is_some_and(|(_, stop)| frame < stop)
    }

    fn advance(self, frame: u64) -> u64 {
        let next = frame + 1;
        match self.loop_range {
            Some((start, stop)) if next == stop => start,
            _ => next,
        }
    }
}

fn to_frame(seconds: f64) -> u64 {
    (seconds * f64::from(DEFAULT_SAMPLE_RATE)).round() as u64
}

fn to_seconds(frame: u64) -> f64 {
    frame as f64 / f64::from(DEFAULT_SAMPLE_RATE)
}

pub struct StudioEngine {
    state: ActiveMixState,
    publish: Input<ActiveMixState>,
    playhead: Arc<Playhead>,
    issue: DecodeIssue,
    decode: Option<Sender<DecodeRequest>>,
    decoder: Option<JoinHandle<()>>,
    output: output::Output,
}

impl StudioEngine {
    pub fn new() -> Self {
        let (mut engine, mixer) = Self::offline();
        engine.output = output::Output::start(mixer);
        engine
    }

    pub(crate) fn offline() -> (Self, Mixer) {
        let state = ActiveMixState::default();
        let (publish, read) = triple_buffer::triple_buffer(&state);
        let [(producer_a, consumer_a), (producer_b, consumer_b)] =
            std::array::from_fn(|_| RingBuffer::new(8192));
        let playhead = Arc::new(Playhead::default());
        let issue = Arc::new(Mutex::new(None));
        let (decode, requests) = mpsc::channel();
        let worker_issue = Arc::clone(&issue);
        let decoder =
            thread::spawn(move || decode::run(requests, [producer_a, producer_b], worker_issue));
        let mixer = Mixer::new(read, [consumer_a, consumer_b], Arc::clone(&playhead));
        let engine = Self {
            state,
            publish,
            playhead,
            issue,
            decode: Some(decode),
            decoder: Some(decoder),
            output: output::Output::default(),
        };
        (engine, mixer)
    }

    pub fn load(&mut self, plan: MixPlan) {
        self.state.timeline = Timeline::new(&plan);
        self.state.plan = Arc::new(plan);
        self.state.playing = false;
        self.seek(0.0);
    }

    pub fn play(&mut self, time: f64) {
        self.state.playing = true;
        self.seek(time);
    }

    pub fn pause(&mut self) {
        self.state.playing = false;
        self.publish.write(self.state.clone());
    }

    pub fn seek(&mut self, time: f64) {
        self.state.seek_frame = to_frame(time).min(self.state.timeline.end);
        self.state.seek_gen += 1;
        self.publish.write(self.state.clone());
        let request = DecodeRequest {
            plan: Arc::clone(&self.state.plan),
            timeline: self.state.timeline,
            generation: self.state.seek_gen,
            start: self.state.seek_frame,
        };
        let _ = self.decode.as_ref().unwrap().send(request);
    }

    pub fn plan(&self) -> &MixPlan {
        &self.state.plan
    }

    pub fn position(&self) -> f64 {
        if self.playhead.generation.load(Ordering::Acquire) != self.state.seek_gen {
            to_seconds(self.state.seek_frame)
        } else {
            f64::from_bits(self.playhead.position.load(Ordering::Relaxed))
        }
    }

    pub fn playing(&self) -> bool {
        self.state.playing
            && if self.playhead.generation.load(Ordering::Acquire) != self.state.seek_gen {
                self.state.seek_frame < self.state.timeline.end
            } else {
                self.playhead.playing.load(Ordering::Relaxed)
            }
    }

    pub fn issue(&self) -> Option<String> {
        self.issue
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(generation, _)| *generation == self.state.seek_gen)
            .map(|(_, issue)| issue.clone())
    }
}

impl Default for StudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for StudioEngine {
    fn drop(&mut self) {
        self.output.stop();
        self.decode.take();
        if let Some(worker) = self.decoder.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests;
