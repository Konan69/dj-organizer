use crate::{LEARN, Store, duplicates, now, read_video, set_meta};
use anyhow::{Context, ensure};
use dj_core::action::{LearnAction, LibraryAction, Outcome};
use dj_core::model::{Op, PlaylistId, TrackId};
use dj_core::paths::wsl_to_windows;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashSet;

impl Store {
    pub fn handle_library(&mut self, action: LibraryAction) -> Outcome {
        match action {
            LibraryAction::ListTracks { query, playlist } => {
                let members = playlist.map(|id| members(&self.conn, id)).transpose()?;
                let query = query.map(|query| query.to_lowercase());
                let mut tracks = self.tracks()?;
                tracks.retain(|track| {
                    members.as_ref().is_none_or(|ids| ids.contains(&track.id))
                        && query.as_ref().is_none_or(|query| {
                            [
                                Some(track.path.as_str()),
                                track.title.as_deref(),
                                track.artist.as_deref(),
                            ]
                            .into_iter()
                            .flatten()
                            .any(|field| field.to_lowercase().contains(query))
                        })
                });
                Ok(serde_json::to_value(tracks)?)
            }
            LibraryAction::ListPlaylists => Ok(serde_json::to_value(self.playlists()?)?),
            LibraryAction::ListDuplicates => {
                Ok(serde_json::to_value(duplicates::find(&self.conn)?)?)
            }
            LibraryAction::ListOps => list_ops(&self.conn),
            LibraryAction::Rescan => Ok(serde_json::to_value(
                self.scan(&dj_core::paths::library_dir()?)?,
            )?),
            action => {
                let tx = self.conn.transaction()?;
                let result = mutate_library(&tx, action)?;
                tx.commit()?;
                Ok(result)
            }
        }
    }

    pub fn handle_learn(&mut self, action: LearnAction) -> Outcome {
        let (video_id, changed) = match action {
            LearnAction::List => {
                let videos = self.learn()?;
                let count = |status: &str, kind: Option<&str>| {
                    videos
                        .iter()
                        .filter(|video| {
                            video.status == status && kind.is_none_or(|kind| video.kind == kind)
                        })
                        .count()
                };
                let open = |kind| count("queued", kind) + count("watching", kind);
                return Ok(json!({
                    "videos": videos, "counts": {
                        "total": videos.len(), "open": open(None), "watching": count("watching", None),
                        "queued": count("queued", None), "done": count("done", None),
                        "skipped": count("skipped", None),
                        "tutorials": {"open": open(Some("tutorial")), "done": count("done", Some("tutorial"))},
                        "sets": {"open": open(Some("set")), "done": count("done", Some("set"))}
                    }
                }));
            }
            LearnAction::SetStatus { video_id, status } => {
                let watched_at = (status == "done").then(now);
                let changed = self.conn.execute(
                    "UPDATE learn_videos SET status=?,watched_at=? WHERE video_id=?",
                    params![status, watched_at, video_id],
                )?;
                (video_id, changed)
            }
            LearnAction::SetNotes { video_id, notes } => {
                ensure!(notes.encode_utf16().count() <= 20_000, "notes are too long");
                let changed = self.conn.execute(
                    "UPDATE learn_videos SET notes=? WHERE video_id=?",
                    params![notes, video_id],
                )?;
                (video_id, changed)
            }
            LearnAction::SetPosition { video_id, seconds } => {
                ensure!(seconds >= 0, "position must be nonnegative");
                let changed = self.conn.execute(
                    "UPDATE learn_videos SET position=? WHERE video_id=?",
                    params![seconds, video_id],
                )?;
                (video_id, changed)
            }
        };
        ensure!(changed != 0, "Not in the watchlist: {video_id}");
        let video =
            self.conn
                .query_row(&format!("{LEARN} WHERE video_id=?"), [video_id], read_video)?;
        Ok(serde_json::to_value(video)?)
    }
}

fn members(db: &Connection, id: PlaylistId) -> rusqlite::Result<HashSet<TrackId>> {
    let mut query = db.prepare("SELECT track_id FROM memberships WHERE playlist_id=?")?;
    query.query_map([id], |row| row.get(0))?.collect()
}

