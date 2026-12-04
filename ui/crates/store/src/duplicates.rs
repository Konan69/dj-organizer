use dj_core::action::Outcome;
use rusqlite::Connection;
use serde::Serialize;
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Serialize)]
struct Copy {
    id: i64,
    path: String,
    filename: String,
    folder: Option<String>,
    ext: Option<String>,
    title: Option<String>,
    artist: Option<String>,
    bitrate: Option<i64>,
    size: Option<i64>,
    duration: Option<f64>,
    video_id: Option<String>,
    content_hash: Option<String>,
    playlists: Vec<i64>,
}

#[derive(Serialize)]
struct Group<'a> {
    kind: &'static str,
    why: String,
    keep: &'a Copy,
    redundant: Vec<&'a Copy>,
    reclaim: i64,
}

pub(crate) fn find(db: &Connection) -> Outcome {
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
            Ok(Copy {
                id,
                path: row.get(1)?,
                filename: row.get(2)?,
                folder: row.get(3)?,
                ext: row.get(4)?,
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
        let mut by_key: HashMap<_, Vec<&Copy>> = HashMap::new();
        for track in &tracks {
            if claimed.contains(&track.id) {
                continue;
            }
            let key = match kind {
                "identical" => track.content_hash.clone(),
                "source" => track.video_id.clone(),
                _ => {
                    let folder = track.folder.as_deref().unwrap_or_default();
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
                let rank = match track.ext.as_deref() {
                    Some("m4a") => 0,
                    Some("flac") => 1,
                    Some("wav") => 2,
                    Some("aiff") => 3,
                    Some("mp3") => 4,
                    Some("webm") => 9,
                    _ => 8,
                };
                (
                    !curated,
                    rank,
                    -track.bitrate.unwrap_or_default(),
                    -track.size.unwrap_or_default(),
                )
            });
            claimed.extend(members.iter().map(|track| track.id));
            let keep = members.remove(0);
            let reclaim = members
                .iter()
                .map(|track| track.size.unwrap_or_default())
                .sum();
            groups.push(Group {
                kind,
                why,
                keep,
                redundant: members,
                reclaim,
            });
        }
    }
    groups.sort_by_key(|group| -group.reclaim);
    let redundant_ids: Vec<_> = groups
        .iter()
        .flat_map(|group| group.redundant.iter().map(|track| track.id))
        .collect();
    let reclaim: i64 = groups.iter().map(|group| group.reclaim).sum();
    Ok(
        json!({"groups": groups, "redundantIds": redundant_ids, "count": redundant_ids.len(), "reclaim": reclaim}),
    )
}

fn folder(track: &Copy) -> &str {
    track
        .folder
        .as_deref()
        .filter(|folder| !folder.is_empty())
        .unwrap_or("root")
}
