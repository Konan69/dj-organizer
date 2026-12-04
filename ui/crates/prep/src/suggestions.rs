use anyhow::{Result, bail};
use dj_core::model::{PlaylistId, TrackId};
use dj_core::paths::wsl_to_windows;
use dj_store::Store;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::sets::Draft;
use crate::{filename, pending_deletes};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Facts {
    track_id: TrackId,
    source_id: Option<String>,
    path: String,
    title: String,
    artist: Option<String>,
    bpm: Option<f64>,
    key: Option<String>,
    comment: Option<String>,
    analysis_available: Option<bool>,
    cue_count: Option<i64>,
    #[serde(skip)]
    hash: Option<String>,
}

#[derive(Default)]
pub(crate) struct Model {
    tracks: Vec<Facts>,
    playlists: BTreeMap<String, Vec<TrackId>>,
    reason: Option<String>,
    native_count: usize,
    native_analysed: usize,
}

impl Model {
    pub fn load(store: &Store) -> Result<Self> {
        let mut model = Self::default();
        let catalog = match dj_rekordbox::catalog(None) {
            Ok(catalog) if !catalog.is_empty() => catalog,
            Ok(_) => {
                model.reason =
                    Some("Rekordbox metadata unavailable; showing local preparation gaps".into());
                Vec::new()
            }
            Err(error) => {
                model.reason = Some(format!("Rekordbox metadata unavailable: {error}"));
                Vec::new()
            }
        };
        model.native_count = catalog.len();
        model.native_analysed = catalog.iter().filter(|track| track.analysed).count();
        let by_path: HashMap<_, _> = catalog
            .iter()
            .map(|track| (path_key(&track.path), track))
            .collect();
        for track in &catalog {
            for name in &track.playlists {
                model.playlists.entry(name.clone()).or_default();
            }
        }
        let pending = pending_deletes(store)?;
        let mut tracks = store.tracks()?;
        tracks.retain(|track| !pending.contains(&track.id));
        tracks.sort_by_key(|track| track.id);
        for track in tracks {
            let native = by_path.get(&path_key(&track.path)).copied();
            if let Some(native) = native {
                for name in &native.playlists {
                    model
                        .playlists
                        .entry(name.clone())
                        .or_default()
                        .push(track.id);
                }
            }
            let facts = Facts {
                track_id: track.id,
                source_id: native.map(|rb| rb.content_id.clone()),
                title: track
                    .title
                    .or_else(|| native.and_then(|rb| rb.title.clone()))
                    .unwrap_or_else(|| filename(&track.path).to_owned()),
                artist: track
                    .artist
                    .or_else(|| native.and_then(|rb| rb.artist.clone())),
                path: track.path,
                bpm: native.and_then(|rb| rb.bpm),
                key: native.and_then(|rb| rb.key.clone()),
                comment: native.and_then(|rb| rb.comment.clone()),
                analysis_available: native.map(|rb| rb.analysed),
                cue_count: native.map(|rb| rb.cue_count),
                hash: track.content_hash,
            };
            model.tracks.push(facts);
        }
        Ok(model)
    }

    pub fn document(&self) -> Value {
        let matched = self
            .tracks
            .iter()
            .filter(|track| track.source_id.is_some())
            .count();
        let analysis_linked = self
            .tracks
            .iter()
            .filter(|track| track.analysis_available == Some(true))
            .count();
        let cue_tracks = self
            .tracks
            .iter()
            .filter(|track| track.cue_count.unwrap_or(0) > 0)
            .count();
        let total_cues: i64 = self.tracks.iter().filter_map(|track| track.cue_count).sum();
        let playlists: Vec<_> = self
            .playlists
            .iter()
            .map(|(name, ids)| {
                json!({
                    "sourceId": name, "name": name, "parentSourceId": null, "trackIds": ids,
                })
            })
            .collect();
        json!({
            "available": !self.tracks.is_empty(),
            "reason": self.reason,
            "observedAt": null,
            "source": if self.native_count > 0 { "rekordbox" } else { "filesystem" },
            "tracks": self.tracks,
            "playlists": playlists,
            "coverage": {
                "localTracks": self.tracks.len(),
                "matchedTracks": matched,
                "analysisLinkedTracks": analysis_linked,
                "cueTracks": cue_tracks,
                "totalCues": total_cues,
                "unmatchedTracks": self.tracks.len() - matched,
                "nativeTracks": self.native_count,
                "nativeAnalysisTracks": self.native_analysed,
            },
        })
    }

