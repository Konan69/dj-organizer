use std::process::Command;

use anyhow::{Context, Result, ensure};
use backend::{Backend, Id as TrackId, lessons::with_audio_excerpt};
use serde::Serialize;

use crate::{AudioEvidence, audio_evidence::measure, decode};

#[derive(Serialize)]
pub struct PairAudition {
    pub tracks: [TrackId; 2],
    pub starts: [f64; 2],
    pub bpms_at_start: [Option<f64>; 2],
    pub second_track_tempo_ratio: Option<f64>,
    pub audio: AudioEvidence,
}

fn bpm_at(backend: &Backend, track: TrackId, at: f64) -> Result<Option<f64>> {
    Ok(backend
        .analysis(track)?
        .beats
        .into_iter()
        .min_by(|a, b| (a.time - at).abs().total_cmp(&(b.time - at).abs()))
        .map(|beat| beat.bpm)
        .filter(|bpm| *bpm > 0.0))
}

pub fn audition(
    backend: &Backend,
    tracks: [TrackId; 2],
    starts: [f64; 2],
    match_tempo: bool,
    listen: bool,
) -> Result<PairAudition> {
    ensure!(starts.iter().all(|s| s.is_finite() && *s >= 0.0), "Choose start times inside each track");
    let [first, second] = tracks.map(|track| backend.audio_path(track).context("Track audio unavailable"));
    let (first, second) = (first?, second?);
    let bpms_at_start = [bpm_at(backend, tracks[0], starts[0])?, bpm_at(backend, tracks[1], starts[1])?];
    let ratio = match (match_tempo, bpms_at_start) {
        (false, _) => None,
        (true, [Some(a), Some(b)]) => Some(a / b),
        (true, _) => anyhow::bail!("Analyze both tracks before matching tempo"),
    };
    let filter = format!(
        "[0]atrim=start={:.3},asetpts=PTS-STARTPTS[a];[1]atrim=start={:.3},asetpts=PTS-STARTPTS{}[b];[a][b]amix=inputs=2:duration=shortest",
        starts[0].fract(),
        starts[1].fract(),
        ratio.map(|r| format!(",atempo={r:.6}")).unwrap_or_default(),
    );
    let audio = with_audio_excerpt(&first, starts[0] as u64, |wav_a| {
        with_audio_excerpt(&second, starts[1] as u64, |wav_b| {
            let mixed = wav_a.with_file_name("pair.wav");
            let mut cmd = Command::new("ffmpeg");
            #[cfg(windows)]
            std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
            let status = cmd
                .args(["-nostdin", "-v", "error", "-i"]).arg(wav_a).arg("-i").arg(wav_b)
                .args(["-filter_complex", &filter, "-ar", "48000", "-ac", "2"]).arg(&mixed)
                .status().context("FFmpeg is required to audition two tracks")?;
            ensure!(status.success(), "Could not mix these passages");
            let pcm = decode::decode(&mixed)?;
            measure(backend, &pcm, &mixed, 0, listen)
        })
    })?;
    Ok(PairAudition {
        tracks,
        starts,
        bpms_at_start,
        second_track_tempo_ratio: ratio.map(|r| (r * 10_000.0).round() / 10_000.0),
        audio,
    })
}
