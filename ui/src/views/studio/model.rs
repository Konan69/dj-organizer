use std::collections::HashMap;
use std::path::PathBuf;

use audio::{ClipPlan, MixPlan, TransitionPlan};
pub(super) use backend::analysis::Analysis;
use backend::loudness_gain::AutoGain;
use backend::prep::TrackFacts;
use backend::{Backend, Id};
pub(super) use backend::prep::{
    Band, Draft, Mode, Point, PointKind, Preset, Rehearsal, Transition as Prep,
};
use backend::{
    analysis::{AnalysisBeat, Cue, CueKind},
    prep::anchors,
};

use crate::State;

pub(super) fn points(analysis: &Analysis) -> Vec<Point> {
    let within = |time: f64| time >= 0.0 && time < analysis.duration;
    let mut points = analysis
        .cues
        .iter()
        .filter(|cue| within(cue.time))
        .map(|cue| {
            let mut label = cue_name(cue);
            if label == "Memory cue"
                && let Some(phrase) = analysis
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
    for p in &analysis.phrases {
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
    if let Some(tb) = &analysis.track_brain {
        for (time, label) in [
            (tb.automix_in_sec, "Automix In (vocal-safe)"),
            (tb.automix_out_sec, "Automix Out (vocal-safe)"),
        ] {
            if within(time)
                && time > 0.1
                && points.iter().all(|point| (point.time - time).abs() >= 0.5)
            {
                points.push(Point {
                    time,
                    label: label.to_owned(),
                    kind: PointKind::Phrase,
                });
            }
        }
    }
    points.sort_by(|a, b| a.time.total_cmp(&b.time));
    points
}

fn nearest_beat(analysis: &Analysis, time: f64) -> Option<&AnalysisBeat> {
    let index = analysis.beats.partition_point(|b| b.time < time);
    match (
        index.checked_sub(1).and_then(|i| analysis.beats.get(i)),
        analysis.beats.get(index),
    ) {
        (Some(a), Some(b)) if time - a.time < b.time - time => Some(a),
        (a, b) => b.or(a),
    }
}

fn cue_name(cue: &Cue) -> String {
    let label = cue.label.trim();
    if !label.is_empty() && !label.eq_ignore_ascii_case("cue(auto)") {
        return label.into();
    }
    match (cue.kind, cue.index) {
        (CueKind::Hot, Some(index @ 1..=26)) => format!("Hot cue {}", char::from(b'A' + index - 1)),
        (CueKind::Hot, _) => "Hot cue".into(),
        _ => "Memory cue".into(),
    }
}

#[derive(Clone)]
pub(crate) struct Clip {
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
pub(crate) struct Transition {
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
pub(crate) struct Timeline {
    pub clips: Vec<Clip>,
    pub transitions: Vec<Transition>,
    pub duration: f64,
}

pub(crate) fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

pub(crate) fn build(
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
                .and_then(|a| nearest_beat(a, time))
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
        .and_then(|a| nearest_beat(a, time))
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
        let anchors = anchors(a)
            .into_iter()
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
            let label = points(a)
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
            let time = nearest_beat(a, c.time).map_or(c.time, |b| b.time);
            let label = points(a)
                .into_iter()
                .find(|p| (p.time - c.time).abs() < 0.5)
                .map_or_else(|| cue_name(c), |p| p.label);
            return (time.clamp(0.0, duration), label);
        }
        if let Some(beat) = a.beats.iter().find(|b| b.beat == 1).or(a.beats.first()) {
            return (beat.time.clamp(0.0, duration), "First downbeat".into());
        }
    }
    (0.0, "Track start".into())
}

fn tempo_rate(out_bpm: Option<f64>, in_bpm: Option<f64>) -> f64 {
    let (Some(out_bpm), Some(in_bpm)) = (out_bpm, in_bpm) else {
        return 1.0;
    };
    if !out_bpm.is_finite() || !in_bpm.is_finite() || out_bpm <= 0.0 || in_bpm <= 0.0 {
        return 1.0;
    }
    let mut ratio = out_bpm / in_bpm;
    if ratio > 1.4 {
        ratio *= 0.5;
    } else if ratio < 0.7 {
        ratio *= 2.0;
    }
    ratio.clamp(0.85, 1.15)
}

pub(super) fn mix_plan(
    timeline: &Timeline,
    backend: Option<&Backend>,
    facts: &HashMap<Id, TrackFacts>,
    loop_range: Option<(f64, f64)>,
    auto_gain: bool,
) -> (MixPlan, Vec<(f64, f64, String)>) {
    let mut missing = Vec::new();
    let clips = timeline
        .clips
        .iter()
        .enumerate()
        .map(|(i, clip)| {
            let path = match backend.and_then(|b| b.audio_path(clip.id)) {
                Some(path) => path,
                None => {
                    missing.push((clip.start, clip.end, clip.name.clone()));
                    PathBuf::new()
                }
            };
            let loudness = facts
                .get(&clip.id)
                .and_then(|f| f.loudness)
                .or_else(|| backend.and_then(|b| b.track_loudness(clip.id).ok().flatten()));
            let rate = if i > 0 && i - 1 < timeline.transitions.len() {
                tempo_rate(timeline.clips[i - 1].bpm, clip.bpm)
            } else {
                1.0
            };
            ClipPlan {
                track: clip.id,
                path,
                start: clip.start,
                end: clip.end,
                source_start: clip.source_start,
                rate,
                bpm: clip.bpm,
                gain: AutoGain::compute(loudness),
            }
        })
        .collect();
    let transitions = timeline
        .transitions
        .iter()
        .enumerate()
        .map(|(i, tr)| TransitionPlan {
            outgoing: i,
            incoming: i + 1,
            start: tr.start,
            end: tr.end,
            beat_sec: tr.beat,
            eq: tr.prep.eq(),
            fx: tr.prep.fx(),
        })
        .collect();
    (
        MixPlan {
            clips,
            transitions,
            loop_range,
            auto_gain,
        },
        missing,
    )
}