fn mutate_library(db: &Connection, action: LibraryAction) -> Outcome {
    match action {
        LibraryAction::CreatePlaylist { name } => {
            let id = create_playlist(db, &name)?;
            Ok(json!({"id": id, "name": name.trim()}))
        }
        LibraryAction::RenamePlaylist { playlist, name } => {
            rename_playlist(db, playlist, &name)?;
            Ok(json!({"ok": true}))
        }
        LibraryAction::DeletePlaylist { playlist } => {
            delete_playlist(db, playlist)?;
            Ok(json!({"ok": true}))
        }
        LibraryAction::AddToPlaylist { playlist, tracks } => {
            Ok(json!({"changed": change_members(db, playlist, &tracks, true)?}))
        }
        LibraryAction::RemoveFromPlaylist { playlist, tracks } => {
            Ok(json!({"changed": change_members(db, playlist, &tracks, false)?}))
        }
        LibraryAction::MoveTracks { from, to, tracks } => {
            let added = change_members(db, to, &tracks, true)?;
            let removed = if from == to {
                0
            } else {
                change_members(db, from, &tracks, false)?
            };
            Ok(json!({"added": added, "removed": removed}))
        }
        LibraryAction::SetFavorite { track, favorite } => {
            set_favorite(db, track, favorite)?;
            Ok(json!({"id": track, "favorite": u8::from(favorite)}))
        }
        LibraryAction::EditTrack {
            track,
            title,
            artist,
        } => Ok(serde_json::to_value(edit_track(
            db,
            track,
            Some(title),
            Some(artist),
        )?)?),
        LibraryAction::QueueDelete { tracks, reason } => {
            queue_delete(db, &tracks, &reason)?;
            Ok(json!({"queued": tracks.len()}))
        }
        LibraryAction::UnqueueDelete { tracks } => {
            unqueue_delete(db, &tracks)?;
            Ok(json!({"ok": true}))
        }
        LibraryAction::Undo => undo(db),
        _ => unreachable!("read actions and rescan are dispatched before opening a transaction"),
    }
}

pub(crate) fn create_playlist(db: &Connection, name: &str) -> anyhow::Result<PlaylistId> {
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
}

pub(crate) fn rename_playlist(
    db: &Connection,
    playlist: PlaylistId,
    name: &str,
) -> anyhow::Result<()> {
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
}

pub(crate) fn delete_playlist(db: &Connection, playlist: PlaylistId) -> anyhow::Result<()> {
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
}

pub(crate) fn set_favorite(db: &Connection, track: TrackId, favorite: bool) -> anyhow::Result<()> {
    let changed = db.execute(
        "UPDATE tracks SET favorite=? WHERE id=?",
        params![favorite, track],
    )?;
    ensure!(changed != 0, "track not found");
    Ok(())
}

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
                "INSERT INTO memberships(playlist_id,track_id,sort) VALUES(?,?,?)
                 ON CONFLICT(playlist_id,track_id) DO NOTHING",
                params![playlist, id, max_sort + index as i64 + 1],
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

pub(crate) fn edit_track(
    db: &Connection,
    track: TrackId,
    title: Option<Option<String>>,
    artist: Option<Option<String>>,
) -> anyhow::Result<EditedTrack> {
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
}

