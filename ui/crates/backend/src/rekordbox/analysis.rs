use crate::Backend;
use std::path::{Component, Path, PathBuf};

use anyhow::{Result, bail};
use rbox::Anlz;
use rbox::anlz::{Mood, Waveform3BandColumn};

use crate::rekordbox::dump::track_by_path;
use crate::rekordbox::model::{
    Analysis, AnalysisBands, AnalysisBeat, AnalysisPhrase, AnalysisStatus, NativeTrack, Waveform,
};

const BANDS_RATE: usize = 25;

impl Backend {
    pub fn analysis(&self, track: crate::model::TrackId) -> Result<Analysis> {
        let stored = self
            .store
            .lock()
            .unwrap()
            .track(track)?
            .filter(|t| !t.missing)
            .ok_or_else(|| anyhow::anyhow!("track not found"))?;
        let path = &stored.path;
        let duration = stored.duration;
        let db = self.rekordbox_master()?;
        let native = track_by_path(&db, path)?;
        let duration = duration
            .or_else(|| native.as_ref().and_then(|t| t.length).map(|l| l as f64))
            .unwrap_or(0.0);
        let raw = match native {
            None => Raw::missing("This track is not matched to the saved Rekordbox library."),
            Some(NativeTrack {
                analysis_data_path: None,
                cues,
                ..
            }) => Raw {
                cues,
                ..Raw::missing(
                    "No analysis location is linked in the saved Rekordbox facts. Refresh facts first; if still missing, check this track in Rekordbox.",
                )
            },
            Some(track) => {
                let share = db.share_directory();
                let mut raw = match share.as_deref().map(|share| {
                    resolve(
                        share,
                        track.analysis_data_path.as_deref().unwrap_or_default(),
                    )
                }) {
                    Some(Ok(dat)) => read(&dat),
                    Some(Err(error)) => Raw::missing(&error.to_string()),
                    None => Raw::missing("Rekordbox share directory unavailable"),
                };
                raw.cues = track.cues;
                raw
            }
        };
        Ok(summarize(raw, duration))
    }
}

struct Raw {
    status: AnalysisStatus,
    beats: Vec<AnalysisBeat>,
    phrases: Vec<AnalysisPhrase>,
    waveform: Option<Waveform>,
    bands: Option<(Vec<Vec<f32>>, Option<f64>)>,
    issues: Vec<String>,
    cues: Vec<crate::rekordbox::model::NativeCue>,
}

impl Raw {
    fn missing(reason: &str) -> Self {
        Self {
            status: AnalysisStatus::Missing,
            beats: Vec::new(),
            phrases: Vec::new(),
            waveform: None,
            bands: None,
            issues: vec![reason.to_owned()],
            cues: Vec::new(),
        }
    }
}

fn resolve(share: &Path, location: &str) -> Result<PathBuf> {
    let location = location.replace('\\', "/");
    let relative = Path::new(location.trim_start_matches('/'));
    if !relative.starts_with("PIONEER/USBANLZ")
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        bail!("analysisDataPath is outside the Rekordbox USBANLZ directory");
    }
    if !relative
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("ANLZ0000.DAT"))
    {
        bail!("analysisDataPath must name ANLZ0000.DAT");
    }
    Ok(share.join(relative))
}

