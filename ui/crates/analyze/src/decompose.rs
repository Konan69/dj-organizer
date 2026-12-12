use std::path::PathBuf;

use anyhow::{Context, Result};
use backend::Backend;
use backend::practice::MixSegment;

use crate::decode;
use crate::match_pcm_to_library;

#[derive(Debug, Clone, Default)]
pub struct DecomposeOptions {
    pub audio_path: Option<PathBuf>,
    pub use_audio_match: bool,
}

pub fn decompose_mix(
    backend: &Backend,
    video_id: &str,
    options: &DecomposeOptions,
) -> Result<Vec<MixSegment>> {
    let video = backend
        .learn_queue()?
        .videos
        .into_iter()
        .find(|video| video.video_id == video_id)
        .with_context(|| format!("Not in the watchlist: {video_id}"))?;
    let mut entries: Vec<_> = if video.chapters.is_empty() {
        video.notes.lines().filter_map(timestamped_line).collect()
    } else {
        video
            .chapters
            .iter()
            .map(|chapter| (chapter.start, chapter.title.as_str()))
            .collect()
    };
    entries.sort_by_key(|&(start, _)| start);

    let decoded_audio = options
        .audio_path
        .as_deref()
        .filter(|_| options.use_audio_match)
        .map(decode::decode)
        .transpose()?;
    if entries.is_empty() {
        let Some(pcm) = &decoded_audio else {
            return backend.get_mix_decomposition(video_id);
        };
        let hits = crate::fingerprint::scan_mix(backend, pcm)?;
        let tracks = backend.state()?.tracks;
        let mut segments: Vec<MixSegment> = Vec::new();
        let duration = pcm.mono.len() as f64 / f64::from(pcm.rate);
        for (second, hit) in hits.into_iter().enumerate() {
            let matched_track_id = hit.map(|(id, _, _)| id);
            if let Some(previous) = segments.last_mut() {
                if previous.matched_track_id == matched_track_id {
                    continue;
                }
                previous.end_sec = Some(second as f64);
            }
            let track = matched_track_id.and_then(|id| tracks.iter().find(|t| t.id == id));
            let info = matched_track_id
                .map(|id| backend.track_info(id))
                .transpose()?
                .unwrap_or_default();
            segments.push(MixSegment {
                idx: segments.len(),
                start_sec: second as f64,
                end_sec: Some(duration),
                title: track.map_or("Unidentified", |t| t.name()).to_owned(),
                artist: track.and_then(|t| t.artist.clone()).unwrap_or_default(),
                transition_kind: String::new(),
                transition_bars: None,
                coaching_note: boundary_evidence(pcm, second as f64),
                matched_track_id,
                match_score: hit.map(|(_, score, _)| score),
                match_offset_sec: hit.map(|(_, _, offset)| offset),
                bpm: info.bpm,
                key_label: info.key,
            });
        }
        return backend.replace_mix_decomposition(video_id, &segments);
    }
    let tracks: Vec<_> = backend
        .state()?
        .tracks
        .into_iter()
        .map(|track| {
            let title = normalize(track.name());
            let artist = normalize(track.artist.as_deref().unwrap_or(""));
            (track.id, title, artist)
        })
        .collect();
    let mut segments: Vec<MixSegment> = Vec::with_capacity(entries.len());
    for (idx, &(start_sec, label)) in entries.iter().enumerate() {
        let start_sec = start_sec as f64;
        let end_sec = entries
            .get(idx + 1)
            .map(|entry| entry.0)
            .or(video.duration)
            .map(|seconds| seconds as f64)
            .filter(|end| *end > start_sec);
        let (artist, title) = track_label(label);
        let title_tokens = normalize(title);
        let artist_tokens = normalize(artist);
        let text_match = tracks
            .iter()
            .filter_map(|(id, track_title, track_artist)| {
                let title_score = similarity(&title_tokens, track_title);
                if title_score < 0.75 {
                    return None;
                }
                let artist_score = if artist_tokens.is_empty() || track_artist.is_empty() {
                    0.5
                } else {
                    similarity(&artist_tokens, track_artist)
                };
                Some((*id, 0.9 * title_score + 0.1 * artist_score))
            })
            .max_by(|left, right| {
                left.1
                    .total_cmp(&right.1)
                    .then_with(|| right.0.cmp(&left.0))
            });

        let mut matched_track_id = text_match.map(|(id, _)| id);
        let mut match_score = text_match.map(|(_, score)| score);
        let mut match_offset_sec = None;
        if let Some(pcm) = decoded_audio.as_ref() {
            let duration = end_sec.map_or(20.0, |end| (end - start_sec).min(20.0));
            let rate = f64::from(pcm.rate);
            let start = ((start_sec * rate).round() as usize).min(pcm.mono.len());
            let end = (start + (duration.max(0.0) * rate).round() as usize).min(pcm.mono.len());
            let slice = &pcm.mono[start..end];
            if !slice.is_empty()
                && let Some(audio) = match_pcm_to_library(backend, slice, pcm.rate, 1)?.pop()
                && audio.score >= 0.75
                && (matched_track_id == Some(audio.track_id)
                    || match_score.is_none_or(|score| audio.score > score))
            {
                matched_track_id = Some(audio.track_id);
                match_score = Some(match_score.unwrap_or_default().max(audio.score));
                match_offset_sec = Some(audio.offset_sec);
            }
        }
        let info = matched_track_id
            .map(|id| backend.track_info(id))
            .transpose()?
            .unwrap_or_default();
        segments.push(MixSegment {
            idx,
            start_sec,
            end_sec,
            title: title.to_owned(),
            artist: artist.to_owned(),
            transition_kind: String::new(),
            transition_bars: None,
            coaching_note: decoded_audio
                .as_ref()
                .map(|pcm| boundary_evidence(pcm, start_sec))
                .unwrap_or_default(),
            matched_track_id,
            match_score,
            match_offset_sec,
            bpm: info.bpm,
            key_label: info.key,
        });
    }
    backend.replace_mix_decomposition(video_id, &segments)
}

