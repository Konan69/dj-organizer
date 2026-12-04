use crate::Backend;
use crate::model::{PlaylistId, TrackId};
use crate::paths::wsl_to_windows;
use crate::rekordbox::Dump;
use crate::store::Store;
use anyhow::Result;
use icu_collator::Collator;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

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
    pub analysis_available: Option<bool>,
    pub cue_count: Option<usize>,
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
    pub reason: Option<String>,
}

struct CachedCatalog {
    path: PathBuf,
    modified: SystemTime,
    dump: Arc<Dump>,
}

impl Backend {
    pub(super) fn prep_catalog(&self) -> Result<Arc<Dump>> {
        static CATALOG: Mutex<Option<CachedCatalog>> = Mutex::new(None);

        let path = crate::rekordbox::master_db()?;
        let mut cached = CATALOG.lock().unwrap();
        let wal = path.with_extension("db-wal");
        let Ok(modified) = path
            .metadata()
            .and_then(|metadata| metadata.modified())
            .map(|db| {
                wal.metadata()
                    .and_then(|metadata| metadata.modified())
                    .map_or(db, |wal| db.max(wal))
            })
        else {
            *cached = None;
            return self.rekordbox_dump().map(Arc::new);
        };
        if let Some(entry) = cached.as_ref()
            && entry.path == path
            && entry.modified == modified
        {
            return Ok(Arc::clone(&entry.dump));
        }
        *cached = None;
        let dump = Arc::new(self.rekordbox_dump()?);
        *cached = Some(CachedCatalog {
            path,
            modified,
            dump: Arc::clone(&dump),
        });
        Ok(dump)
    }
}

impl SuggestionModel {
    pub fn load(store: &Store, catalog: Result<Arc<Dump>>) -> Result<Self> {
        let mut model = Self::default();
        let catalog = match catalog {
            Ok(catalog) => catalog,
            Err(error) => {
                model.reason = Some(error.to_string());
                Arc::new(Dump {
                    tracks: Vec::new(),
                    playlist_records: Vec::new(),
                })
            }
        };
        if catalog.tracks.is_empty() && model.reason.is_none() {
            model.reason =
                Some("Rekordbox metadata unavailable; showing local preparation gaps".into());
        }
        let by_path: HashMap<_, _> = catalog
            .tracks
            .iter()
            .map(|track| (path_key(&track.path), track))
            .collect();
        let pending = pending_deletes(store)?;
        let mut tracks = store.tracks()?;
        tracks.retain(|track| !pending.contains(&track.id));
        tracks.sort_by_key(|track| track.id);
        for track in tracks {
            let native = by_path.get(&path_key(&track.path)).copied();
            let facts = TrackFacts {
                track_id: track.id,
                source_id: native.map(|rb| rb.source_id.clone()),
                title: track
                    .title
                    .or_else(|| {
                        native.and_then(|rb| {
                            rb.title.as_deref().and_then(nonempty).map(str::to_owned)
                        })
                    })
                    .unwrap_or_else(|| filename(&track.path).to_owned()),
                artist: track.artist.or_else(|| {
                    native.and_then(|rb| rb.artist.as_deref().and_then(nonempty).map(str::to_owned))
                }),
                bpm: native.and_then(|rb| rb.bpm),
                key: native.and_then(|rb| rb.key.as_deref().and_then(nonempty).map(str::to_owned)),
                analysis_available: native.map(|rb| {
                    rb.analysis_data_path
                        .as_deref()
                        .and_then(nonempty)
                        .is_some()
                }),
                cue_count: native.map(|rb| rb.cues.iter().filter(|cue| cue.time >= 0.0).count()),
                hash: track.content_hash,
            };
            model.tracks.push(facts);
        }
        let ids_by_source: HashMap<_, _> = model
            .tracks
            .iter()
            .filter_map(|track| Some((track.source_id.as_deref()?, track.track_id)))
            .collect();
        model.playlists = catalog
            .playlist_records
            .iter()
            .map(|playlist| NativeScope {
                source_id: playlist.source_id.clone(),
                name: playlist.name.clone(),
                parent_source_id: playlist
                    .parent_source_id
                    .as_ref()
                    .filter(|id| !id.trim().is_empty())
                    .cloned(),
                track_ids: playlist
                    .members
                    .iter()
                    .filter_map(|member| {
                        ids_by_source.get(member.track_source_id.as_str()).copied()
                    })
                    .collect(),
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

fn path_key(path: &str) -> String {
    wsl_to_windows(path).replace('/', "\\").to_lowercase()
}

fn nonempty(value: &str) -> Option<&str> {
    (!value.trim().is_empty()).then_some(value)
}
