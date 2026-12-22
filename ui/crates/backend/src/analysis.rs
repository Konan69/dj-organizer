use std::borrow::Cow;
use std::collections::HashMap;

use anyhow::{Result, anyhow, ensure};
use rusqlite::types::{FromSql, FromSqlError, FromSqlResult, ToSql, ToSqlOutput, ValueRef};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::model::TrackId;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Source {
    UserEdit,
    Model(String),
    Rekordbox,
}

impl Source {
    const USER_EDIT: &str = "user-edit";
    const MODEL_PREFIX: &str = "headroom-model-";
    const REKORDBOX: &str = "rekordbox";

    pub fn as_str(&self) -> Cow<'static, str> {
        match self {
            Self::UserEdit => Cow::Borrowed(Self::USER_EDIT),
            Self::Model(version) => Cow::Owned(format!("{}{version}", Self::MODEL_PREFIX)),
            Self::Rekordbox => Cow::Borrowed(Self::REKORDBOX),
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            Self::USER_EDIT => Some(Self::UserEdit),
            Self::REKORDBOX => Some(Self::Rekordbox),
            _ => text
                .strip_prefix(Self::MODEL_PREFIX)
                .map(|version| Self::Model(version.to_owned())),
        }
    }
}

pub(crate) const SOURCE_RANK: &str = "CASE WHEN source='user-edit' THEN 0 WHEN source LIKE 'headroom-model-%' THEN 1 ELSE 2 END";

pub(crate) fn winning_source(table: &str, track: &str, filter: &str) -> String {
    format!(
        "(SELECT source FROM {table} WHERE track_id={track}{filter} ORDER BY {SOURCE_RANK},source DESC LIMIT 1)"
    )
}

pub(crate) fn merged_field(field: &str, track: &str) -> String {
    format!(
        "(SELECT {field} FROM track_info WHERE track_id={track} AND {field} IS NOT NULL ORDER BY {SOURCE_RANK},source DESC LIMIT 1)"
    )
}

impl ToSql for Source {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        Ok(ToSqlOutput::from(self.as_str().into_owned()))
    }
}