fn timestamped_line(line: &str) -> Option<(u64, &str)> {
    let (timestamp, label) = line.trim().split_once(char::is_whitespace)?;
    let mut parts = timestamp.rsplit(':');
    let seconds = parts.next()?.parse::<u64>().ok()?;
    let minutes = parts.next()?.parse::<u64>().ok()?;
    let hours = parts.next().map(str::parse::<u64>).transpose().ok()?;
    let label = label.trim();
    if parts.next().is_some()
        || seconds >= 60
        || hours.is_some_and(|_| minutes >= 60)
        || label.is_empty()
    {
        return None;
    }
    let start = hours
        .unwrap_or_default()
        .checked_mul(3600)?
        .checked_add(minutes.checked_mul(60)?)?
        .checked_add(seconds)?;
    Some((start, label))
}

fn track_label(label: &str) -> (&str, &str) {
    for separator in [" - ", " – ", " — "] {
        if let Some((artist, title)) = label.split_once(separator) {
            return (artist.trim(), title.trim());
        }
    }
    if let Some((title, artist)) = label.split_once(" by ") {
        return (artist.trim(), title.trim());
    }
    ("", label.trim())
}

fn normalize(text: &str) -> Vec<String> {
    text.split(|ch: char| !ch.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn similarity(left: &[String], right: &[String]) -> f32 {
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left == right {
        return 1.0;
    }
    let (short, long) = if left.len() <= right.len() {
        (left, right)
    } else {
        (right, left)
    };
    if short.len() >= 2 && long.windows(short.len()).any(|window| window == short) {
        return 0.78 + 0.17 * (short.len() as f32 / long.len() as f32);
    }
    let mut used = vec![false; long.len()];
    let mut overlap = 0usize;
    for word in short {
        if let Some(pos) = long
            .iter()
            .enumerate()
            .position(|(idx, candidate)| !used[idx] && candidate == word)
        {
            used[pos] = true;
            overlap += 1;
        }
    }
    2.0 * overlap as f32 / (left.len() + right.len()) as f32
}

fn boundary_evidence(pcm: &decode::Pcm, second: f64) -> String {
    let rate = pcm.rate as usize;
    let at = (second * f64::from(pcm.rate)) as usize;
    if at < rate || at.saturating_add(rate) > pcm.mono.len() {
        return String::new();
    }
    let bands = crate::waveform::curves(&pcm.mono[at - rate..at + rate], pcm.rate);
    let peaks = |start: usize| {
        let peak = |band: usize| bands[band].data[start..start + 25].iter().max().unwrap();
        format!("{}/{}/{}", peak(0), peak(1), peak(2))
    };
    format!(
        "Low/mid/high peaks (%), one second before and after {second:.1}s: {} → {}",
        peaks(0),
        peaks(25)
    )
}