    pub fn gaps(&self, draft: &Draft) -> Value {
        let mut seen = HashSet::new();
        let wanted = if draft.track_ids.is_empty() {
            draft.seed_track_id.as_slice()
        } else {
            &draft.track_ids
        };
        let gaps: Vec<_> = wanted.iter().filter(|&&id| seen.insert(id)).filter_map(|&id| {
            let Some(track) = self.tracks.iter().find(|track| track.track_id == id) else {
                return Some(json!({
                    "id": format!("file-{id}"), "kind": "file", "trackId": id,
                    "label": format!("Track {id} is unavailable"), "title": format!("Track {id}"),
                    "detail": "This track is missing or queued for deletion.",
                    "missing": ["available audio file"],
                    "action": format!("Restore or remove unavailable track {id} before exporting"),
                }));
            };
            let missing: Vec<_> = [
                track.bpm.is_none().then_some("BPM"),
                track.key.is_none().then_some("key"),
                (track.analysis_available == Some(false)).then_some("saved phrase/waveform analysis"),
            ].into_iter().flatten().collect();
            if missing.is_empty() {
                return None;
            }
            let title = &track.title;
            let fields = missing.join(" and ");
            let action = if track.source_id.is_none() {
                format!("Match {title} in Rekordbox, then refresh facts")
            } else {
                format!("Refresh facts for {title}; check {fields} in Rekordbox if still missing")
            };
            Some(json!({
                "id": format!("analysis-{id}"), "kind": "analysis", "trackId": id,
                "label": format!("Check {fields} for {title}"), "title": title,
                "detail": action, "missing": missing, "action": action,
            }))
        }).collect();
        json!({"available": !self.tracks.is_empty(), "reason": self.reason, "gaps": gaps})
    }

    pub fn suggest(&self, store: &Store, draft: &Draft, request: Request<'_>) -> Result<Value> {
        let Some(seed) = request
            .seed
            .and_then(|id| self.tracks.iter().find(|t| t.track_id == id))
        else {
            return Ok(
                json!({"available": false, "reason": "Select a local track first",
                "seed": null, "candidates": [], "unknowns": []}),
            );
        };

        let playlist = request
            .playlist
            .and_then(|name| self.playlists.get_key_value(name));
        let allowed: Option<HashSet<_>> = match request.local_playlist {
            Some(id) => Some(
                store
                    .playlists()?
                    .into_iter()
                    .find(|p| p.id == id)
                    .into_iter()
                    .flat_map(|p| p.track_ids)
                    .collect(),
            ),
            None => playlist.map(|(_, ids)| ids.iter().copied().collect()),
        };
        let excluded: HashSet<_> = draft
            .track_ids
            .iter()
            .copied()
            .chain([seed.track_id])
            .collect();
        let mut hashes: HashSet<String> = HashSet::new();
        for &id in &excluded {
            if let Some(hash) = store
                .track(id)?
                .filter(|track| !track.missing)
                .and_then(|track| track.content_hash)
                && !hash.is_empty()
            {
                hashes.insert(hash);
            }
        }

        let mut candidates: Vec<_> = self
            .tracks
            .iter()
            .filter(|track| {
                !excluded.contains(&track.track_id)
                    && allowed
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&track.track_id))
            })
            .filter_map(|track| {
                score(
                    seed,
                    track,
                    &request,
                    playlist.map(|(name, _)| name.as_str()),
                )
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then_with(|| {
                    a.track
                        .title
                        .to_lowercase()
                        .cmp(&b.track.title.to_lowercase())
                })
                .then_with(|| a.track.track_id.cmp(&b.track.track_id))
        });
        let limit = request.limit.unwrap_or(3).clamp(1, 20);
        let candidates: Vec<_> = candidates
            .into_iter()
            .filter(|candidate| {
                candidate
                    .track
                    .hash
                    .as_ref()
                    .is_none_or(|hash| hash.is_empty() || hashes.insert(hash.clone()))
            })
            .take(limit)
            .collect();
        let mut seen = HashSet::new();
        let unknowns: Vec<_> = candidates
            .iter()
            .flat_map(|candidate| &candidate.evidence)
            .filter(|e| e.kind == "unknown" && seen.insert(e.detail.as_str()))
            .map(|e| &e.detail)
            .collect();
        let reason = if candidates.is_empty() {
            Some("No other local tracks match this scope")
        } else {
            self.reason.as_deref()
        };
        Ok(
            json!({"available": !candidates.is_empty(), "reason": reason, "seed": seed,
            "candidates": candidates, "unknowns": unknowns}),
        )
    }
}

#[derive(Default)]
pub(crate) struct Request<'a> {
    pub seed: Option<TrackId>,
    pub local_playlist: Option<PlaylistId>,
    pub playlist: Option<&'a str>,
    pub limit: Option<usize>,
    pub priority: Priority,
    pub half_double: bool,
}

#[derive(Clone, Copy, Default)]
pub(crate) enum Priority {
    #[default]
    Balanced,
    Tempo,
    Key,
}

impl Priority {
    pub fn parse(value: Option<&str>) -> Result<Self> {
        Ok(match value.unwrap_or("balanced") {
            "balanced" => Self::Balanced,
            "tempo" => Self::Tempo,
            "key" => Self::Key,
            other => bail!("Unknown suggestion priority: {other}"),
        })
    }
}

#[derive(Serialize)]
struct Evidence {
    kind: &'static str,
    signal: &'static str,
    detail: String,
}

#[derive(Serialize)]
struct Candidate<'a> {
    #[serde(flatten)]
    track: &'a Facts,
    score: f64,
    reasons: Vec<String>,
    evidence: Vec<Evidence>,
}

