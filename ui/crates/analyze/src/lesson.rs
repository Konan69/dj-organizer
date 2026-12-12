use crate::{DecomposeOptions, decompose_mix};
use anyhow::{Context, Result, ensure};
use backend::{
    Backend, Id, LearnKind,
    lessons::{Exercise, Lesson, VideoClip, caption_context},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize)]
pub struct Passage {
    pub title: String,
    pub moment: u64,
    pub source: String,
    pub notes: String,
    pub captions: Option<String>,
    pub levels_dbfs: Vec<(u64, i32)>,
    pub frame_times_sec: Vec<u64>,
    #[serde(skip)]
    pub frames: Option<Vec<u8>>,
    pub matches: [Option<Id>; 2],
    pub offsets: [Option<f64>; 2],
}

#[derive(Deserialize)]
pub struct Plan {
    pub exercise: Exercise,
    pub guide: Vec<backend::lessons::GuideStep>,
    pub pair: [Id; 2],
    pub title: String,
    pub listen_for: String,
    pub try_it: String,
    pub reflect: String,
    pub cue_points: Option<[f64; 2]>,
    pub leave_gap: Option<bool>,
}

pub fn inspect(
    backend: &Backend,
    id: &str,
    moment: u64,
    clip: Option<(std::path::PathBuf, u64)>,
) -> Result<Passage> {
    let mut v = backend.learn_queue()?.videos.into_iter().find(|v| v.video_id == id)
        .context("Save this video in Learn first")?;
    if clip.is_none() && v.chapters.is_empty() && v.notes.trim().is_empty()
        && let Ok(updated) = backend.learn_refresh(id)
    {
        v = updated;
    }
    ensure!(v.duration.is_none_or(|d| d == 0 || moment < d), "Choose a point before the end of the video");
    let chapter = v.chapters.iter().rev().find(|c| c.start <= moment);
    let mut passage = Passage {
        source: chapter.map_or_else(|| v.title.clone(), |c| c.title.clone()),
        title: v.title,
        moment,
        notes: v.notes.chars().take(1200).collect(),
        captions: None,
        levels_dbfs: vec![],
        frame_times_sec: vec![],
        frames: None,
        matches: [None; 2],
        offsets: [None; 2],
    };
    let mut boundary = moment;
    if v.kind == LearnKind::Set {
        let mut segments = backend.get_mix_decomposition(id)?;
        if segments.is_empty() {
            segments = decompose_mix(backend, id, &DecomposeOptions::default())?;
        }
        if let Some(i) = (1..segments.len()).min_by_key(|&i| (segments[i].start_sec as u64).abs_diff(moment))
            .filter(|&i| (segments[i].start_sec as u64).abs_diff(moment) <= 8)
        {
            let a = &segments[i - 1];
            let b = &segments[i];
            boundary = b.start_sec as u64;
            passage.source = format!("{} → {}", a.title, b.title);
            passage.matches = [a.matched_track_id, b.matched_track_id];
            passage.offsets = [a.match_offset_sec.map(|s| s + b.start_sec - a.start_sec), b.match_offset_sec];
        }
    }
    if clip.is_none() && v.kind == LearnKind::Tutorial {
        passage.captions = caption_context(id, moment).ok().filter(|s| !s.trim().is_empty())
            .map(|s| s.chars().take(2200).collect());
    }
    let fetched = if clip.is_none() {
        VideoClip::fetch(id, moment).ok()
    } else {
        None
    };
    if let Some(video) = &fetched && let Some(frames) = video.contact_sheet() {
        passage.frame_times_sec = (0..video.count).step_by(60).take(6)
            .map(|i| video.start + i / VideoClip::FPS).collect();
        passage.frames = Some(frames);
    }
    if let Some((path, start)) = clip.or_else(|| fetched.as_ref().map(|c| (c.audio(), c.start)))
        && let Ok(pcm) = crate::decode::decode(&path)
    {
        let rate = pcm.rate as usize;
        passage.levels_dbfs = pcm.stereo.chunks_exact(rate * 2).enumerate().map(|(i, frame)| {
            let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
            (start + i as u64, (10.0 * power.max(1e-10).log10()).round() as i32)
        }).collect();
        let split = (boundary.saturating_sub(start) as usize * rate).min(pcm.mono.len());
        for (i, part) in [0..split, split..pcm.mono.len()].into_iter().enumerate() {
            if part.len() < 4 * rate { continue; }
            let hits = crate::match_pcm_to_library(backend, &pcm.mono[part.clone()], pcm.rate, 2)?;
            if let Some(hit) = hits.first()
                && hit.score >= 0.85
                && hits.get(1).is_none_or(|other| hit.score - other.score > 0.05)
                && passage.matches[i].is_none_or(|id| id == hit.track_id)
            {
                passage.matches[i] = Some(hit.track_id);
                passage.offsets[i] = Some(hit.offset_sec + (split - part.start) as f64 / rate as f64);
            }
        }
    }
    ensure!(
        passage.captions.is_some()
            || passage.levels_dbfs.iter().any(|&(second, _)| second == moment)
            || passage.frame_times_sec.iter().any(|&second| second.abs_diff(moment) < 4),
        "Couldn't read this part of the video. Try playing the clip again or choose a different moment."
    );
    Ok(passage)
}

