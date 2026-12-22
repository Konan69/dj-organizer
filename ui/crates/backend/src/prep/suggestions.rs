use crate::analysis::{Loudness, SOURCE_RANK, Source, VibeAxes, blob_to_f32};
use crate::model::{PlaylistId, PlaylistKind, TrackId};
use crate::store::Store;
use anyhow::Result;
use icu_collator::Collator;
use std::collections::{HashMap, HashSet};

use crate::prep::sets::Draft;
use crate::prep::{filename, pending_deletes};

#[derive(Clone)]
pub struct TrackFacts {
    pub track_id: TrackId,
    pub source_id: Option<String>,
    pub title: String,
    pub artist: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub loudness: Option<Loudness>,
    pub beat_source: Option<Source>,
    pub analysis_available: Option<bool>,
    pub cue_count: Option<usize>,
    pub energy_1_10: Option<f32>,
    pub vibes: Option<VibeAxes>,
    pub second_camelot: Option<String>,
    pub a4_cents: Option<i32>,
    pub vocal_pct: Option<f32>,
    pub automix_in: Option<f64>,
    pub automix_out: Option<f64>,
    match_out: Vec<f32>,
    match_in: Vec<f32>,
    hash: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum GapKind {
    File,
    Analysis,
}

pub struct Gap {
    pub kind: GapKind,
    pub track_id: TrackId,
    pub title: String,
    pub missing: Vec<&'static str>,
}

pub struct NativeScope {
    pub source_id: String,
    pub name: String,
    pub parent_source_id: Option<String>,
    pub track_ids: Vec<TrackId>,
}

#[derive(Default)]
pub struct SuggestionModel {
    pub tracks: Vec<TrackFacts>,
    pub playlists: Vec<NativeScope>,
}

impl SuggestionModel {
    pub fn load(store: &Store) -> Result<Self> {
        let pending = pending_deletes(store)?;
        let mut tracks = store.tracks()?;
        tracks.retain(|track| !pending.contains(&track.id));
        tracks.sort_by_key(|track| track.id);

        #[derive(Default)]
        struct InfoRow {
            source_id: Option<String>,
            bpm: Option<f64>,
            key: Option<String>,
        }
        let mut info_map: HashMap<TrackId, InfoRow> = HashMap::new();
        {
            let mut stmt = store.conn.prepare(&format!(
                "SELECT track_id, source_id, bpm, key FROM track_info
                 ORDER BY track_id, {SOURCE_RANK}, source DESC"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: TrackId = r.get(0)?;
                let entry = info_map.entry(id).or_default();
                if entry.source_id.is_none() {
                    entry.source_id = r.get(1)?;
                }
                if entry.bpm.is_none() {
                    entry.bpm = r.get(2)?;
                }
                if entry.key.is_none() {
                    entry.key = r.get(3)?;
                }
            }
        }

        let mut loudness_map: HashMap<TrackId, Loudness> = HashMap::new();
        {
            let mut stmt = store.conn.prepare(&format!(
                "SELECT track_id, integrated_lufs, peak_db FROM loudness
                 ORDER BY track_id, {SOURCE_RANK}, source DESC"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: TrackId = r.get(0)?;
                if loudness_map.contains_key(&id) {
                    continue;
                }
                let lufs: Option<f64> = r.get(1)?;
                let peak_db: Option<f64> = r.get(2)?;
                if lufs.is_some() || peak_db.is_some() {
                    loudness_map.insert(
                        id,
                        Loudness {
                            integrated_lufs: lufs,
                            peak_db,
                        },
                    );
                }
            }
        }

        let mut beat_sources: HashMap<TrackId, Source> = HashMap::new();
        {
            let mut stmt = store.conn.prepare(&format!(
                "SELECT DISTINCT track_id, source FROM beats
                 ORDER BY track_id, {SOURCE_RANK}, source DESC"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: TrackId = r.get(0)?;
                if beat_sources.contains_key(&id) {
                    continue;
                }
                if let Ok(src) = r.get::<_, Source>(1) {
                    beat_sources.insert(id, src);
                }
            }
        }

        let mut has_sections: HashSet<TrackId> = HashSet::new();
        {
            let mut stmt = store.conn.prepare("SELECT DISTINCT track_id FROM sections")?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                has_sections.insert(r.get(0)?);
            }
        }

        let mut cue_counts: HashMap<TrackId, usize> = HashMap::new();
        {
            let mut stmt = store.conn.prepare(&format!(
                "SELECT track_id, source, COUNT(*) FROM cues
                 WHERE start >= 0
                 GROUP BY track_id, source
                 ORDER BY track_id, {SOURCE_RANK}, source DESC"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: TrackId = r.get(0)?;
                cue_counts.entry(id).or_insert(r.get::<_, usize>(2)?);
            }
        }

        struct TbRow {
            energy: f32,
            vibes: Option<VibeAxes>,
            second_camelot: Option<String>,
            cents: i32,
            vocal_pct: f32,
            automix_in: f64,
            automix_out: f64,
            match_out: Vec<f32>,
            match_in: Vec<f32>,
        }
        let mut tb_map: HashMap<TrackId, TbRow> = HashMap::new();
        {
            let mut stmt = store.conn.prepare(&format!(
                "SELECT track_id, energy_1_10, vibes_json, second_camelot, cents_offset,
                        vocal_pct, automix_in, automix_out, match_out, match_in
                 FROM track_brain_v3
                 ORDER BY track_id, {SOURCE_RANK}, source DESC"
            ))?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let id: TrackId = r.get(0)?;
                if tb_map.contains_key(&id) {
                    continue;
                }
                let vibes_json: String = r.get(2)?;
                let mo: Vec<u8> = r.get(8)?;
                let mi: Vec<u8> = r.get(9)?;
                tb_map.insert(
                    id,
                    TbRow {
                        energy: r.get(1)?,
                        vibes: serde_json::from_str::<VibeAxes>(&vibes_json).ok(),
                        second_camelot: r.get(3)?,
                        cents: r.get(4)?,
                        vocal_pct: r.get(5)?,
                        automix_in: r.get(6)?,
                        automix_out: r.get(7)?,
                        match_out: blob_to_f32(&mo),
                        match_in: blob_to_f32(&mi),
                    },
                );
            }
        }

        let mut model = Self::default();
        for track in tracks {
            let info = info_map.remove(&track.id).unwrap_or_default();
            let loudness = loudness_map.remove(&track.id);
            let beat_source = beat_sources.remove(&track.id);
            let analysis = beat_source.is_some() || has_sections.contains(&track.id);
            let cues = cue_counts.remove(&track.id).unwrap_or(0);
            let (
                energy_1_10,
                vibes,
                second_camelot,
                a4_cents,
                vocal_pct,
                automix_in,
                automix_out,
                match_out,
                match_in,
            ) = match tb_map.remove(&track.id) {
                Some(tb) => (
                    Some(tb.energy),
                    tb.vibes,
                    tb.second_camelot,
                    Some(tb.cents),
                    Some(tb.vocal_pct),
                    Some(tb.automix_in),
                    Some(tb.automix_out),
                    tb.match_out,
                    tb.match_in,
                ),
                None => (None, None, None, None, None, None, None, Vec::new(), Vec::new()),
            };
            model.tracks.push(TrackFacts {
                track_id: track.id,
                source_id: info.source_id,
                title: track
                    .title
                    .unwrap_or_else(|| filename(&track.path).to_owned()),
                artist: track.artist,
                bpm: info.bpm,
                key: info.key.filter(|key| !key.trim().is_empty()),
                loudness,
                beat_source,
                analysis_available: Some(analysis),
                cue_count: Some(cues),
                energy_1_10,
                vibes,
                second_camelot,
                a4_cents,
                vocal_pct,
                automix_in,
                automix_out,
                match_out,
                match_in,
                hash: track.content_hash,
            });
        }
        let known: HashSet<_> = model.tracks.iter().map(|track| track.track_id).collect();
        let source_ids: HashMap<PlaylistId, String> = store
            .conn
            .prepare("SELECT id,source_id FROM playlists WHERE source_id IS NOT NULL")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        model.playlists = store
            .playlists()?
            .into_iter()
            .filter(|playlist| playlist.kind != PlaylistKind::History)
            .filter_map(|playlist| {
                Some(NativeScope {
                    source_id: source_ids.get(&playlist.id)?.clone(),
                    name: playlist.name,
                    parent_source_id: playlist
                        .parent_id
                        .and_then(|parent| source_ids.get(&parent).cloned()),
                    track_ids: playlist
                        .track_ids
                        .into_iter()
                        .filter(|id| known.contains(id))
                        .collect(),
                })
            })
            .collect();
        Ok(model)
    }

    pub fn gaps(&self, draft: &Draft) -> Vec<Gap> {
        let mut seen = HashSet::new();
        let wanted = if draft.track_ids.is_empty() {
            draft.seed_track_id.as_slice()
        } else {
            &draft.track_ids
        };
        wanted
            .iter()
            .filter(|&&id| seen.insert(id))
            .filter_map(|&id| {
                let Some(track) = self.tracks.iter().find(|track| track.track_id == id) else {
                    return Some(Gap {
                        kind: GapKind::File,
                        track_id: id,
                        title: format!("Track {id}"),
                        missing: vec!["available audio file"],
                    });
                };
                let missing: Vec<_> = [
                    track.bpm.is_none().then_some("BPM"),
                    track.key.is_none().then_some("key"),
                    (track.analysis_available == Some(false))
                        .then_some("saved phrase/waveform analysis"),
                ]
                .into_iter()
                .flatten()
                .collect();
                (!missing.is_empty()).then(|| Gap {
                    kind: GapKind::Analysis,
                    track_id: id,
                    title: track.title.clone(),
                    missing,
                })
            })
            .collect()
    }

    pub fn suggest(
        &self,
        store: &Store,
        draft: &Draft,
        request: SuggestionRequest<'_>,
    ) -> Result<Vec<TrackFacts>> {
        let Some(seed) = request
            .seed
            .and_then(|id| self.tracks.iter().find(|t| t.track_id == id))
        else {
            return Ok(Vec::new());
        };

        let playlist = request.playlist.and_then(|id| {
            self.playlists
                .iter()
                .find(|playlist| playlist.source_id == id)
        });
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
            None => playlist.map(|playlist| playlist.track_ids.iter().copied().collect()),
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
                score(seed, track, &request, playlist.is_some()).map(|score| (score, track))
            })
            .collect();
        let collator = Collator::try_new(Default::default(), Default::default())?;
        candidates.sort_by(|(a_score, a), (b_score, b)| {
            b_score
                .total_cmp(a_score)
                .then_with(|| collator.compare(&a.title, &b.title))
                .then_with(|| a.track_id.cmp(&b.track_id))
        });
        let limit = request.limit.unwrap_or(3).clamp(1, 20);
        Ok(candidates
            .into_iter()
            .map(|(_, track)| track)
            .filter(|track| {
                track
                    .hash
                    .as_ref()
                    .is_none_or(|hash| hash.is_empty() || hashes.insert(hash.clone()))
            })
            .take(limit)
            .cloned()
            .collect())
    }
}

#[derive(Default)]
pub struct SuggestionRequest<'a> {
    pub seed: Option<TrackId>,
    pub local_playlist: Option<PlaylistId>,
    pub playlist: Option<&'a str>,
    pub limit: Option<usize>,
    pub priority: Priority,
    pub half_double: bool,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Priority {
    #[default]
    Balanced,
    Tempo,
    Key,
}

fn score(
    seed: &TrackFacts,
    track: &TrackFacts,
    request: &SuggestionRequest<'_>,
    playlist: bool,
) -> Option<f64> {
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
    let mut score = 0.0;
    if let Some((left, right)) = bpm {
        let mut delta = (left - right).abs();
        if request.half_double {
            delta = delta
                .min((left - right * 0.5).abs())
                .min((left - right * 2.0).abs());
        }
        score += (24.0 - delta * 3.0).max(0.0) * tempo_weight;
    }
    if let Some(distance) = keys.and_then(|(left, right)| key_relationship_distance(left, right)) {
        score += (8.0 - distance * 3.0).max(0.0) * key_weight;
    }
    // TrackBrain-Nano asymmetric Outro->Intro sonic Match embedding boost!
    if !seed.match_out.is_empty() && seed.match_out.len() == track.match_in.len() {
        let dot: f32 = seed
            .match_out
            .iter()
            .zip(&track.match_in)
            .map(|(a, b)| a * b)
            .sum();
        score += f64::from((dot.clamp(-0.2, 0.8) + 0.2) * 14.0);
    }
    if let (Some(e1), Some(e2)) = (seed.energy_1_10, track.energy_1_10) {
        let delta = e2 - e1;
        if (-1.5..=2.0).contains(&delta) {
            score += 3.0;
        }
    }
    if playlist {
        score += 2.0;
    }
    Some((score * 10.0).round() / 10.0)
}

fn key_relationship_distance(left: &str, right: &str) -> Option<f64> {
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