fn score<'a>(
    seed: &Facts,
    track: &'a Facts,
    request: &Request<'_>,
    playlist: Option<&str>,
) -> Option<Candidate<'a>> {
    let bpm = seed.bpm.zip(track.bpm);
    let keys = seed
        .key
        .as_deref()
        .filter(|key| !key.is_empty())
        .zip(track.key.as_deref().filter(|key| !key.is_empty()));
    if bpm.is_none() && keys.is_none() {
        return None;
    }

    let (tempo_weight, key_weight) = match request.priority {
        Priority::Balanced => (1.0, 1.0),
        Priority::Tempo => (1.75, 0.5),
        Priority::Key => (0.5, 2.5),
    };
    let mut evidence = Vec::new();
    let mut score = 0.0;
    let (kind, detail) = if let Some((left, right)) = bpm {
        let (delta, factor) = tempo_difference(left, right, request.half_double);
        score += (24.0 - delta * 3.0).max(0.0) * tempo_weight;
        let mut detail = format!("{delta:.1} BPM difference");
        if factor != 1.0 {
            let label = if factor == 2.0 { "double" } else { "half" };
            detail.push_str(&format!(
                " with {label}-tempo counting ({right} → {})",
                right * factor
            ));
        }
        ("measured", detail)
    } else {
        ("unknown", "BPM unavailable for one or both tracks".into())
    };
    evidence.push(Evidence {
        kind,
        signal: "tempo",
        detail,
    });

    let (kind, detail) = if let Some((left, right)) = keys {
        let mut detail = format!("Rekordbox keys {left} → {right}");
        match key_relationship_distance(left, right) {
            Some(distance) => {
                score += (8.0 - distance * 3.0).max(0.0) * key_weight;
                if distance == 0.0 {
                    detail = format!("same Rekordbox key ({right})");
                }
            }
            None => detail.push_str("; relationship not interpreted"),
        }
        ("observed", detail)
    } else {
        ("unknown", "Key unavailable for one or both tracks".into())
    };
    evidence.push(Evidence {
        kind,
        signal: "key",
        detail,
    });

    if let Some(name) = playlist {
        score += 2.0;
        evidence.push(Evidence {
            kind: "observed",
            signal: "playlist",
            detail: format!("in Rekordbox playlist {name}"),
        });
    }
    if let Some(count) = track.cue_count.filter(|&count| count > 0) {
        evidence.push(Evidence {
            kind: "observed",
            signal: "analysis",
            detail: format!("{count} saved Rekordbox cues to audition"),
        });
    }
    let reasons = evidence
        .iter()
        .filter(|e| e.kind != "unknown")
        .map(|e| e.detail.clone())
        .collect();
    Some(Candidate {
        track,
        score: (score * 10.0).round() / 10.0,
        evidence,
        reasons,
    })
}

pub fn tempo_difference(left: f64, right: f64, half_double: bool) -> (f64, f64) {
    let mut best = ((left - right).abs(), 1.0);
    if half_double {
        for factor in [0.5, 2.0] {
            let delta = (left - right * factor).abs();
            if delta < best.0 {
                best = (delta, factor);
            }
        }
    }
    best
}

pub fn key_relationship_distance(left: &str, right: &str) -> Option<f64> {
    let (left_number, left_mode) = camelot(left)?;
    let (right_number, right_mode) = camelot(right)?;
    let delta = left_number.abs_diff(right_number);
    Some(f64::from(delta.min(12 - delta)) + if left_mode == right_mode { 0.0 } else { 0.5 })
}

fn camelot(key: &str) -> Option<(u8, char)> {
    const MINOR: [&[&str]; 12] = [
        &["abm", "g#m"],
        &["ebm", "d#m"],
        &["bbm", "a#m"],
        &["fm"],
        &["cm"],
        &["gm"],
        &["dm"],
        &["am"],
        &["em"],
        &["bm"],
        &["f#m", "gbm"],
        &["c#m", "dbm"],
    ];
    const MAJOR: [&[&str]; 12] = [
        &["b"],
        &["f#", "gb"],
        &["db", "c#"],
        &["ab", "g#"],
        &["eb", "d#"],
        &["bb", "a#"],
        &["f"],
        &["c"],
        &["g"],
        &["d"],
        &["a"],
        &["e"],
    ];
    let compact: String = key
        .to_lowercase()
        .replace('♭', "b")
        .replace('♯', "#")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    for (keys, mode) in [(MINOR, 'a'), (MAJOR, 'b')] {
        if let Some(index) = keys
            .iter()
            .position(|keys| keys.contains(&compact.as_str()))
        {
            return Some(((index + 1) as u8, mode));
        }
    }

    let mode = compact.chars().last()?;
    let number = key
        .trim()
        .strip_suffix(mode.to_ascii_uppercase())
        .or_else(|| key.trim().strip_suffix(mode))?
        .trim_end();
    if !matches!(mode, 'a' | 'b')
        || number.starts_with('0')
        || !number.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let number = number.parse().ok()?;
    (1..=12).contains(&number).then_some((number, mode))
}

fn path_key(path: &str) -> String {
    wsl_to_windows(path).replace('/', "\\").to_lowercase()
}