impl FromSql for Source {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        let text = value.as_str()?;
        Self::parse(text).ok_or_else(|| FromSqlError::Other(format!("unknown source {text}").into()))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CueKind {
    Hot,
    Memory,
}

impl FromSql for CueKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_str()? {
            "hot" => Ok(Self::Hot),
            "memory" => Ok(Self::Memory),
            other => Err(FromSqlError::Other(format!("unknown cue kind {other}").into())),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cue {
    pub id: String,
    pub time: f64,
    pub end_time: Option<f64>,
    pub kind: CueKind,
    pub index: Option<u8>,
    pub label: String,
    pub comment: Option<String>,
    pub color: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisStatus {
    Ready,
    Partial,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBeat {
    pub time: f64,
    pub beat: u8,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisPhrase {
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub kind: u16,
    pub mood: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeySegment {
    pub start: f64,
    pub end: Option<f64>,
    pub key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Loudness {
    pub integrated_lufs: Option<f64>,
    pub peak_db: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waveform {
    pub samples: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBands {
    pub rate: f64,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub rate: Option<f64>,
    pub values: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverviewWave {
    pub rgb: Vec<[u8; 3]>,
}

/// DaJent 7 Bipolar Vibe Axes (0.0 .. 1.0).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct VibeAxes {
    pub bright: f32,
    pub driving: f32,
    pub hard: f32,
    pub vocal: f32,
    pub electronic: f32,
    pub hypnotic: f32,
    pub percussive: f32,
}

impl VibeAxes {
    pub fn chips(&self) -> Vec<&'static str> {
        let mut out = Vec::with_capacity(7);
        let pairs = [
            (self.bright, "Bright", Some("Dark")),
            (self.driving, "Driving", Some("Chilled")),
            (self.hard, "Hard", Some("Smooth")),
            (self.vocal, "Vocal", Some("Instr.")),
            (self.electronic, "Elec.", Some("Organic")),
            (self.hypnotic, "Hypnotic", None),
            (self.percussive, "Percussive", Some("Melodic")),
        ];
        for (val, hi, lo) in pairs {
            if val >= 0.56 {
                out.push(hi);
            } else if let Some(l) = lo
                && val <= 0.44
            {
                out.push(l);
            }
        }
        out
    }

    pub fn matches_chip(&self, chip: &str) -> bool {
        match chip {
            "Bright" => self.bright >= 0.56,
            "Dark" => self.bright <= 0.44,
            "Driving" => self.driving >= 0.56,
            "Chilled" => self.driving <= 0.44,
            "Hard" => self.hard >= 0.56,
            "Smooth" => self.hard <= 0.44,
            "Vocal" => self.vocal >= 0.56,
            "Instr." => self.vocal <= 0.44,
            "Elec." => self.electronic >= 0.56,
            "Organic" => self.electronic <= 0.44,
            "Hypnotic" => self.hypnotic >= 0.56,
            "Percussive" => self.percussive >= 0.56,
            "Melodic" => self.percussive <= 0.44,
            _ => true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MagicCue {
    pub slot: u8,
    pub time_sec: f64,
    pub label: String,
    pub color: u8,
}

/// Complete TrackBrain-Nano v3 extended metadata stored per track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackBrainMeta {
    pub energy_1_10: f32,
    pub vibes: VibeAxes,
    pub primary_camelot: String,
    pub second_key: Option<String>,
    pub second_camelot: Option<String>,
    pub second_key_conf: f32,
    pub a4_tuning_hz: f32,
    pub cents_offset: i32,
    pub automix_in_sec: f64,
    pub automix_out_sec: f64,
    pub vocal_pct: f32,
    pub kick_pct: f32,
    pub magic_cues: Vec<MagicCue>,
    /// 6.25 Hz (160 ms) studio vocal activity curve (0..255).
    pub vocal_curve_6hz: Vec<u8>,
    /// 6.25 Hz (160 ms) studio kick/drum activity curve (0..255).
    pub kick_curve_6hz: Vec<u8>,
    /// 256-d L2-normalized Mix-Out (Outro) Track Match embedding.
    pub match_out: Vec<f32>,
    /// 256-d L2-normalized Mix-In (Intro) Track Match embedding.
    pub match_in: Vec<f32>,
}

/// Lightweight per-track summary loaded in bulk for Library rows & Set Builder Energy Arc.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackEnergyVibe {
    pub energy_1_10: f32,
    pub vibes: VibeAxes,
    pub primary_camelot: String,
    pub second_camelot: Option<String>,
    pub cents_offset: i32,
    pub vocal_pct: f32,
    pub bpm: Option<f64>,
    pub key: Option<String>,
}

/// Ranked Track Match suggestion for transitioning out of a reference track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackMatchCandidate {
    pub track_id: TrackId,
    pub score: f32,
    pub embed_sim: f32,
    pub bpm_delta_pct: f32,
    pub key_shift_semitones: Option<i8>,
    pub energy_delta: f32,
    pub camelot: String,
    pub energy_1_10: f32,
    pub bpm: Option<f64>,
    pub reason: String,
}

/// Parse a Camelot code (`"8A"`, `"12B"`) or musical key (`"Am"`, `"F#m"`, `"C"`) into `(hour 1..=12, is_major)`.
pub fn parse_camelot(code: &str) -> Option<(i32, bool)> {
    let compact: String = code.split_whitespace().collect();
    if let Some((num_str, suffix)) = compact.split_at_checked(compact.len().checked_sub(1)?) {
        if let Ok(num @ 1..=12) = num_str.parse::<i32>() {
            match suffix {
                "A" | "a" => return Some((num, false)),
                "B" | "b" => return Some((num, true)),
                _ => {}
            }
        }
    }
    let mut key = compact.replace('♭', "b").replace('♯', "#");
    key.make_ascii_lowercase();
    for (suffix, replacement) in [("major", ""), ("maj", ""), ("minor", "m"), ("min", "m")] {
        if let Some(base) = key.strip_suffix(suffix) {
            key = format!("{base}{replacement}");
            break;
        }
    }
    let pair = match key.as_str() {
        "abm" | "g#m" => (1, false),
        "b" | "cb" => (1, true),
        "ebm" | "d#m" => (2, false),
        "f#" | "gb" => (2, true),
        "bbm" | "a#m" => (3, false),
        "db" | "c#" => (3, true),
        "fm" => (4, false),
        "ab" | "g#" => (4, true),
        "cm" => (5, false),
        "eb" | "d#" => (5, true),
        "gm" => (6, false),
        "bb" | "a#" => (6, true),
        "dm" => (7, false),
        "f" => (7, true),
        "am" => (8, false),
        "c" => (8, true),
        "em" => (9, false),
        "g" => (9, true),
        "bm" => (10, false),
        "d" => (10, true),
        "f#m" | "gbm" => (11, false),
        "a" => (11, true),
        "dbm" | "c#m" => (12, false),
        "e" => (12, true),
        _ => return None,
    };
    Some(pair)
}

/// Shortest semitone shift (`-2..=+2`, preferring `0`) to harmonically match `from_cam` -> `to_cam`.
pub fn camelot_key_shift(from_cam: &str, to_cam: &str) -> Option<i8> {
    let (h1, m1) = parse_camelot(from_cam)?;
    let (h2, m2) = parse_camelot(to_cam)?;
    let circ_dist = |a: i32, b: i32| {
        let d = (a - b).rem_euclid(12);
        d.min(12 - d)
    };
    // Exact or adjacent Camelot wheel match at 0 shift
    if (m1 == m2 && circ_dist(h1, h2) <= 1) || (m1 != m2 && h1 == h2) {
        return Some(0);
    }
    // Check ±1 and ±2 semitone shifts (+1 semitone = +7 mod 12 on circle of fifths)
    for shift in [1_i8, -1, 2, -2] {
        let shifted_h2 = ((h2 - 1 + i32::from(shift) * 7).rem_euclid(12)) + 1;
        if (m1 == m2 && circ_dist(h1, shifted_h2) <= 1) || (m1 != m2 && h1 == shifted_h2) {
            return Some(shift);
        }
    }
    None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub status: AnalysisStatus,
    pub duration: f64,
    pub beats: Vec<AnalysisBeat>,
    pub phrases: Vec<AnalysisPhrase>,
    pub cues: Vec<Cue>,
    pub keys: Vec<KeySegment>,
    pub loudness: Option<Loudness>,
    pub energy: Option<Curve>,
    pub waveform: Option<Waveform>,
    pub bands: Option<AnalysisBands>,
    #[serde(default)]
    pub track_brain: Option<TrackBrainMeta>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub source_id: Option<String>,
    pub rating: Option<u8>,
    pub color: Option<String>,
    pub genre: Option<String>,
    pub album: Option<String>,
    pub label: Option<String>,
    pub remixer: Option<String>,
    pub year: Option<i64>,
    pub comment: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub added_at: Option<i64>,
    pub play_count: Option<i64>,
    pub tags: Vec<String>,
}

const TRACK_INFO_FIELDS: [&str; 13] = [
    "source_id",
    "rating",
    "color",
    "genre",
    "album",
    "label",
    "remixer",
    "year",
    "comment",
    "bpm",
    "key",
    "added_at",
    "play_count",
];

impl Backend {
    pub fn analysis(&self, track: TrackId) -> Result<Analysis> {
        let store = self.store.lock().unwrap();
        let duration = store
            .track(track)?
            .filter(|t| !t.missing)
            .ok_or_else(|| anyhow!("track not found"))?
            .duration
            .unwrap_or(0.0);
        let db = &store.conn;
        let layer = |table: &str, columns: &str| {
            format!(
                "SELECT {columns} FROM {table} WHERE track_id=?1 AND source={} ORDER BY idx",
                winning_source(table, "?1", "")
            )
        };
        let beats = db
            .prepare(&layer("beats", "time,bar_beat,bpm"))?
            .query_map([track], |r| {
                Ok(AnalysisBeat {
                    time: r.get(0)?,
                    beat: r.get(1)?,
                    bpm: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let phrases = db
            .prepare(&layer("sections", r#"start,"end",label,kind,mood"#))?
            .query_map([track], |r| {
                Ok(AnalysisPhrase {
                    start: r.get(0)?,
                    end: r.get(1)?,
                    label: r.get(2)?,
                    kind: r.get(3)?,
                    mood: r.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let cues = db
            .prepare(&layer(
                "cues",
                r#"COALESCE(source_id,CAST(idx AS TEXT)),start,"end",kind,slot,COALESCE(label,''),comment,color"#,
            ))?
            .query_map([track], |r| {
                Ok(Cue {
                    id: r.get(0)?,
                    time: r.get(1)?,
                    end_time: r.get(2)?,
                    kind: r.get(3)?,
                    index: r.get(4)?,
                    label: r.get(5)?,
                    comment: r.get(6)?,
                    color: r.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let keys = db
            .prepare(&layer("key_segments", r#"start,"end",key"#))?
            .query_map([track], |r| {
                Ok(KeySegment {
                    start: r.get(0)?,
                    end: r.get(1)?,
                    key: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let loudness = db
            .query_row(
                &format!(
                    "SELECT integrated_lufs,peak_db FROM loudness WHERE track_id=?1 AND source={}",
                    winning_source("loudness", "?1", "")
                ),
                [track],
                |r| {
                    Ok(Loudness {
                        integrated_lufs: r.get(0)?,
                        peak_db: r.get(1)?,
                    })
                },
            )
            .optional()?;
        let waveform = curves(db, track, &["waveform"])?
            .remove("waveform")
            .map(|curve| Waveform {
                samples: curve.values,
            });
        let energy = curves(db, track, &["energy"])?.remove("energy");
        let mut bands = curves(db, track, &["low", "mid", "high"])?;
        let bands = bands
            .remove("low")
            .zip(bands.remove("mid"))
            .zip(bands.remove("high"))
            .and_then(|((low, mid), high)| {
                let rate = low.rate.or_else(|| {
                    (duration > 0.0 && !low.values.is_empty())
                        .then(|| low.values.len() as f64 / duration)
                })?;
                Some(AnalysisBands {
                    rate,
                    low: low.values,
                    mid: mid.values,
                    high: high.values,
                })
            });
        let track_brain = query_track_brain(db, track)?;
        Ok(summarize(Analysis {
            status: AnalysisStatus::Missing,
            duration,
            beats,
            phrases,
            cues,
            keys,
            loudness,
            energy,
            waveform,
            bands,
            track_brain,
            issues: Vec::new(),
        }))
    }

    pub fn track_brain_meta(&self, track: TrackId) -> Result<Option<TrackBrainMeta>> {
        let store = self.store.lock().unwrap();
        query_track_brain(&store.conn, track)
    }

    pub fn all_track_energy_vibes(&self) -> Result<HashMap<TrackId, TrackEnergyVibe>> {
        let store = self.store.lock().unwrap();
        let db = &store.conn;
        let mut out = HashMap::new();
        let mut stmt = db.prepare(&format!(
            "SELECT tb.track_id, tb.energy_1_10, tb.vibes_json, tb.primary_camelot,
                    tb.second_camelot, tb.cents_offset, tb.vocal_pct,
                    {bpm}, {key}
             FROM track_brain_v3 tb
             WHERE tb.source = {win}",
            bpm = merged_field("bpm", "tb.track_id"),
            key = merged_field("key", "tb.track_id"),
            win = winning_source("track_brain_v3", "tb.track_id", ""),
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let track_id: TrackId = r.get(0)?;
            let energy_1_10: f32 = r.get(1)?;
            let vibes_json: String = r.get(2)?;
            let vibes: VibeAxes = serde_json::from_str(&vibes_json).unwrap_or_default();
            out.insert(
                track_id,
                TrackEnergyVibe {
                    energy_1_10,
                    vibes,
                    primary_camelot: r.get(3)?,
                    second_camelot: r.get(4)?,
                    cents_offset: r.get(5)?,
                    vocal_pct: r.get(6)?,
                    bpm: r.get(7)?,
                    key: r.get(8)?,
                },
            );
        }
        Ok(out)
    }

    /// Rank compatible next tracks to mix AFTER `from_track` using asymmetric
    /// TrackBrain-Nano Outro->Intro embeddings + BPM + Camelot/Key-Match + Energy flow.
    pub fn rank_track_matches(
        &self,
        from_track: TrackId,
        limit: usize,
    ) -> Result<Vec<TrackMatchCandidate>> {
        let store = self.store.lock().unwrap();
        let db = &store.conn;
        let Some(src_meta) = query_track_brain(db, from_track)? else {
            return Ok(Vec::new());
        };
        let src_bpm: Option<f64> = db
            .query_row(
                &format!("SELECT {}", merged_field("bpm", "?1")),
                [from_track],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        let mut stmt = db.prepare(&format!(
            "SELECT tb.track_id, tb.energy_1_10, tb.primary_camelot, tb.match_in, {bpm}
             FROM track_brain_v3 tb
             JOIN tracks t ON t.id = tb.track_id AND t.missing = 0
             WHERE tb.track_id <> ?1 AND tb.source = {win}",
            bpm = merged_field("bpm", "tb.track_id"),
            win = winning_source("track_brain_v3", "tb.track_id", ""),
        ))?;
        let mut candidates = Vec::new();
        let mut rows = stmt.query([from_track])?;
        while let Some(r) = rows.next()? {
            let track_id: TrackId = r.get(0)?;
            let energy_1_10: f32 = r.get(1)?;
            let camelot: String = r.get(2)?;
            let match_in_blob: Vec<u8> = r.get(3)?;
            let bpm: Option<f64> = r.get(4)?;
            let match_in = blob_to_f32(&match_in_blob);

            let embed_sim = if !src_meta.match_out.is_empty()
                && src_meta.match_out.len() == match_in.len()
            {
                src_meta
                    .match_out
                    .iter()
                    .zip(&match_in)
                    .map(|(a, b)| a * b)
                    .sum::<f32>()
                    .clamp(-1.0, 1.0)
            } else {
                0.0
            };

            let (bpm_score, bpm_delta_pct) = match (src_bpm, bpm) {
                (Some(a), Some(b)) if a > 20.0 && b > 20.0 => {
                    let ratios = [b / a, (b * 2.0) / a, (b * 0.5) / a];
                    let best_diff = ratios
                        .iter()
                        .map(|r| (r - 1.0).abs())
                        .fold(f64::INFINITY, f64::min);
                    let pct = (best_diff * 100.0) as f32;
                    let sc = (1.0 - (pct / 12.0)).clamp(0.0, 1.0);
                    (sc, pct)
                }
                _ => (0.5, 0.0),
            };

            let key_shift = camelot_key_shift(&src_meta.primary_camelot, &camelot);
            let key_score = match key_shift {
                Some(0) => 1.0_f32,
                Some(1 | -1) => 0.78,
                Some(2 | -2) => 0.55,
                _ => 0.20,
            };

            let energy_delta = energy_1_10 - src_meta.energy_1_10;
            // Smooth set flow prefers energy delta within [-1.5, +2.0]
            let energy_score = if (-1.5..=2.0).contains(&energy_delta) {
                1.0
            } else {
                (1.0 - (energy_delta.abs() - 2.0) / 6.0).clamp(0.0, 1.0)
            };

            // Normalize embed_sim from [-0.2, 0.8] -> [0, 1]
            let embed_norm = ((embed_sim + 0.2) / 1.0).clamp(0.0, 1.0);
            let score = 0.45 * embed_norm + 0.25 * bpm_score + 0.20 * key_score + 0.10 * energy_score;

            let reason = match key_shift {
                Some(0) if bpm_delta_pct <= 4.0 => "Harmonic + tempo lock".into(),
                Some(s @ (1 | -1 | 2 | -2)) if bpm_delta_pct <= 6.0 => {
                    format!("Key Match ({s:+} st) + groove")
                }
                _ if embed_sim >= 0.45 => "Strong sonic blend".into(),
                _ => "Energy bridge".into(),
            };

            candidates.push(TrackMatchCandidate {
                track_id,
                score,
                embed_sim,
                bpm_delta_pct,
                key_shift_semitones: key_shift,
                energy_delta,
                camelot,
                energy_1_10,
                bpm,
                reason,
            });
        }
        candidates.sort_by(|a, b| b.score.total_cmp(&a.score));
        candidates.truncate(limit);
        Ok(candidates)
    }

    pub fn set_cue(
        &self,
        track: TrackId,
        time: f64,
        hot_slot: Option<u8>,
        memory_id: Option<&str>,
        label: Option<&str>,
    ) -> Result<()> {
        let (kind, default_label) = match hot_slot {
            Some(slot @ 1..=8) if memory_id.is_none() => {
                ("hot", format!("Hot cue {}", char::from(b'A' + slot - 1)))
            }
            Some(_) => anyhow::bail!("Use a hot slot from 1 to 8 or a memory cue ID"),
            None => ("memory", "Memory cue".to_owned()),
        };
        let mut store = self.store.lock().unwrap();
        let item = store
            .track(track)?
            .filter(|t| !t.missing)
            .ok_or_else(|| anyhow!("track not found"))?;
        ensure!(
            time.is_finite() && time >= 0.0 && !item.duration.is_some_and(|d| d > 0.0 && time >= d),
            "Cue must be within the track"
        );
        let tx = store.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO cues(track_id,source,idx,source_id,kind,slot,start,end,label,comment,color)
                 SELECT track_id,?2,idx,source_id,kind,slot,start,end,label,comment,color FROM cues
                 WHERE track_id=?1 AND source<>?2 AND source={}",
                winning_source("cues", "?1", "")
            ),
            params![track, Source::UserEdit],
        )?;
        let moved = tx.execute(
            "UPDATE cues SET start=?3, end=NULL, label=COALESCE(?4,label)
             WHERE track_id=?1 AND source=?2 AND kind=?5
               AND (slot=?6 OR COALESCE(source_id,CAST(idx AS TEXT))=?7)",
            params![track, Source::UserEdit, time, label, kind, hot_slot, memory_id],
        )?;
        if moved == 0 {
            ensure!(memory_id.is_none(), "Memory cue not found");
            tx.execute(
                "INSERT INTO cues(track_id,source,idx,source_id,kind,slot,start,label)
                 SELECT ?1,?2,COALESCE(MAX(idx)+1,0),?3,?4,?5,?6,?7 FROM cues
                 WHERE track_id=?1 AND source=?2",
                params![
                    track,
                    Source::UserEdit,
                    uuid::Uuid::new_v4().to_string(),
                    kind,
                    hot_slot,
                    time,
                    label.unwrap_or(&default_label)
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn edit_sections(&self, track: TrackId, sections: Vec<AnalysisPhrase>) -> Result<()> {
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        tx.execute(
            "DELETE FROM sections WHERE track_id=?1 AND source=?2",
            params![track, Source::UserEdit],
        )?;
        {
            let mut insert = tx.prepare(
                r#"INSERT INTO sections(track_id,source,idx,start,"end",label,kind,mood) VALUES(?1,?2,?3,?4,?5,?6,?7,?8)"#,
            )?;
            for (idx, section) in sections.iter().enumerate() {
                insert.execute(params![
                    track,
                    Source::UserEdit,
                    idx as i64,
                    section.start,
                    section.end,
                    section.label,
                    section.kind,
                    section.mood
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn track_info(&self, track: TrackId) -> Result<TrackInfo> {
        let store = self.store.lock().unwrap();
        let db = &store.conn;
        let select = TRACK_INFO_FIELDS.map(|field| merged_field(field, "?1")).join(",");
        let mut info = db.query_row(&format!("SELECT {select}"), [track], |r| {
            Ok(TrackInfo {
                source_id: r.get(0)?,
                rating: r.get(1)?,
                color: r.get(2)?,
                genre: r.get(3)?,
                album: r.get(4)?,
                label: r.get(5)?,
                remixer: r.get(6)?,
                year: r.get(7)?,
                comment: r.get(8)?,
                bpm: r.get(9)?,
                key: r.get(10)?,
                added_at: r.get(11)?,
                play_count: r.get(12)?,
                tags: Vec::new(),
            })
        })?;
        info.tags = db
            .prepare(
                "SELECT g.name FROM track_tags tt JOIN tags g ON g.id=tt.tag_id
                 WHERE tt.track_id=? ORDER BY tt.sort,g.name",
            )?
            .query_map([track], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(info)
    }

    pub fn overview_waveforms(&self, bins: usize) -> Result<HashMap<TrackId, OverviewWave>> {
        let bins = bins.max(8);
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!(
            "SELECT track_id,source,kind,data FROM curves
             WHERE kind IN ('low','mid','high','waveform')
             ORDER BY track_id,{SOURCE_RANK},source DESC"
        ))?;
        let mut bands: HashMap<TrackId, (String, [Option<Vec<u8>>; 3])> = HashMap::new();
        let mut mono: HashMap<TrackId, Vec<u8>> = HashMap::new();
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let track_id: TrackId = row.get(0)?;
            let source: String = row.get(1)?;
            let kind: String = row.get(2)?;
            let data: Vec<u8> = row.get(3)?;
            if data.is_empty() {
                continue;
            }
            match kind.as_str() {
                "low" | "mid" | "high" => {
                    let slot = match kind.as_str() {
                        "low" => 0,
                        "mid" => 1,
                        _ => 2,
                    };
                    let entry = bands
                        .entry(track_id)
                        .or_insert_with(|| (source.clone(), [None, None, None]));
                    if entry.0 == source && entry.1[slot].is_none() {
                        entry.1[slot] = Some(data);
                    }
                }
                "waveform" => {
                    mono.entry(track_id).or_insert(data);
                }
                _ => {}
            }
        }
        let mut out = HashMap::new();
        for (id, (_, [low, mid, high])) in bands {
            if let (Some(low), Some(mid), Some(high)) = (low, mid, high) {
                let rgb = downsample_rgb(&low, &mid, &high, bins);
                if !rgb.is_empty() {
                    out.insert(id, OverviewWave { rgb });
                }
            }
        }
        for (id, samples) in mono {
            if out.contains_key(&id) {
                continue;
            }
            let rgb = downsample_mono(&samples, bins);
            if !rgb.is_empty() {
                out.insert(id, OverviewWave { rgb });
            }
        }
        Ok(out)
    }
}

fn downsample_rgb(low: &[u8], mid: &[u8], high: &[u8], bins: usize) -> Vec<[u8; 3]> {
    let len = low.len().min(mid.len()).min(high.len());
    if len == 0 {
        return Vec::new();
    }
    (0..bins)
        .map(|i| {
            let start = i * len / bins;
            let end = ((i + 1) * len / bins).max(start + 1).min(len);
            [low, mid, high].map(|band| {
                let sum = band[start..end].iter().map(|&v| f32::from(v).powi(2)).sum::<f32>();
                ((sum / (end - start) as f32).sqrt() * 2.55).round() as u8
            })
        })
        .collect()
}

fn downsample_mono(samples: &[u8], bins: usize) -> Vec<[u8; 3]> {
    let len = samples.len();
    if len == 0 {
        return Vec::new();
    }
    let peak = samples.iter().copied().max().unwrap_or(1).max(1);
    (0..bins)
        .map(|i| {
            let start = i * len / bins;
            let end = ((i + 1) * len / bins).max(start + 1).min(len);
            let sum = samples[start..end].iter().map(|&v| f32::from(v).powi(2)).sum::<f32>();
            let v = ((sum / (end - start) as f32).sqrt() * 255.0 / f32::from(peak)).round() as u8;
            [v, 0, 0]
        })
        .collect()
}

pub(crate) fn f32_to_blob(vals: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(vals.len() * 4);
    for &v in vals {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

pub(crate) fn blob_to_f32(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn query_track_brain(db: &Connection, track: TrackId) -> Result<Option<TrackBrainMeta>> {
    db.query_row(
        &format!(
            "SELECT energy_1_10, vibes_json, primary_camelot, second_key, second_camelot,
                    second_key_conf, a4_tuning_hz, cents_offset, automix_in, automix_out,
                    vocal_pct, kick_pct, magic_cues_json, vocal_curve, kick_curve,
                    match_out, match_in
             FROM track_brain_v3
             WHERE track_id=?1 AND source={}",
            winning_source("track_brain_v3", "?1", "")
        ),
        [track],
        |r| {
            let vibes_json: String = r.get(1)?;
            let magic_cues_json: String = r.get(12)?;
            let match_out_blob: Vec<u8> = r.get(15)?;
            let match_in_blob: Vec<u8> = r.get(16)?;
            Ok(TrackBrainMeta {
                energy_1_10: r.get(0)?,
                vibes: serde_json::from_str(&vibes_json).unwrap_or_default(),
                primary_camelot: r.get(2)?,
                second_key: r.get(3)?,
                second_camelot: r.get(4)?,
                second_key_conf: r.get(5)?,
                a4_tuning_hz: r.get(6)?,
                cents_offset: r.get(7)?,
                automix_in_sec: r.get(8)?,
                automix_out_sec: r.get(9)?,
                vocal_pct: r.get(10)?,
                kick_pct: r.get(11)?,
                magic_cues: serde_json::from_str(&magic_cues_json).unwrap_or_default(),
                vocal_curve_6hz: r.get(13)?,
                kick_curve_6hz: r.get(14)?,
                match_out: blob_to_f32(&match_out_blob),
                match_in: blob_to_f32(&match_in_blob),
            })
        },
    )
    .optional()
    .map_err(Into::into)
}

fn curves(db: &Connection, track: TrackId, kinds: &[&str]) -> Result<HashMap<String, Curve>> {
    let kinds = format!(" AND kind IN ('{}')", kinds.join("','"));
    Ok(db
        .prepare(&format!(
            "SELECT kind,rate,data FROM curves WHERE track_id=?1{kinds} AND source={}",
            winning_source("curves", "?1", &kinds)
        ))?
        .query_map([track], |r| {
            Ok((
                r.get(0)?,
                Curve {
                    rate: r.get(1)?,
                    values: r.get::<_, Vec<u8>>(2)?.into_iter().map(f32::from).collect(),
                },
            ))
        })?
        .collect::<rusqlite::Result<_>>()?)
}

fn summarize(stored: Analysis) -> Analysis {
    let duration = stored.duration;
    let valid = |time: f64| time.is_finite() && time >= 0.0 && (duration <= 0.0 || time < duration);
    let beats: Vec<_> = stored.beats.into_iter().filter(|b| valid(b.time)).collect();
    let phrases: Vec<_> = stored
        .phrases
        .into_iter()
        .filter(|p| valid(p.start) && p.end.is_finite() && p.end > p.start)
        .map(|p| AnalysisPhrase {
            end: if duration > 0.0 { p.end.min(duration) } else { p.end },
            ..p
        })
        .collect();
    let total = stored.cues.len();
    let mut cues: Vec<_> = stored.cues.into_iter().filter(|c| valid(c.time)).collect();
    cues.sort_by(|a, b| a.time.total_cmp(&b.time));
    let present = !beats.is_empty()
        || !phrases.is_empty()
        || !cues.is_empty()
        || !stored.keys.is_empty()
        || stored.loudness.is_some()
        || stored.energy.is_some()
        || stored.waveform.is_some()
        || stored.bands.is_some();
    let missing: Vec<_> = [
        ("beat grid", beats.is_empty()),
        ("phrases", phrases.is_empty()),
        ("waveform", stored.waveform.is_none()),
    ]
    .into_iter()
    .filter_map(|(name, absent)| absent.then_some(name))
    .collect();
    let status = match (missing.is_empty(), present) {
        (true, _) => AnalysisStatus::Ready,
        (false, true) => AnalysisStatus::Partial,
        (false, false) => AnalysisStatus::Missing,
    };
    let mut issues: Vec<String> = match status {
        AnalysisStatus::Missing => {
            vec!["No analysis saved for this track. Import from rekordbox or analyse it.".into()]
        }
        _ => missing
            .iter()
            .map(|name| format!("No {name} saved for this track. Import from rekordbox or analyse it."))
            .collect(),
    };
    if cues.len() != total {
        issues.push("Some saved cues are outside this audio file's duration.".into());
    }
    Analysis {
        status,
        beats,
        phrases,
        cues,
        issues,
        ..stored
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use super::*;
    use crate::store::Store;

    fn test_backend() -> (Backend, TrackId) {
        let store = Store::open(Path::new(":memory:")).unwrap();
        let id: TrackId = store
            .conn
            .query_row(
                "INSERT INTO tracks(path,filename,title,artist,duration,missing)
                 VALUES ('C:\\music\\a.m4a','a.m4a','Track A','Artist A',240.0,0) RETURNING id",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (
            Backend {
                store: Mutex::new(store),
                rekordbox: Mutex::new(None),
                data_dir: PathBuf::new(),
            },
            id,
        )
    }

    #[test]
    fn moving_a_hot_pad_preserves_other_cues_and_their_ids() -> Result<()> {
        let (backend, track) = test_backend();
        backend.store.lock().unwrap().conn.execute(
            "INSERT INTO cues(track_id,source,idx,kind,slot,start)
             VALUES (?1,'rekordbox',0,'hot',1,12), (?1,'rekordbox',1,'hot',2,32)",
            [track],
        )?;
        backend.set_cue(track, 145.0, None, None, Some("Wordplay"))?;
        let memory = backend.analysis(track)?.cues.pop().unwrap();
        backend.set_cue(track, 16.0, Some(1), None, Some("Mix in"))?;
        backend.set_cue(track, 144.5, None, Some(&memory.id), None)?;
        let cues = backend.analysis(track)?.cues;
        assert_eq!(cues.len(), 3);
        assert_eq!((cues[0].index, cues[0].time), (Some(1), 16.0));
        assert_eq!((cues[1].index, cues[1].time), (Some(2), 32.0));
        assert_eq!((cues[2].id.as_str(), cues[2].time), (memory.id.as_str(), 144.5));
        assert_eq!(cues[2].label, "Wordplay");
        Ok(())
    }

    #[test]
    fn analysis_layer_precedence_and_section_edit_fallback() {
        let (backend, id) = test_backend();
        {
            let store = backend.store.lock().unwrap();
            store
                .conn
                .execute_batch(&format!(
                    "INSERT INTO beats(track_id,source,idx,time,bar_beat,bpm)
                     VALUES ({id},'rekordbox',0,0.5,1,128.0),({id},'headroom-model-1',0,0.48,1,128.0);
                     INSERT INTO sections(track_id,source,idx,start,\"end\",label,kind,mood)
                     VALUES ({id},'rekordbox',0,0.0,32.0,'Intro',1,1);
                     INSERT INTO curves(track_id,source,kind,rate,data)
                     VALUES ({id},'rekordbox','waveform',NULL,X'0A141E'),
                            ({id},'rekordbox','low',10.0,X'1020'),
                            ({id},'rekordbox','mid',10.0,X'3040'),
                            ({id},'rekordbox','high',10.0,X'5060');
                     INSERT INTO loudness(track_id,source,integrated_lufs,peak_db)
                     VALUES ({id},'headroom-model-1',-8.5,-0.2);
                     INSERT INTO track_info(track_id,source,source_id,bpm,key,rating)
                     VALUES ({id},'rekordbox','rb1',128.0,'8A',4),
                            ({id},'user-edit',NULL,NULL,'9A',5);"
                ))
                .unwrap();
        }

        let first = backend.analysis(id).unwrap();
        assert_eq!(first.status, AnalysisStatus::Ready);
        assert_eq!(first.beats.len(), 1);
        assert!((first.beats[0].time - 0.48).abs() < 1e-6);
        assert_eq!(first.phrases[0].label, "Intro");
        assert_eq!(first.loudness.unwrap().integrated_lufs, Some(-8.5));
        assert_eq!(first.bands.as_ref().unwrap().low, vec![16.0, 32.0]);

        backend
            .edit_sections(
                id,
                vec![AnalysisPhrase {
                    start: 0.0,
                    end: 16.0,
                    label: "Drop".into(),
                    kind: 5,
                    mood: 1,
                }],
            )
            .unwrap();
        let edited = backend.analysis(id).unwrap();
        assert_eq!(edited.phrases[0].label, "Drop");

        backend.edit_sections(id, Vec::new()).unwrap();
        let fallback = backend.analysis(id).unwrap();
        assert_eq!(fallback.phrases[0].label, "Intro");

        let info = backend.track_info(id).unwrap();
        assert_eq!(info.source_id.as_deref(), Some("rb1"));
        assert_eq!(info.bpm, Some(128.0));
        assert_eq!(info.key.as_deref(), Some("9A"));
        assert_eq!(info.rating, Some(5));

        let model = backend.suggestion_model().unwrap();
        assert_eq!(model.tracks.len(), 1);
        assert_eq!(model.tracks[0].bpm, Some(128.0));
        assert_eq!(model.tracks[0].key.as_deref(), Some("9A"));
        assert_eq!(model.tracks[0].analysis_available, Some(true));

        let waves = backend.overview_waveforms(16).unwrap();
        assert_eq!(waves.get(&id).unwrap().rgb.len(), 16);
    }

    #[test]
    fn camelot_key_shift_handles_musical_and_camelot_keys() {
        assert_eq!(parse_camelot("8A"), Some((8, false)));
        assert_eq!(parse_camelot("Am"), Some((8, false)));
        assert_eq!(parse_camelot("C major"), Some((8, true)));
        assert_eq!(parse_camelot("F#m"), Some((11, false)));
        assert_eq!(camelot_key_shift("Am", "Em"), Some(0));
        assert_eq!(camelot_key_shift("8A", "C"), Some(0));
        assert_eq!(camelot_key_shift("Am", "Bbm"), Some(-1));
        assert_eq!(camelot_key_shift("F#m", "Am"), Some(2));
        assert_eq!(camelot_key_shift("Am", "Ebm"), Some(1));
        assert_eq!(camelot_key_shift("Am", "F#"), None);
        assert_eq!(camelot_key_shift("Am", "not-a-key"), None);
    }
}