fn read(dat: &Path) -> Raw {
    let ext = dat.with_extension("EXT");
    let files: Vec<_> = [dat, ext.as_path()]
        .into_iter()
        .filter(|p| p.is_file())
        .collect();
    if files.is_empty() {
        return Raw::missing("mapped analysis files are missing");
    }
    let mut issues = Vec::new();
    let mut beats = Vec::new();
    let mut phrases = Vec::new();
    let mut waveform = None;
    let mut structure = None;
    for file in files {
        let name = file
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let mut anlz = match Anlz::load(file) {
            Ok(anlz) => anlz,
            Err(error) => {
                issues.push(format!("{name}: {error}"));
                continue;
            }
        };
        if beats.is_empty() {
            match anlz.get_beat_grid() {
                Ok(Some(grid)) => {
                    beats = grid
                        .beats
                        .iter()
                        .map(|beat| AnalysisBeat {
                            time: f64::from(beat.time) / 1000.0,
                            beat: beat.beat_number as u8,
                            bpm: f64::from(beat.tempo) / 100.0,
                        })
                        .collect()
                }
                Ok(None) => (),
                Err(error) => issues.push(format!("{name}/PQTZ: {error}")),
            }
        }
        if structure.is_none() {
            match anlz.get_song_structure() {
                Ok(found) => structure = found.cloned(),
                Err(error) => issues.push(format!("{name}/PSSI: {error}")),
            }
        }
        if waveform.is_none() {
            match anlz.get_waveform_preview() {
                Ok(Some(preview)) => {
                    let values: Vec<f32> =
                        preview.data.iter().map(|c| f32::from(c.height())).collect();
                    let samples = if values.len() <= 400 {
                        values
                    } else {
                        (0..400)
                            .map(|i| {
                                values[i * values.len() / 400..(i + 1) * values.len() / 400]
                                    .iter()
                                    .copied()
                                    .fold(0.0, f32::max)
                            })
                            .collect()
                    };
                    waveform = Some(Waveform { samples });
                }
                Ok(None) => (),
                Err(error) => issues.push(format!("{name}/PWAV: {error}")),
            }
        }
    }
    let two_ex = dat.with_extension("2EX");
    let bands = two_ex
        .is_file()
        .then(|| three_band(&two_ex, &mut issues))
        .flatten();
    if let Some(structure) = structure {
        if beats.is_empty() {
            issues.push("PSSI is present but PQTZ beat timing is unavailable".into());
        } else {
            let count = structure.phrases.len();
            for (index, phrase) in structure.phrases.iter().enumerate() {
                let next = structure
                    .phrases
                    .get(index + 1)
                    .map_or(structure.end_beat, |p| p.beat);
                let (Some(start), Some(end)) = (
                    beats.get(usize::from(phrase.beat).wrapping_sub(1)),
                    beats.get(usize::from(next.max(phrase.beat)).wrapping_sub(1)),
                ) else {
                    issues.push(format!(
                        "PSSI: phrase {} of {count} has no PQTZ beat",
                        index + 1
                    ));
                    phrases.clear();
                    break;
                };
                phrases.push(AnalysisPhrase {
                    start: start.time,
                    end: end.time.max(start.time),
                    label: phrase_label(structure.mood, phrase),
                    kind: phrase.kind,
                    mood: structure.mood as u16,
                });
            }
        }
    }
    let missing: Vec<_> = [
        ("beat grid", beats.is_empty()),
        ("phrases", phrases.is_empty()),
        ("waveform preview", waveform.is_none()),
    ]
    .into_iter()
    .filter_map(|(name, absent)| absent.then_some(name))
    .collect();
    if !missing.is_empty() {
        issues.push(format!("missing {}", missing.join(", ")));
    }
    Raw {
        status: if issues.is_empty() {
            AnalysisStatus::Ready
        } else {
            AnalysisStatus::Partial
        },
        beats,
        phrases,
        waveform,
        bands,
        issues,
        cues: Vec::new(),
    }
}

fn three_band(file: &Path, issues: &mut Vec<String>) -> Option<(Vec<Vec<f32>>, Option<f64>)> {
    let name = file
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut anlz = match Anlz::load(file) {
        Ok(anlz) => anlz,
        Err(error) => {
            issues.push(format!("{name}: {error}"));
            return None;
        }
    };
    let split = |data: &[Waveform3BandColumn]| -> Vec<Vec<f32>> {
        vec![
            data.iter().map(|c| f32::from(c.low())).collect(),
            data.iter().map(|c| f32::from(c.mid())).collect(),
            data.iter().map(|c| f32::from(c.high())).collect(),
        ]
    };
    match anlz.get_waveform_3band_detail() {
        Ok(Some(detail)) => {
            let rate = (detail.unknown >> 16) as usize;
            if rate > 0 {
                return Some(scale(
                    downsample(split(&detail.data), rate),
                    Some(BANDS_RATE as f64),
                ));
            }
            issues.push(format!("{name}/PWV7: PWV7 declares 0 entries per second"));
        }
        Ok(None) => (),
        Err(error) => issues.push(format!("{name}/PWV7: {error}")),
    }
    match anlz.get_waveform_3band_preview() {
        Ok(Some(preview)) => Some(scale(split(&preview.data), None)),
        Ok(None) => None,
        Err(error) => {
            issues.push(format!("{name}/PWV6: {error}"));
            None
        }
    }
}