pub fn save(backend: &Backend, id: &str, passage: Passage, mut plan: Plan) -> Result<Lesson> {
    for (field, limit) in [(&plan.title, 72), (&plan.listen_for, 280), (&plan.try_it, 280), (&plan.reflect, 180)] {
        ensure!(!field.trim().is_empty() && field.chars().count() <= limit, "The lesson needs a short title, listening prompt, move and replay question.");
    }
    use backend::lessons::Signal;
    ensure!(plan.guide.iter().flat_map(|step| &step.until).any(|signal|
        matches!(signal, Signal::Hear1 | Signal::Hear2)), "Include a step with audible playback (hear1 or hear2).");
    for step in &plan.guide {
        ensure!(!step.until.is_empty() && !step.title.trim().is_empty() && !step.instruction.trim().is_empty(),
            "Give each step a title, instruction and at least one controller condition.");
    }
    if plan.exercise == Exercise::Cut {
        let mut handoff = plan.guide.iter()
            .skip_while(|step| !step.until.iter().any(|s| matches!(s, Signal::Hear1)))
            .skip(1).flat_map(|step| &step.until);
        ensure!(handoff.clone().any(|s| matches!(s, Signal::Hear2))
            && handoff.any(|s| matches!(s, Signal::CrossRight | Signal::Fader1Down)),
            "For a cut, start with hear1, then include hear2 and either cross_right or fader1_down.");
    }
    for (i, track) in plan.pair.into_iter().enumerate() {
        ensure!(backend.audio_path(track).is_some_and(|p| p.is_file()), "Track {track} has no local audio.");
        if let Some(points) = &mut plan.cue_points {
            let analysis = backend.analysis(track)?;
            let t = points[i];
            points[i] = analysis.cues.iter().map(|c| c.time)
                .chain(analysis.phrases.iter().map(|p| p.start))
                .chain(analysis.beats.iter().filter(|b| b.beat == 1).map(|b| b.time))
                .filter(|v| (0.0..analysis.duration).contains(v) && (v-t).abs() < 0.05)
                .min_by(|a,b| (a-t).abs().total_cmp(&(b-t).abs()))
                .with_context(|| format!("Choose an actual cue or downbeat on track {track}, or leave cue_points unset."))?;
        }
    }
    let moment = passage.moment;
    let key = format!("{id}@{moment}");
    let evidence = match (passage.captions.is_some(), !passage.levels_dbfs.is_empty()) {
        (true, true) => "Captions and audio levels",
        (true, false) => "Captions",
        (false, true) => "Audio levels",
        (false, false) => "Video",
    };
    let evidence = if passage.frame_times_sec.is_empty() {
        evidence.into()
    } else {
        format!("{}   ·   {} frames", evidence, passage.frame_times_sec.len())
    };
    let lesson = Lesson {
        key,
        video_id: Some(id.into()),
        moment,
        exercise: plan.exercise,
        guide: plan.guide,
        source: passage.source,
        evidence,
        title: Some(plan.title),
        listen_for: Some(plan.listen_for),
        try_it: Some(plan.try_it),
        reflect: Some(plan.reflect),
        break_at: None,
        leave_gap: plan.leave_gap,
        cue_points: plan.cue_points,
        matches: passage.matches,
        pair: Some(plan.pair),
        offsets: passage.offsets,
        completed: false,
    };
    backend.save_lesson(&lesson)?;
    Ok(lesson)
}
