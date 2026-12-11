use crate::Backend;
use crate::model::{PlaylistId, TrackId};
use crate::store::{now, set_meta};
use anyhow::{Context, ensure};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

fn playlist_name(db: &Connection, id: PlaylistId) -> rusqlite::Result<Option<String>> {
    db.query_row("SELECT name FROM playlists WHERE id=?", [id], |row| {
        row.get(0)
    })
    .optional()
}

fn playlist_op(
    db: &Connection,
    kind: &str,
    name: &str,
    to: Option<&str>,
    payload: Option<String>,
) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO ops(at,kind,playlist,to_playlist,payload) VALUES(?,?,?,?,?)",
        params![now(), kind, name, to, payload],
    )?;
    set_meta(db, "changes_dirty", "1")
}

pub(crate) fn change_members(
    db: &Connection,
    playlist: PlaylistId,
    tracks: &[TrackId],
    add: bool,
) -> anyhow::Result<usize> {
    if tracks.is_empty() {
        return Ok(0);
    }
    let name = playlist_name(db, playlist)?;
    if !add && name.is_none() {
        return Ok(0);
    }
    let name = name.context("playlist not found")?;
    let max_sort: i64 = db.query_row(
        "SELECT COALESCE(MAX(sort),0) FROM memberships WHERE playlist_id=?",
        [playlist],
        |row| row.get(0),
    )?;
    let mut changed = 0;
    for (index, id) in tracks.iter().enumerate() {
        let payload = if add {
            let inserted = db.execute(
                "INSERT INTO memberships(playlist_id,track_id,sort,added_at) VALUES(?,?,?,?)
                 ON CONFLICT(playlist_id,track_id) DO NOTHING",
                params![playlist, id, max_sort + index as i64 + 1, now()],
            )?;
            if inserted == 0 {
                continue;
            }
            None
        } else {
            let sort = db
                .query_row(
                    "DELETE FROM memberships WHERE playlist_id=? AND track_id=? RETURNING sort",
                    params![playlist, id],
                    |row| row.get::<_, Option<i64>>(0),
                )
                .optional()?;
            let Some(sort) = sort else { continue };
            Some(json!({"sort": sort}).to_string())
        };
        let kind = if add { "add_to" } else { "remove_from" };
        let (hash, path, filename, artist, title): (
            Option<String>,
            String,
            String,
            Option<String>,
            Option<String>,
        ) = db.query_row(
            "SELECT content_hash,path,filename,artist,title FROM tracks WHERE id=?",
            [id],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
        let label = track_label(artist.as_deref(), title.as_deref(), &filename);
        db.execute(
            "INSERT INTO ops(at,kind,playlist,track_hash,track_path,track_label,payload) VALUES(?,?,?,?,?,?,?)",
            params![now(), kind, name, hash, path, label, payload],
        )?;
        changed += 1;
    }
    if changed != 0 {
        set_meta(db, "changes_dirty", "1")?;
    }
    Ok(changed)
}

fn track_label(artist: Option<&str>, title: Option<&str>, filename: &str) -> String {
    let label = [artist, title]
        .into_iter()
        .flatten()
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>()
        .join(" - ");
    if label.is_empty() {
        filename.to_owned()
    } else {
        label
    }
}

#[derive(Serialize, Deserialize, PartialEq)]
struct TrackText {
    title: Option<String>,
    artist: Option<String>,
}

impl TrackText {
    fn read(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<Self> {
        Ok(Self {
            title: row.get(index)?,
            artist: row.get(index + 1)?,
        })
    }

    fn overrides(self, file: &Self) -> Self {
        Self {
            title: self
                .title
                .filter(|title| Some(title) != file.title.as_ref()),
            artist: self
                .artist
                .filter(|artist| Some(artist) != file.artist.as_ref()),
        }
    }

    fn with_fallback(&self, fallback: &Self) -> Self {
        Self {
            title: self.title.clone().or_else(|| fallback.title.clone()),
            artist: self.artist.clone().or_else(|| fallback.artist.clone()),
        }
    }

    fn save(&self, db: &Connection, hash: &str) -> rusqlite::Result<()> {
        if self.title.is_none() && self.artist.is_none() {
            db.execute("DELETE FROM track_overrides WHERE track_hash=?", [hash])?;
        } else {
            db.execute(
                "INSERT INTO track_overrides(track_hash,title,artist,at) VALUES(?,?,?,?)
                 ON CONFLICT(track_hash) DO UPDATE SET title=excluded.title,artist=excluded.artist,at=excluded.at",
                params![hash, self.title, self.artist, now()],
            )?;
        }
        Ok(())
    }
}

#[derive(Serialize)]
pub struct EditedTrack {
    pub id: TrackId,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub file_title: Option<String>,
    pub file_artist: Option<String>,
    pub edited: bool,
}

#[derive(Serialize)]
struct DeletedPlaylist {
    id: PlaylistId,
    sort: Option<i64>,
    is_manual: Option<i64>,
    created_at: Option<i64>,
    members: Vec<(TrackId, Option<i64>)>,
}

impl DeletedPlaylist {
    fn read(db: &Connection, id: PlaylistId) -> rusqlite::Result<Self> {
        let (sort, is_manual, created_at) = db.query_row(
            "SELECT sort,is_manual,created_at FROM playlists WHERE id=?",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let mut query = db.prepare("SELECT track_id,sort FROM memberships WHERE playlist_id=?")?;
        let members = query
            .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Self {
            id,
            sort,
            is_manual,
            created_at,
            members,
        })
    }
}

impl Backend {
    pub fn create_playlist(&self, name: &str) -> anyhow::Result<PlaylistId> {
        self.write_library(|db| {
            let name = name.trim();
            ensure!(!name.is_empty(), "name required");
            let available: bool = db.query_row(
                "SELECT NOT EXISTS(SELECT 1 FROM playlists WHERE name=?)",
                [name],
                |row| row.get(0),
            )?;
            ensure!(available, "playlist exists");
            let id = db.query_row(
                "INSERT INTO playlists(name,sort,created_at)
                VALUES(?,(SELECT COALESCE(MAX(sort),0)+1 FROM playlists),?) RETURNING id",
                params![name, now()],
                |row| row.get(0),
            )?;
            playlist_op(db, "create_playlist", name, None, None)?;
            Ok(id)
        })
    }

    pub fn rename_playlist(&self, playlist: PlaylistId, name: &str) -> anyhow::Result<()> {
        self.write_library(|db| {
            if let Some(old) = playlist_name(db, playlist)? {
                db.execute(
                    "UPDATE playlists SET name=? WHERE id=?",
                    params![name, playlist],
                )?;
                if old != name {
                    playlist_op(db, "rename_playlist", &old, Some(name), None)?;
                }
            }
            Ok(())
        })
    }

    pub fn delete_playlist(&self, playlist: PlaylistId) -> anyhow::Result<()> {
        self.write_library(|db| {
            if let Some(name) = playlist_name(db, playlist)? {
                let snapshot = DeletedPlaylist::read(db, playlist)?;
                db.execute("DELETE FROM playlists WHERE id=?", [playlist])?;
                playlist_op(
                    db,
                    "delete_playlist",
                    &name,
                    None,
                    Some(serde_json::to_string(&snapshot)?),
                )?;
            }
            Ok(())
        })
    }

    pub fn set_favorite(&self, track: TrackId, favorite: bool) -> anyhow::Result<()> {
        let store = self.store.lock().unwrap();
        let db = &store.conn;
        let changed = db.execute(
            "UPDATE tracks SET favorite=? WHERE id=?",
            params![favorite, track],
        )?;
        ensure!(changed != 0, "track not found");
        Ok(())
    }

    pub fn edit_track(
        &self,
        track: TrackId,
        title: Option<Option<String>>,
        artist: Option<Option<String>>,
    ) -> anyhow::Result<EditedTrack> {
        self.write_library(|db| {
            let (hash, filename, file, old) = db
                .query_row(
                    "SELECT t.content_hash,t.filename,t.title,t.artist,o.title,o.artist
                 FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash WHERE t.id=?",
                    [track],
                    |row| {
                        Ok((
                            row.get::<_, Option<String>>(0)?,
                            row.get::<_, String>(1)?,
                            TrackText::read(row, 2)?,
                            TrackText::read(row, 4)?,
                        ))
                    },
                )
                .optional()?
                .context("track not found")?;
            let hash = hash
                .filter(|hash| !hash.is_empty())
                .context("track has no content_hash")?;
            let revised = TrackText {
                title: title.unwrap_or_else(|| old.title.clone()),
                artist: artist.unwrap_or_else(|| old.artist.clone()),
            }
            .overrides(&file);
            let from = old.with_fallback(&file);
            let to = revised.with_fallback(&file);
            let edited = revised.title.is_some() || revised.artist.is_some();
            if revised != old {
                revised.save(db, &hash)?;
                let record = if edited {
                    true
                } else {
                    db.execute(
                        "UPDATE ops SET undone=1 WHERE kind='edit_metadata' AND track_hash=?
                         AND undone=0 AND applied_rekordbox=0",
                        [&hash],
                    )?;
                    db.query_row(
                        "SELECT EXISTS(SELECT 1 FROM ops WHERE kind='edit_metadata' AND track_hash=?
                                       AND undone=0 AND applied_rekordbox<>0)",
                        [&hash],
                        |row| row.get(0),
                    )?
                };
                if record {
                    let at = now();
                    let label = track_label(to.artist.as_deref(), to.title.as_deref(), &filename);
                    let payload = json!({"from": from, "to": to}).to_string();
                    db.execute(
                        "INSERT INTO ops(at,kind,track_hash,track_label,payload,applied_fs) VALUES(?,'edit_metadata',?,?,?,?)",
                        params![at, hash, label, payload, at],
                    )?;
                }
            }
            Ok(EditedTrack {
                id: track,
                title: to.title,
                artist: to.artist,
                file_title: file.title,
                file_artist: file.artist,
                edited,
            })
        })
    }

    pub fn queue_delete(&self, tracks: &[TrackId], reason: &str) -> anyhow::Result<usize> {
        self.write_library(|db| {
            let mut query = db.prepare(
                "INSERT INTO pending_deletes(track_id,queued_at,reason)
                VALUES(?,?,?) ON CONFLICT(track_id) DO NOTHING",
            )?;
            let at = now();
            let mut changed = 0;
            for id in tracks {
                changed += query.execute(params![id, at, reason])?;
            }
            Ok(changed)
        })
    }

    pub fn unqueue_delete(&self, tracks: &[TrackId]) -> anyhow::Result<()> {
        self.write_library(|db| {
            let mut query = db.prepare("DELETE FROM pending_deletes WHERE track_id=?")?;
            for id in tracks {
                query.execute([id])?;
            }
            Ok(())
        })
    }
}
