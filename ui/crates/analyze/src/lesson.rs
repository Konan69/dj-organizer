use crate::{DecomposeOptions, decompose_mix};
use anyhow::{Context, Result, ensure};
use backend::{
    Backend, Id, LearnKind,
    lessons::{Exercise, Lesson, caption_context},
};

fn quiet_break(path: &std::path::Path, clip_start: u64, moment: u64) -> Option<u64> {
    let pcm = crate::decode::decode(path).ok()?;
    let power: Vec<_> = pcm
        .stereo
        .chunks_exact((pcm.rate as usize * 2) / 10)
        .map(|frame| frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32)
        .collect();
    let mean = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    power
        .windows(30)
        .enumerate()
        .filter_map(|(i, window)| {
            let at = clip_start + (i as u64 + 15) / 10;
            let sides = mean(&window[..10]).min(mean(&window[20..]));
            let middle = mean(&window[10..20]);
            (at.abs_diff(moment) <= 8 && sides > 0.0001 && middle < 0.16 * sides).then_some((at, middle / sides))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(at, _)| at)
}

pub fn build_lesson(
    backend: &Backend,
    id: &str,
    moment: u64,
    requested: Option<Exercise>,
    preferred: Option<[Id; 2]>,
    mut listen_for: Option<String>,
    clip: Option<(std::path::PathBuf, u64)>,
) -> Result<Lesson> {
    ensure!(
        listen_for.as_ref().is_none_or(|s| !s.trim().is_empty() && s.chars().count() <= 220),
        "Give one listening prompt of at most 220 characters"
    );
    let mut v = backend
        .learn_queue()?
        .videos
        .into_iter()
        .find(|v| v.video_id == id)
        .context("Save this video in Learn first")?;
    if v.chapters.is_empty()
        && !v.notes.lines().any(|l| l.trim_start().starts_with(char::is_numeric))
        && let Ok(refreshed) = backend.learn_refresh(id)
    {
        v = refreshed;
    }
    ensure!(v.duration.is_none_or(|d| d == 0 || moment < d), "Choose a point before the end of the video");
    let chapter = v.chapters.iter().rev().find(|c| c.start <= moment);
    let is_mix = v.kind == LearnKind::Set
        && (v.chapters.iter().any(|c| c.title.contains(" - ") || c.title.contains(" – "))
            || v.notes.lines().any(|l| l.contains(':') && l.contains(" - ")));
    let mut source = chapter.map_or_else(|| v.title.clone(), |c| c.title.clone());
    let mut matches = [None; 2];
    let mut offsets = [None; 2];
    let mut evidence = "Practice suggestion".to_string();
    let mut exercise = None;
    if is_mix {
        let mut segments = backend.get_mix_decomposition(id)?;
        if segments.is_empty() {
            segments = decompose_mix(backend, id, &DecomposeOptions::default())?;
        }
        if segments.len() >= 2 {
            let i = (1..segments.len()).min_by_key(|&i| (segments[i].start_sec as u64).abs_diff(moment)).unwrap();
            let a = &segments[i - 1];
            let b = &segments[i];
            source = format!("{} → {}", a.title, b.title);
            evidence = format!("Tracklist at {}:{:02}", b.start_sec as u64 / 60, b.start_sec as u64 % 60);
            matches = [a.matched_track_id, b.matched_track_id];
            offsets = [a.match_offset_sec.map(|s| s + b.start_sec - a.start_sec), b.match_offset_sec];
            if a.bpm.zip(b.bpm).is_some_and(|(a, b)| (a - b).abs() < 5.0) {
                exercise = Some(Exercise::Blend);
            }
        }
    } else {
        if let Some(ch) = chapter {
            exercise = Exercise::for_text(&ch.title);
            evidence = "Video chapter".into();
        }
        if exercise.is_none()
            && requested.is_none()
            && let Ok(words) = caption_context(id, moment)
            && let Some(skill) = Exercise::for_text(&words)
        {
            exercise = Some(skill);
            evidence = "Captions near this moment".into();
        }
        if exercise.is_none() {
            exercise = Exercise::for_text(&format!("{} {}", v.title, v.notes));
            if exercise.is_some() {
                evidence = "Video title and notes".into();
            }
        }
    }
    let break_at = if is_mix { clip.and_then(|(path, start)| quiet_break(&path, start, moment)) } else { None };
    if let Some(at) = break_at
        && requested.is_none()
        && listen_for.is_none()
    {
        exercise = Some(Exercise::Cut);
        listen_for = Some(format!(
            "Hear how the mix gets quieter around {}:{:02}? Try leaving a beat of space before the new track, then compare it with a direct cut.",
            at / 60,
            at % 60
        ));
    }
    let exercise = requested.or(exercise).unwrap_or(Exercise::Cut);
    if requested.is_some() {
        evidence = "Selected exercise".into();
    }
    let candidates = backend.suggestion_model()?.tracks;
    let usable =
        |id: Id| candidates.iter().any(|t| t.track_id == id) && backend.audio_path(id).is_some_and(|p| p.is_file());
    let preferred = preferred.or_else(|| backend.draft(None).ok()?.track_ids.first_chunk().copied());
    let mut pair = matches.map(|m| m.filter(|&id| usable(id)));
    for i in 0..2 {
        if pair[i].is_some() {
            continue;
        }
        let other = pair[1 - i];
        let bpm = other.and_then(|id| candidates.iter().find(|t| t.track_id == id)?.bpm);
        let mut choices: Vec<_> =
            candidates.iter().filter(|t| t.beat_source.is_some() && Some(t.track_id) != other).collect();
        choices.sort_by_key(|t| {
            let diff = t.bpm.zip(bpm).map_or(0, |(a, b)| ((a - b).abs() * 10.0) as i32);
            let mismatch = matches!(exercise, Exercise::Bass | Exercise::Blend) && diff > 50;
            (mismatch, preferred.is_none_or(|p| p[i] != t.track_id), diff, t.track_id)
        });
        pair[i] = choices.into_iter().find(|t| usable(t.track_id)).map(|t| t.track_id);
    }
    if matches!(exercise, Exercise::Cue | Exercise::Loop) && (pair[0].is_none() || pair[1].is_none()) {
        pair = [pair[0].or(pair[1]); 2];
    }
    let key = format!("{id}@{moment}");
    let completed = backend.lessons()?.iter().any(|l| l.key == key && l.exercise == exercise && l.completed);
    let lesson = Lesson {
        key,
        video_id: Some(id.into()),
        moment,
        exercise,
        source,
        evidence,
        listen_for,
        break_at,
        matches,
        pair: pair[0].zip(pair[1]).map(|(a, b)| [a, b]),
        offsets,
        completed,
    };
    backend.save_lesson(&lesson)?;
    Ok(lesson)
}
