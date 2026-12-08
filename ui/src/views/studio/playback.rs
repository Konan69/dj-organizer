use std::collections::HashMap;
use std::time::Duration;

use audio::{MixPlan, StudioEngine};
use backend::loudness_gain::AutoGain;
use backend::prep::TrackFacts;
use backend::{Backend, Id};
use rune::Tx;

use super::model::{self, Timeline};

const PLAYHEAD_UPDATE: Duration = Duration::from_millis(33);

#[derive(PartialEq)]
struct SyncKey {
    drawing: u64,
    loop_range: Option<(f64, f64)>,
    auto_gain: bool,
}

pub(super) struct Audition {
    pub time: f64,
    pub issue: Option<String>,
    pub auto_gain: bool,
    engine: Option<StudioEngine>,
    synced: Option<SyncKey>,
    missing: Vec<(f64, f64, String)>,
    clip_gains: Vec<(f64, f64, AutoGain)>,
    was_playing: bool,
}

impl Default for Audition {
    fn default() -> Self {
        Self {
            time: 0.0,
            issue: None,
            auto_gain: true,
            engine: None,
            synced: None,
            missing: Vec::new(),
            clip_gains: Vec::new(),
            was_playing: false,
        }
    }
}

impl Audition {
    pub fn reset(&mut self) {
        self.pause();
        self.time = 0.0;
        self.issue = None;
        self.synced = None;
        self.missing.clear();
        self.clip_gains.clear();
        self.was_playing = false;
        if let Some(engine) = &mut self.engine {
            engine.load(MixPlan::default());
        }
    }

    pub fn playing(&self) -> bool {
        self.engine.as_ref().is_some_and(StudioEngine::playing)
    }

    pub fn active_gain(&self) -> Option<AutoGain> {
        self.clip_gains
            .iter()
            .find(|(start, end, _)| (*start..*end).contains(&self.time))
            .map(|(_, _, gain)| *gain)
    }

    pub fn needs_sync(&self, drawing: u64, loop_range: Option<(f64, f64)>) -> bool {
        self.synced.as_ref()
            != Some(&SyncKey {
                drawing,
                loop_range,
                auto_gain: self.auto_gain,
            })
    }

    pub fn sync(
        &mut self,
        drawing: u64,
        timeline: &Timeline,
        loop_range: Option<(f64, f64)>,
        backend: Option<&Backend>,
        facts: &HashMap<Id, TrackFacts>,
    ) {
        let key = SyncKey {
            drawing,
            loop_range,
            auto_gain: self.auto_gain,
        };
        if self.synced.as_ref() == Some(&key) {
            return;
        }
        let (plan, missing) = model::mix_plan(timeline, backend, facts, loop_range, self.auto_gain);
        self.clip_gains = plan
            .clips
            .iter()
            .map(|clip| (clip.start, clip.end, clip.gain))
            .collect();
        self.missing = missing;
        let was_playing = self.playing();
        let pos = self.time.clamp(0.0, timeline.duration);
        self.time = pos;
        if plan.clips.is_empty() {
            if let Some(engine) = &mut self.engine {
                engine.load(plan);
            }
            self.was_playing = false;
        } else {
            let engine = self.engine.get_or_insert_with(StudioEngine::new);
            engine.load(plan);
            if was_playing {
                engine.play(pos);
                self.was_playing = true;
            } else if pos > 0.0 {
                engine.seek(pos);
            }
        }
        self.synced = Some(key);
    }

    pub fn pause(&mut self) -> bool {
        let Some(engine) = &mut self.engine else {
            return false;
        };
        if !engine.playing() && !self.was_playing {
            return false;
        }
        self.time = engine.position();
        engine.pause();
        self.was_playing = false;
        true
    }

    pub fn seek(&mut self, time: f64, timeline: &Timeline) {
        self.time = time.clamp(0.0, timeline.duration);
        self.issue = None;
        if let Some(engine) = &mut self.engine {
            engine.seek(self.time);
        }
    }

    pub fn start(
        &mut self,
        drawing: u64,
        timeline: &Timeline,
        loop_range: Option<(f64, f64)>,
        backend: Option<&Backend>,
        facts: &HashMap<Id, TrackFacts>,
        tx: &mut Tx,
    ) {
        self.issue = None;
        if self.time >= timeline.duration {
            self.time = loop_range.map_or(0.0, |range| range.0);
        }
        self.sync(drawing, timeline, loop_range, backend, facts);
        if let Some((_, _, name)) = self
            .missing
            .iter()
            .find(|(start, end, _)| (*start..*end).contains(&self.time))
        {
            self.issue = Some(format!("Audio file unavailable for {name}"));
            return;
        }
        if let Some(engine) = &mut self.engine {
            engine.play(self.time);
            self.was_playing = true;
            tx.wake_after(PLAYHEAD_UPDATE);
        }
    }

    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        let Some(engine) = &mut self.engine else {
            return false;
        };
        let playing = engine.playing();
        if !playing && !self.was_playing {
            return false;
        }
        let pos = engine.position();
        let raw_issue = engine.issue();
        if playing {
            tx.wake_after(PLAYHEAD_UPDATE);
        } else {
            engine.pause();
        }
        let mapped_issue = raw_issue.map(|err| {
            self.missing
                .iter()
                .find(|(start, end, _)| (*start - 0.5..*end).contains(&pos))
                .map_or(err, |(_, _, name)| {
                    format!("Audio file unavailable for {name}")
                })
        });
        let changed = (self.time - pos).abs() > 1e-4
            || (mapped_issue.is_some() && self.issue != mapped_issue)
            || self.was_playing != playing;
        self.time = pos;
        if let Some(err) = mapped_issue {
            self.issue = Some(err);
        }
        self.was_playing = playing;
        changed
    }
}
