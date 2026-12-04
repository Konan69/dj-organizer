use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::{State, api::Id};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Draft {
    pub revision: u64,
    pub set_id: String,
    pub track_ids: Vec<Id>,
    pub notes: String,
    pub seed_track_id: Option<Id>,
    #[serde(default)]
    pub transitions: HashMap<String, Prep>,
    #[serde(default)]
    pub track_notes: HashMap<String, String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Prep {
    pub notes: String,
    pub practiced: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rehearsal: Option<Rehearsal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_out: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_in: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq: Option<Eq>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_fx"
    )]
    pub fx: Option<Option<Fx>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_beats: Option<f64>,
}

fn explicit_fx<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Option<Fx>>, D::Error> {
    Option::<Fx>::deserialize(de).map(Some)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Fx {
    Echo,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Rehearsal {
    NotTried,
    NeedsWork,
    Works,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Preset {
    BassSwap,
    #[default]
    Crossfade,
    HighToLow,
    LowToHigh,
    EchoOut,
    Cut,
    Custom,
}

impl Preset {
    pub fn spec(self) -> (u8, Eq, Option<Fx>) {
        use Mode::{Crossfade, FadeOut, Swap};
        let (bars, volume, fx) = match self {
            Self::EchoOut => (4, Band::new(FadeOut, 0.0), Some(Fx::Echo)),
            Self::Cut => (1, Band::new(Swap, 0.0), None),
            _ => (16, Band::new(Crossfade, 0.5), None),
        };
        let mut eq = Eq {
            volume,
            ..Eq::default()
        };
        match self {
            Self::BassSwap => eq.bass = Band::new(Swap, 0.5),
            Self::HighToLow => {
                eq.bass = Band::new(Swap, 0.75);
                eq.mid = Band::new(Swap, 0.5);
                eq.high = Band::new(Swap, 0.25);
            }
            Self::LowToHigh => {
                eq.bass = Band::new(Swap, 0.25);
                eq.mid = Band::new(Swap, 0.5);
                eq.high = Band::new(Swap, 0.75);
            }
            _ => {}
        }
        (bars, eq, fx)
    }
}

impl Prep {
    pub fn bars(&self) -> u8 {
        self.bars
            .unwrap_or_else(|| self.preset.unwrap_or_default().spec().0)
    }
    pub fn eq(&self) -> Eq {
        self.eq
            .unwrap_or_else(|| self.preset.unwrap_or_default().spec().1)
    }
    pub fn rehearsal(&self) -> Rehearsal {
        self.rehearsal.unwrap_or(if self.practiced {
            Rehearsal::Works
        } else {
            Rehearsal::NotTried
        })
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(super) struct Eq {
    pub volume: Band,
    pub bass: Band,
    pub mid: Band,
    pub high: Band,
}

impl Eq {
    pub fn bands(self) -> [Band; 4] {
        [self.volume, self.bass, self.mid, self.high]
    }
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(super) enum Mode {
    #[default]
    None,
    Crossfade,
    FadeIn,
    FadeOut,
    Swap,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub(super) struct Band {
    pub mode: Mode,
    pub at: f64,
}

impl Band {
    pub fn new(mode: Mode, at: f64) -> Self {
        Self { mode, at }
    }

    pub fn gain(self, progress: f64, incoming: bool) -> f32 {
        let at = self.at.clamp(0.0, 1.0);
        let half = at.min(1.0 - at);
        match self.mode {
            Mode::Crossfade if half > 0.0 => {
                let phase = ((progress - (at - half)) / (2.0 * half)).clamp(0.0, 1.0)
                    * std::f64::consts::FRAC_PI_2;
                if incoming {
                    phase.sin() as f32
                } else {
                    phase.cos() as f32
                }
            }
            Mode::Swap | Mode::Crossfade => ((progress >= at) == incoming) as u8 as f32,
            Mode::FadeIn if incoming => progress as f32,
            Mode::FadeOut if !incoming => (1.0 - progress) as f32,
            _ => 1.0,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub(super) struct Point {
    pub time: f64,
    pub label: String,
    pub kind: PointKind,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum PointKind {
    Cue,
    Phrase,
}

#[derive(Deserialize)]
pub(super) struct Analysis {
    pub duration: f64,
    pub beats: Vec<Beat>,
    pub cues: Vec<Cue>,
    pub phrases: Vec<Phrase>,
    pub waveform: Option<Waveform>,
    pub bands: Option<WaveBands>,
    pub anchors: Vec<Point>,
}

#[derive(Deserialize)]
pub(super) struct Beat {
    pub time: f64,
    pub beat: u8,
    pub bpm: f64,
}

#[derive(Deserialize)]
pub(super) struct Cue {
    pub time: f64,
    label: String,
    kind: String,
    index: Option<u8>,
}

impl Cue {
    pub fn name(&self) -> String {
        let label = self.label.trim();
        if !label.is_empty() && !label.eq_ignore_ascii_case("cue(auto)") {
            return label.into();
        }
        match (self.kind.as_str(), self.index) {
            ("hot", Some(index @ 1..=26)) => format!("Hot cue {}", char::from(b'A' + index - 1)),
            ("hot", _) => "Hot cue".into(),
            _ => "Memory cue".into(),
        }
    }
}

#[derive(Deserialize)]
pub(super) struct Phrase {
    pub start: f64,
    pub end: f64,
    pub label: String,
}

#[derive(Deserialize)]
pub(super) struct Waveform {
    pub samples: Vec<f32>,
}

#[derive(Deserialize)]
pub(super) struct WaveBands {
    pub rate: f64,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
}

impl Analysis {
    pub fn points(&self) -> Vec<Point> {
        let within = |time: f64| time >= 0.0 && time < self.duration;
        let mut points = self
            .cues
            .iter()
            .filter(|cue| within(cue.time))
            .map(|cue| {
                let mut label = cue.name();
                if label == "Memory cue"
                    && let Some(phrase) = self
                        .phrases
                        .iter()
                        .find(|p| (p.start - cue.time).abs() < 0.5)
                {
                    label = phrase.label.clone();
                }
                Point {
                    time: cue.time,
                    label,
                    kind: PointKind::Cue,
                }
            })
            .collect::<Vec<_>>();
        for p in &self.phrases {
            if within(p.start)
                && points
                    .iter()
                    .all(|point| (point.time - p.start).abs() >= 0.5)
            {
                points.push(Point {
                    time: p.start,
                    label: p.label.clone(),
                    kind: PointKind::Phrase,
                });
            }
        }
        points.sort_by(|a, b| a.time.total_cmp(&b.time));
        points
    }

    fn nearest_beat(&self, time: f64) -> Option<&Beat> {
        let index = self.beats.partition_point(|b| b.time < time);
        match (
            index.checked_sub(1).and_then(|i| self.beats.get(i)),
            self.beats.get(index),
        ) {
            (Some(a), Some(b)) if time - a.time < b.time - time => Some(a),
            (a, b) => b.or(a),
        }
    }
}

#[derive(Clone)]
pub(super) struct Clip {
    pub id: Id,
    pub lane: usize,
    pub name: String,
    pub key: Option<crate::keys::Camelot>,
    pub bpm: Option<f64>,
    pub duration: f64,
    pub start: f64,
    pub end: f64,
    pub source_start: f64,
}

impl Clip {
    pub fn source_at(&self, time: f64) -> f64 {
        self.source_start + time - self.start
    }
    pub fn time_of(&self, source: f64) -> f64 {
        self.start + source - self.source_start
    }
}

#[derive(Clone)]
pub(super) struct Transition {
    pub key: String,
    pub start: f64,
    pub end: f64,
    pub beat: f64,
    pub mix_out: String,
    pub mix_in: String,
    pub warnings: Vec<&'static str>,
    pub prep: Prep,
}

#[derive(Default)]
pub(super) struct Timeline {
    pub clips: Vec<Clip>,
    pub transitions: Vec<Transition>,
    pub duration: f64,
}

pub(super) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub(super) fn build(
    s: &State,
    draft: &Draft,
    analyses: &HashMap<Id, std::sync::Arc<Analysis>>,
) -> Timeline {
    let tracks = draft
        .track_ids
        .iter()
        .filter_map(|id| {
            let track = s.data.as_ref()?.tracks.iter().find(|t| t.id == *id);
            let analysis = analyses.get(id).map(AsRef::as_ref);
            let duration = analysis
                .map(|a| a.duration)
                .filter(|d| *d > 0.0)
                .or_else(|| track.and_then(|t| t.duration))
                .filter(|d| *d > 0.0)?;
            let facts = s.facts.get(id);
            Some((
                Clip {
                    id: *id,
                    lane: 0,
                    name: track.map_or_else(|| format!("Track {id}"), |t| t.name().into()),
                    key: crate::keys::parse(facts.and_then(|f| f.key.as_deref())),
                    bpm: facts.and_then(|f| f.bpm),
                    duration,
                    start: 0.0,
                    end: 0.0,
                    source_start: 0.0,
                },
                analysis,
            ))
        })
        .collect::<Vec<_>>();
    let mut timeline = Timeline::default();
    let mut incoming = (0.0_f64, 0.0_f64, 0.0_f64);
    for (i, (track, analysis)) in tracks.iter().enumerate() {
        let mut clip = track.clone();
        let (start, source_start, previous_end) = incoming;
        clip.lane = i % 2;
        clip.start = start;
        clip.source_start = source_start;
        let bpm_at = |time| {
            analysis
                .and_then(|a| a.nearest_beat(time))
                .map(|b| b.bpm)
                .filter(|bpm| *bpm > 0.0)
                .or(track.bpm.filter(|bpm| *bpm > 0.0))
        };
        clip.bpm = bpm_at(source_start);
        let track_end = clip.time_of(clip.duration);
        clip.end = track_end;
        if let Some((next, next_analysis)) = tracks.get(i + 1) {
            let key = format!("{}:{}", clip.id, next.id);
            let prep = draft.transitions.get(&key).cloned().unwrap_or_default();
            let earliest = clip
                .source_at(previous_end)
                .clamp(source_start, clip.duration);
            let latest = clip.duration
                - (f64::from(prep.bars()) - 1.0)
                    * 4.0
                    * bpm_at(clip.duration * 0.8).map_or(0.5, |bpm| 60.0 / bpm);
            let (out, mix_out) = leave_point(*analysis, &prep, earliest, latest, clip.duration);
            let (entry, mix_in) = entry_point(*next_analysis, &prep, next.duration);
            let beat = bpm_at(out).map_or(0.5, |bpm| 60.0 / bpm);
            let requested_exit = out + prep.offset_beats.unwrap_or(0.0) * beat;
            let exit = requested_exit.clamp(earliest, earliest.max(clip.duration - beat));
            let mut warnings = Vec::new();
            if out < earliest - 1e-6 {
                warnings.push("Leave point falls inside the previous transition");
            } else if requested_exit < earliest - 1e-6 {
                warnings.push("Nudged into the previous transition");
            } else if requested_exit > exit + 1e-6 {
                warnings.push("Nudged past the last beat");
            }
            if earliest > clip.duration - beat {
                warnings.push("This track is shorter than the transitions around it");
            }
            let start = clip.time_of(exit);
            let end = start + f64::from(prep.bars()) * 4.0 * beat;
            clip.end = end.min(track_end);
            timeline.transitions.push(Transition {
                key,
                start,
                end,
                beat,
                mix_out,
                mix_in,
                warnings,
                prep,
            });
            incoming = (start, entry, end);
        }
        timeline.duration = timeline.duration.max(clip.end);
        timeline.clips.push(clip);
    }
    timeline
}

fn stored(point: &Point, analysis: Option<&Analysis>, duration: f64) -> (f64, String) {
    let time = point.time.clamp(0.0, duration);
    let snapped = analysis
        .and_then(|a| a.nearest_beat(time))
        .map_or(time, |b| b.time);
    (snapped.clamp(0.0, duration), point.label.clone())
}

fn leave_point(
    analysis: Option<&Analysis>,
    prep: &Prep,
    earliest: f64,
    latest: f64,
    duration: f64,
) -> (f64, String) {
    if let Some(point) = &prep.mix_out {
        return stored(point, analysis, duration);
    }
    let fits = |time| time >= earliest && time <= latest;
    if let Some(a) = analysis {
        if let Some(p) = a
            .phrases
            .iter()
            .find(|p| fits(p.start) && p.label.to_ascii_lowercase().starts_with("outro"))
        {
            return (p.start, p.label.clone());
        }
        let anchors = a
            .anchors
            .iter()
            .filter(|p| fits(p.time) && p.time >= duration * 2.0 / 3.0);
        if let Some(p) = anchors.max_by(|a, b| {
            let priority = |p: &Point| {
                (
                    p.label.to_ascii_lowercase().starts_with("outro"),
                    p.kind == PointKind::Cue,
                )
            };
            priority(a)
                .cmp(&priority(b))
                .then(a.time.total_cmp(&b.time))
        }) {
            let label = a
                .points()
                .into_iter()
                .find(|q| (q.time - p.time).abs() < 0.5)
                .map_or_else(|| p.label.clone(), |q| q.label);
            return (p.time, label);
        }
        if let Some(p) = a.phrases.iter().rev().find(|p| fits(p.start)) {
            return (p.start, p.label.clone());
        }
    }
    if latest <= earliest {
        return (earliest, "Earliest exit".into());
    }
    let time = analysis
        .and_then(|a| a.beats.iter().rev().find(|b| b.beat == 1 && fits(b.time)))
        .map_or(latest, |beat| beat.time);
    (time, format!("{} bars before the end", prep.bars()))
}

fn entry_point(analysis: Option<&Analysis>, prep: &Prep, duration: f64) -> (f64, String) {
    if let Some(point) = &prep.mix_in {
        return stored(point, analysis, duration);
    }
    if let Some(a) = analysis {
        if let Some(c) = a
            .cues
            .iter()
            .filter(|c| c.time >= 0.0 && c.time <= duration / 3.0)
            .min_by(|a, b| a.time.total_cmp(&b.time))
        {
            let time = a.nearest_beat(c.time).map_or(c.time, |b| b.time);
            let label = a
                .points()
                .into_iter()
                .find(|p| (p.time - c.time).abs() < 0.5)
                .map_or_else(|| c.name(), |p| p.label);
            return (time.clamp(0.0, duration), label);
        }
        if let Some(beat) = a.beats.iter().find(|b| b.beat == 1).or(a.beats.first()) {
            return (beat.time.clamp(0.0, duration), "First downbeat".into());
        }
    }
    (0.0, "Track start".into())
}
