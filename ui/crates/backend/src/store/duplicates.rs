use crate::store::{now, set_meta};
use rusqlite::{Connection, params};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Serialize)]
pub struct DuplicateTrack {
    pub id: i64,
    pub path: String,
    pub filename: String,
    pub folder: String,
    pub ext: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub bitrate: Option<u64>,
    pub size: Option<i64>,
    pub duration: Option<f64>,
    pub video_id: Option<String>,
    pub content_hash: Option<String>,
    pub playlists: Vec<i64>,
}

#[derive(Serialize)]
pub struct DuplicateGroup {
    pub kind: &'static str,
    pub why: String,
    pub keep: DuplicateTrack,
    pub redundant: Vec<DuplicateTrack>,
    pub reclaim: u64,
}

#[derive(Serialize)]
pub struct DuplicateList {
    pub count: usize,
    pub reclaim: u64,
    pub groups: Vec<DuplicateGroup>,
    pub redundant_ids: Vec<i64>,
}

#[derive(Serialize)]
pub struct ResolvedDuplicates {
    pub groups: usize,
    pub staged: usize,
    pub memberships_merged: usize,
    pub skipped_manual: usize,
    pub reclaim: u64,
}

fn groups(db: &Connection) -> anyhow::Result<Vec<DuplicateGroup>> {
    let mut query =
        db.prepare("SELECT playlist_id,track_id FROM memberships ORDER BY playlist_id")?;
    let mut memberships: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))? {
        let (playlist, track) = row?;
        memberships.entry(track).or_default().push(playlist);
    }
    let mut query = db.prepare("SELECT id FROM playlists WHERE is_manual=1")?;
    let manual: HashSet<i64> = query
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<HashSet<_>>>()?;
    let mut query = db.prepare(
        "SELECT id,path,filename,folder,ext,title,artist,bitrate,size,duration,video_id,content_hash
         FROM tracks WHERE missing=0 ORDER BY id",
    )?;
    let tracks = query
        .query_map([], |row| {
            let id = row.get(0)?;
            Ok(DuplicateTrack {
                id,
                path: crate::paths::local_path(&row.get::<_, String>(1)?),
                filename: row.get(2)?,
                folder: row.get::<_, Option<_>>(3)?.unwrap_or_default(),
                ext: row.get::<_, Option<_>>(4)?.unwrap_or_default(),
                title: row.get(5)?,
                artist: row.get(6)?,
                bitrate: row.get(7)?,
                size: row.get(8)?,
                duration: row.get(9)?,
                video_id: row.get(10)?,
                content_hash: row.get(11)?,
                playlists: memberships.remove(&id).unwrap_or_default(),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut claimed = HashSet::new();
    let mut groups = Vec::new();
    for kind in ["identical", "source", "twin"] {
        let mut by_key: HashMap<_, Vec<&DuplicateTrack>> = HashMap::new();
        for track in &tracks {
            if claimed.contains(&track.id) {
                continue;
            }
            let key = match kind {
                "identical" => track.content_hash.clone(),
                "source" => track.video_id.clone(),
                _ => {
                    let folder = &track.folder;
                    let stem = Path::new(&track.filename)
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy();
                    Some(format!("{folder}\0{stem}"))
                }
            };
            if let Some(key) = key.filter(|key| !key.is_empty()) {
                by_key.entry(key).or_default().push(track);
            }
        }
        let mut buckets: Vec<_> = by_key
            .into_values()
            .filter(|members| members.len() > 1)
            .collect();
        buckets.sort_by_key(|members| members[0].id);
        for mut members in buckets {
            let why = match kind {
                "identical" => {
                    let mut folders: Vec<_> = members.iter().map(|track| folder(track)).collect();
                    folders.sort_unstable();
                    folders.dedup();
                    format!("identical audio in {}", folders.join(" + "))
                }
                "source" => {
                    let rates: Vec<_> = members
                        .iter()
                        .map(|track| match track.bitrate {
                            Some(rate) => format!("{rate}k"),
                            None => "?k".to_owned(),
                        })
                        .collect();
                    format!(
                        "same source video, different encodings ({})",
                        rates.join(" / ")
                    )
                }
                _ => format!("same name in {}, different format", folder(members[0])),
            };
            members.sort_by_key(|track| {
                let curated = track.playlists.iter().any(|id| manual.contains(id));
                let rank = match track.ext.as_str() {
                    "m4a" => 0,
                    "flac" => 1,
                    "wav" => 2,
                    "aiff" => 3,
                    "mp3" => 4,
                    "webm" => 9,
                    _ => 8,
                };
                (
                    !curated,
                    rank,
                    std::cmp::Reverse(track.bitrate.unwrap_or_default()),
                    -track.size.unwrap_or_default(),
                )
            });
            claimed.extend(members.iter().map(|track| track.id));
            let keep = members.remove(0);
            let reclaim = members
                .iter()
                .map(|track| track.size.unwrap_or_default().max(0) as u64)
                .sum();
            groups.push(DuplicateGroup {
                kind,
                why,
                keep: keep.clone(),
                redundant: members.into_iter().cloned().collect(),
                reclaim,
            });
        }
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.reclaim));
    Ok(groups)
}

pub(crate) fn find(db: &Connection) -> anyhow::Result<DuplicateList> {
    let groups = groups(db)?;
    let redundant_ids: Vec<_> = groups
        .iter()
        .flat_map(|group| group.redundant.iter().map(|track| track.id))
        .collect();
    let reclaim = groups.iter().map(|group| group.reclaim).sum();
    Ok(DuplicateList {
        count: redundant_ids.len(),
        reclaim,
        groups,
        redundant_ids,
    })
}

fn folder(track: &DuplicateTrack) -> &str {
    if track.folder.is_empty() {
        "root"
    } else {
        &track.folder
    }
}

pub(crate) fn resolve(db: &Connection) -> anyhow::Result<ResolvedDuplicates> {
    let groups = groups(db)?;
    let mut merged = 0;
    let mut staged = 0;
    let mut reclaim = 0;
    let mut skipped_manual = 0;
    let at = now();
    let mut manual = db.prepare("SELECT is_manual IS 1 FROM playlists WHERE id=?")?;
    let mut add =
        db.prepare("INSERT OR IGNORE INTO memberships(playlist_id,track_id,sort) VALUES(?,?,0)")?;
    let mut queue = db.prepare(
        "INSERT OR IGNORE INTO pending_deletes(track_id,queued_at,reason) VALUES(?,?,'duplicate')",
    )?;
    for group in &groups {
        reclaim += group.reclaim;
        for track in &group.redundant {
            for playlist in &track.playlists {
                if manual.query_row([playlist], |row| row.get(0))? {
                    skipped_manual += 1;
                } else {
                    merged += add.execute(params![playlist, group.keep.id])?;
                }
            }
            queue.execute(params![track.id, at])?;
            staged += 1;
        }
    }
    if staged > 0 {
        set_meta(db, "changes_dirty", "1")?;
    }
    Ok(ResolvedDuplicates {
        groups: groups.len(),
        staged,
        memberships_merged: merged,
        skipped_manual,
        reclaim,
    })
}