fn downsample(bands: Vec<Vec<f32>>, rate: usize) -> Vec<Vec<f32>> {
    let count = bands[0].len();
    let columns = (count * BANDS_RATE).div_ceil(rate);
    bands
        .into_iter()
        .map(|band| {
            (0..columns)
                .map(|i| {
                    let start = i * rate / BANDS_RATE;
                    let end = ((i + 1) * rate / BANDS_RATE).max(start + 1).min(count);
                    band[start.min(count)..end]
                        .iter()
                        .copied()
                        .fold(0.0, f32::max)
                })
                .collect()
        })
        .collect()
}

fn scale(bands: Vec<Vec<f32>>, rate: Option<f64>) -> (Vec<Vec<f32>>, Option<f64>) {
    let peak = bands.iter().flatten().copied().fold(0.0, f32::max);
    let scaled = bands
        .into_iter()
        .map(|band| {
            band.into_iter()
                .map(|v| {
                    if peak > 0.0 {
                        (f64::from(v) * 100.0 / f64::from(peak)).round_ties_even() as f32
                    } else {
                        0.0
                    }
                })
                .collect()
        })
        .collect();
    (scaled, rate)
}

fn phrase_label(mood: Mood, phrase: &rbox::anlz::Phrase) -> String {
    let first = phrase.k1 == 1;
    match (mood, phrase.kind) {
        (Mood::High, 1) => if first { "Intro 1" } else { "Intro 2" }.into(),
        (Mood::High, 2) => match (phrase.k2, phrase.k3) {
            (0, 0) => "Up 1",
            (0, 1) => "Up 2",
            (1, 0) => "Up 3",
            _ => "Up",
        }
        .into(),
        (Mood::High, 3) => "Down".into(),
        (Mood::High, 5) => if first { "Chorus 2" } else { "Chorus 1" }.into(),
        (Mood::High, 6) => if first { "Outro 1" } else { "Outro 2" }.into(),
        (Mood::High, _) => "Unclassified phrase".into(),
        (_, 1) => "Intro".into(),
        (Mood::Mid, 2..=7) => format!("Verse {}", phrase.kind - 1),
        (Mood::Low, 2..=4) => "Verse 1".into(),
        (Mood::Low, 5..=7) => "Verse 2".into(),
        (_, 8) => "Bridge".into(),
        (_, 9) => "Chorus".into(),
        (_, 10) => "Outro".into(),
        _ => "Unclassified phrase".into(),
    }
}

fn summarize(raw: Raw, duration: f64) -> Analysis {
    let valid = |time: f64| time.is_finite() && time >= 0.0 && (duration <= 0.0 || time < duration);
    let beats: Vec<_> = raw.beats.into_iter().filter(|b| valid(b.time)).collect();
    let phrases: Vec<_> = raw
        .phrases
        .into_iter()
        .filter(|p| valid(p.start) && p.end.is_finite() && p.end > p.start)
        .map(|p| AnalysisPhrase {
            end: if duration > 0.0 {
                p.end.min(duration)
            } else {
                p.end
            },
            ..p
        })
        .collect();
    let total = raw.cues.len();
    let mut cues: Vec<_> = raw.cues.into_iter().filter(|c| valid(c.time)).collect();
    cues.sort_by(|a, b| a.time.total_cmp(&b.time));
    let mut issues = raw.issues;
    if cues.len() != total {
        issues.push("Some saved cues are outside this audio file's duration.".into());
    }
    let bands = raw.bands.and_then(|(mut bands, rate)| {
        let rate = match rate {
            Some(rate) => rate,
            None if duration > 0.0 && !bands[0].is_empty() => bands[0].len() as f64 / duration,
            None => return None,
        };
        let high = bands.pop()?;
        let mid = bands.pop()?;
        let low = bands.pop()?;
        Some(AnalysisBands {
            rate,
            low,
            mid,
            high,
        })
    });
    let status = if raw.status == AnalysisStatus::Missing && !cues.is_empty() {
        AnalysisStatus::Partial
    } else {
        raw.status
    };
    Analysis {
        status,
        duration,
        beats,
        phrases,
        cues,
        waveform: raw.waveform,
        bands,
        issues,
    }
}