fn list_ops(db: &Connection) -> Outcome {
    let mut query = db.prepare(
        "SELECT id,at,kind,playlist,to_playlist,track_label,undone,applied_rekordbox
         FROM ops WHERE undone=0 ORDER BY at DESC,id DESC LIMIT 500",
    )?;
    let ops = query
        .query_map([], |row| {
            Ok(Op {
                id: row.get(0)?,
                at: row.get(1)?,
                kind: row.get(2)?,
                playlist: row.get(3)?,
                to_playlist: row.get(4)?,
                track_label: row.get(5)?,
                undone: row.get::<_, Option<i64>>(6)?.unwrap_or_default() != 0,
                applied_rekordbox: row.get::<_, Option<i64>>(7)?.unwrap_or_default() != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(serde_json::to_value(ops)?)
}

#[derive(Serialize, Deserialize)]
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

    fn restore(self, db: &Connection, name: Option<&str>) -> rusqlite::Result<()> {
        db.execute(
            "INSERT INTO playlists(id,name,sort,is_manual,created_at) VALUES(?,?,?,?,?)",
            params![self.id, name, self.sort, self.is_manual, self.created_at],
        )?;
        for (track, sort) in self.members {
            db.execute(
                "INSERT INTO memberships(playlist_id,track_id,sort) VALUES(?,?,?)",
                params![self.id, track, sort],
            )?;
        }
        Ok(())
    }
}

struct UndoOp {
    id: i64,
    kind: String,
    playlist: Option<String>,
    to: Option<String>,
    hash: Option<String>,
    path: Option<String>,
    payload: Option<String>,
}

fn undo(db: &Connection) -> Outcome {
    let op = db
        .query_row(
            "SELECT id,kind,playlist,to_playlist,track_hash,track_path,payload FROM ops
         WHERE undone=0 ORDER BY at DESC,id DESC LIMIT 1",
            [],
            |row| {
                Ok(UndoOp {
                    id: row.get(0)?,
                    kind: row.get(1)?,
                    playlist: row.get(2)?,
                    to: row.get(3)?,
                    hash: row.get(4)?,
                    path: row.get(5)?,
                    payload: row.get(6)?,
                })
            },
        )
        .optional()?;
    let Some(op) = op else {
        return Ok(json!({"undone": 0}));
    };
    match op.kind.as_str() {
        "create_playlist" => {
            db.execute("DELETE FROM playlists WHERE name=?", [op.playlist])?;
        }
        "rename_playlist" if op.playlist.is_some() => {
            db.execute(
                "UPDATE playlists SET name=? WHERE name=?",
                params![op.playlist, op.to],
            )?;
        }
        "delete_playlist" => {
            if let Some(payload) = op.payload {
                serde_json::from_str::<DeletedPlaylist>(&payload)?
                    .restore(db, op.playlist.as_deref())?;
            }
        }
        "add_to" | "remove_from" => undo_membership(db, &op)?,
        "edit_metadata" => {
            if let (Some(hash), Some(payload)) = (&op.hash, &op.payload) {
                let file = db
                    .query_row(
                        "SELECT title,artist FROM tracks WHERE content_hash=? ORDER BY id LIMIT 1",
                        [hash],
                        |row| TrackText::read(row, 0),
                    )
                    .optional()?;
                if let Some(file) = file {
                    #[derive(Deserialize)]
                    struct MetadataEdit {
                        from: TrackText,
                    }
                    let edit: MetadataEdit = serde_json::from_str(payload)?;
                    edit.from.overrides(&file).save(db, hash)?;
                }
            }
        }
        _ => {}
    }
    db.execute("UPDATE ops SET undone=1 WHERE id=?", [op.id])?;
    set_meta(db, "changes_dirty", "1")?;
    Ok(json!({"undone": 1, "id": op.id}))
}

fn undo_membership(db: &Connection, op: &UndoOp) -> anyhow::Result<()> {
    let path = op.path.as_deref().map(wsl_to_windows);
    let track: Option<TrackId> = db
        .query_row(
            "SELECT id FROM tracks WHERE path=?1 COLLATE NOCASE OR content_hash=?2
         ORDER BY (path=?1 COLLATE NOCASE) DESC,missing,id LIMIT 1",
            params![path, op.hash],
            |row| row.get(0),
        )
        .optional()?;
    let playlist: Option<PlaylistId> = db
        .query_row(
            "SELECT id FROM playlists WHERE name=?",
            [&op.playlist],
            |row| row.get(0),
        )
        .optional()?;
    let (Some(track), Some(playlist)) = (track, playlist) else {
        return Ok(());
    };
    if op.kind == "add_to" {
        db.execute(
            "DELETE FROM memberships WHERE playlist_id=? AND track_id=?",
            params![playlist, track],
        )?;
    } else {
        let sort = match &op.payload {
            Some(payload) => serde_json::from_str::<Value>(payload)?["sort"].as_i64(),
            None => Some(db.query_row(
                "SELECT COALESCE(MAX(sort),0)+1 FROM memberships WHERE playlist_id=?",
                [playlist],
                |row| row.get(0),
            )?),
        };
        db.execute(
            "INSERT INTO memberships(playlist_id,track_id,sort) VALUES(?,?,?)
             ON CONFLICT(playlist_id,track_id) DO NOTHING",
            params![playlist, track, sort],
        )?;
    }
    Ok(())
}

pub(crate) fn queue_delete(
    db: &Connection,
    tracks: &[TrackId],
    reason: &str,
) -> anyhow::Result<usize> {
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
}

pub(crate) fn unqueue_delete(db: &Connection, tracks: &[TrackId]) -> anyhow::Result<()> {
    let mut query = db.prepare("DELETE FROM pending_deletes WHERE track_id=?")?;
    for id in tracks {
        query.execute([id])?;
    }
    Ok(())
}
