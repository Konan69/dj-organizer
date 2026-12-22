mod actions;

use crate::Backend;
pub use crate::model::PlaylistKind;
pub use crate::model::TrackId as Id;
use crate::paths::local_path;
use crate::rekordbox::StoreName;
pub use crate::store::{
    ArtStats, DuplicateGroup, DuplicateList, DuplicateTrack, ResolvedDuplicates, ScanSummary,
    WarmedArt,
};
use crate::store::{duplicates, media, now};
pub use LibraryCounts as Counts;
pub use LibraryOp as Op;
pub use LibraryPlaylist as Playlist;
pub use LibraryTrack as Track;
pub use actions::EditedTrack;
use anyhow::{Context, Result, ensure};
use lofty::config::ParseOptions;
use lofty::file::TaggedFileExt;
use lofty::picture::PictureType;
use lofty::probe::Probe;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub struct LibraryState {
    pub tracks: Vec<LibraryTrack>,
    pub playlists: Vec<LibraryPlaylist>,
    pub counts: LibraryCounts,
    pub duplicate_ids: Vec<Id>,
    pub pending_rekordbox: usize,
    pub rekordbox_stale: bool,
    pub changes_clean: bool,
}

pub struct LibraryTrack {
    pub id: Id,
    pub filename: String,
    pub folder: String,
    pub ext: String,
    pub size: Option<i64>,
    pub added_at: Option<i64>,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub duration: Option<f64>,
    pub bitrate: Option<i64>,
    pub favorite: bool,
    pub playlists: Vec<Id>,
    pub unfiled: bool,
    pub pending_delete: bool,
}

impl LibraryTrack {
    pub fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.filename)
    }
}

pub struct LibraryPlaylist {
    pub id: Id,
    pub name: String,
    pub kind: PlaylistKind,
    pub parent_id: Option<Id>,
    pub count: usize,
    pub track_ids: Vec<Id>,
    pub last_added: Option<i64>,
    pub is_manual: bool,
}

#[derive(Clone)]
pub struct PlaylistChange {
    pub playlist: Option<Id>,
    pub before: Vec<Id>,
    pub after: Vec<Id>,
}

pub struct LibraryCounts {
    pub tracks: usize,
    pub favorites: usize,
    pub unfiled: usize,
    pub pending_deletes: usize,
    pub duplicates: usize,
    pub learn_open: usize,
}

pub struct LibraryOp {
    pub id: Id,
    pub at: u64,
    pub kind: String,
    pub playlist: Option<String>,
    pub to_playlist: Option<String>,
    pub track_label: Option<String>,
    pub undone: bool,
    pub applied_rekordbox: Option<i64>,
    pub applied_fs: Option<i64>,
}

pub struct PendingDelete {
    pub id: Id,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub filename: String,
    pub folder: String,
    pub reason: String,
}

pub struct DeleteStage {
    pub staged: usize,
    pub skipped: usize,
}

pub struct MoveTracks {
    pub added: usize,
    pub removed: usize,
}

pub struct OpsStats {
    pub total: usize,
    pub open: usize,
    pub pending_rekordbox: usize,
    pub pending_fs: usize,
}

pub enum OpTarget {
    Rekordbox,
    Filesystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnKind {
    Tutorial,
    Set,
}

impl LearnKind {
    pub fn as_str(self) -> &'static str {
        self.value()
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "tutorial" => Some(Self::Tutorial),
            "set" | "mix" => Some(Self::Set),
            _ => None,
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::Tutorial => "tutorial",
            Self::Set => "set",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LearnStatus {
    Queued,
    Watching,
    Done,
    Skipped,
}

impl LearnStatus {
    pub const OPTIONS: [Self; 4] = [Self::Queued, Self::Watching, Self::Done, Self::Skipped];

    pub fn is_open(self) -> bool {
        matches!(self, Self::Queued | Self::Watching)
    }

    pub fn as_str(self) -> &'static str {
        self.value()
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "queued" => Some(Self::Queued),
            "watching" => Some(Self::Watching),
            "done" => Some(Self::Done),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }

    fn value(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Watching => "watching",
            Self::Done => "done",
            Self::Skipped => "skipped",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnChapter {
    pub start: u64,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LearnVideo {
    pub video_id: String,
    pub title: String,
    pub channel: Option<String>,
    pub duration: Option<u64>,
    pub kind: LearnKind,
    pub topic: Option<String>,
    pub status: LearnStatus,
    pub notes: String,
    pub chapters: Vec<LearnChapter>,
    pub position: u64,
}

impl LearnVideo {
    pub fn channel(&self) -> &str {
        self.channel.as_deref().unwrap_or("Unknown channel")
    }

    pub fn progress(&self) -> u64 {
        match self.duration {
            Some(n) if n > 0 => ((self.position as f64 / n as f64 * 100.0).round() as u64).min(100),
            _ => 0,
        }
    }
}

pub struct LearnQueue {
    pub videos: Vec<LearnVideo>,
}

pub struct AddedVideo {
    pub video: LearnVideo,
    pub already_had: bool,
}

#[derive(Default)]
pub struct LearnPatch {
    pub title: Option<String>,
    pub kind: Option<LearnKind>,
    pub topic: Option<Option<String>>,
    pub status: Option<LearnStatus>,
    pub notes: Option<String>,
    pub position: Option<u64>,
    pub sort: Option<u64>,
}

impl Backend {
    pub fn state(&self) -> Result<LibraryState> {
        let mut state = {
            let store = self.store.lock().unwrap();
            let db = &store.conn;
            let mut memberships: HashMap<Id, Vec<Id>> = HashMap::new();
            let lists = store.playlists()?;
            let mut filed = HashSet::new();
            for p in &lists {
                for &id in &p.track_ids {
                    if p.kind == PlaylistKind::Playlist { filed.insert(id); }
                    memberships.entry(id).or_default().push(p.id);
                }
            }
            let mut query = db.prepare("SELECT track_id FROM pending_deletes")?;
            let pending = query
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<HashSet<Id>>>()?;
            let mut query = db.prepare(
                "SELECT t.id,t.filename,t.folder,t.ext,
            COALESCE(o.title,t.title),COALESCE(o.artist,t.artist),
            t.favorite IS 1,t.duration,t.bitrate,t.size,t.added_at
            FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash
            WHERE t.missing=0 ORDER BY COALESCE(o.artist,t.artist),COALESCE(o.title,t.title)",
            )?;
            let tracks = query
                .query_map([], |row| {
                    let id = row.get(0)?;
                    Ok(LibraryTrack {
                        id,
                        filename: row.get(1)?,
                        folder: row.get::<_, Option<_>>(2)?.unwrap_or_default(),
                        ext: row.get::<_, Option<_>>(3)?.unwrap_or_default(),
                        title: row.get(4)?,
                        artist: row.get(5)?,
                        favorite: row.get(6)?,
                        duration: row.get(7)?,
                        bitrate: row.get(8)?,
                        size: row.get(9)?,
                        added_at: row.get(10)?,
                        playlists: memberships.remove(&id).unwrap_or_default(),
                        unfiled: !filed.contains(&id),
                        pending_delete: pending.contains(&id),
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let available: HashSet<_> = tracks.iter().map(|t| t.id).collect();
            let mut recent = HashMap::new();
            let mut history = db.prepare(
                "SELECT id,kind,playlist,to_playlist FROM ops WHERE undone=0 AND playlist IS NOT NULL
                 AND kind IN ('add_to','rename_playlist','create_playlist','delete_playlist') ORDER BY id"
            )?;
            let mut rows = history.query([])?;
            while let Some(row) = rows.next()? {
                let name: String = row.get(2)?;
                match row.get_ref(1)?.as_str()? {
                    "add_to" => { recent.insert(name, row.get::<_, i64>(0)?); }
                    "rename_playlist" => {
                        if let Some(last) = recent.remove(&name) {
                            recent.insert(row.get(3)?, last);
                        }
                    }
                    _ => { recent.remove(&name); }
                }
            }
            let playlists: Vec<_> = lists.into_iter().map(|p| LibraryPlaylist {
                id: p.id,
                last_added: recent.get(&p.name).copied(),
                name: p.name,
                kind: p.kind,
                parent_id: p.parent_id,
                is_manual: p.is_manual,
                count: p.track_ids.iter().filter(|id| available.contains(id)).count(),
                track_ids: p.track_ids,
            }).collect();
            let duplicates = duplicates::find(db)?;
            let learn_open = db.query_row(
                "SELECT COUNT(*) FROM learn_videos WHERE status IN ('queued','watching')",
                [],
                |row| row.get(0),
            )?;
            LibraryState {
                counts: LibraryCounts {
                    tracks: tracks.len(),
                    unfiled: tracks.iter().filter(|t| t.unfiled).count(),
                    favorites: tracks.iter().filter(|t| t.favorite).count(),
                    pending_deletes: pending.len(),
                    duplicates: duplicates.count,
                    learn_open,
                },
                duplicate_ids: duplicates.redundant_ids,
                changes_clean: playlists.is_empty() && pending.is_empty(),
                pending_rekordbox: 0,
                rekordbox_stale: true,
                tracks,
                playlists,
            }
        };
        let observed = self.observe(StoreName::Rekordbox);
        if let Ok(plan) = self.plan_with_observation(StoreName::Rekordbox, &observed) {
            state.pending_rekordbox = plan.pending;
            state.rekordbox_stale = plan.stale;
        }
        if observed.reason.is_none() {
            if let Ok(changes) = self.changes_with_observation(&observed) {
                state.changes_clean = changes.summary.clean;
            }
        } else {
            state.changes_clean =
                state.pending_rekordbox == 0 && state.counts.pending_deletes == 0;
        }
        Ok(state)
    }

    fn write_library<T>(&self, work: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        let result = work(&tx)?;
        tx.commit()?;
        Ok(result)
    }

    pub fn edit_playlists(&self, changes: &[PlaylistChange]) -> Result<()> {
        self.write_library(|tx| {
            for change in changes {
                let PlaylistChange { playlist, before, after } = change;
                let old: HashSet<_> = before.iter().copied().collect();
                let new: HashSet<_> = after.iter().copied().collect();
                ensure!(new.len() == after.len(), "Duplicate playlist entry");
                let mut read = tx.prepare(if playlist.is_some() {
                    "SELECT track_id FROM memberships WHERE playlist_id=? ORDER BY sort,track_id"
                } else {
                    "SELECT id FROM playlists WHERE kind='playlist' ORDER BY sort,name"
                })?;
                let current = read.query_map(params_from_iter(playlist.iter()), |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<Id>>>()?;
                ensure!(current == *before, "Playlist changed. Refresh and try again.");
                if let Some(id) = playlist {
                    let kind: PlaylistKind = tx.query_row("SELECT kind FROM playlists WHERE id=?", [id], |r| r.get(0))?;
                    ensure!(kind == PlaylistKind::Playlist, "This list is read-only");
                    let add: Vec<_> = after.iter().copied().filter(|t| !old.contains(t)).collect();
                    let remove: Vec<_> = before.iter().copied().filter(|t| !new.contains(t)).collect();
                    actions::change_members(tx, *id, &add, true)?;
                    actions::change_members(tx, *id, &remove, false)?;
                    if before.iter().filter(|t| new.contains(t)).chain(add.iter()).eq(after) {
                        continue;
                    }
                    let mut write = tx.prepare("UPDATE memberships SET sort=? WHERE playlist_id=? AND track_id=?")?;
                    for (index, track) in after.iter().enumerate() {
                        write.execute(params![index + 1, id, track])?;
                    }
                } else {
                    ensure!(old == new, "The playlists have changed");
                    let mut write = tx.prepare("UPDATE playlists SET sort=? WHERE id=?")?;
                    for (index, id) in after.iter().enumerate() {
                        write.execute(params![index + 1, id])?;
                    }
                }
            }
            Ok(())
        })
    }

    pub fn membership(&self, playlist: Id, tracks: &[Id], add: bool) -> Result<usize> {
        self.write_library(|tx| actions::change_members(tx, playlist, tracks, add))
    }

    pub fn move_tracks(&self, from: Option<Id>, to: Id, tracks: &[Id]) -> Result<MoveTracks> {
        self.write_library(|tx| {
            let added = actions::change_members(tx, to, tracks, true)?;
            let removed = if let Some(from) = from.filter(|from| *from != to) {
                actions::change_members(tx, from, tracks, false)?
            } else {
                0
            };
            Ok(MoveTracks { added, removed })
        })
    }

    pub fn pending_deletes(&self) -> Result<Vec<PendingDelete>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(
            "SELECT t.id,t.title,t.artist,t.filename,t.folder,p.reason
            FROM pending_deletes p JOIN tracks t ON t.id=p.track_id",
        )?;
        Ok(query
            .query_map([], |row| {
                Ok(PendingDelete {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    artist: row.get(2)?,
                    filename: row.get(3)?,
                    folder: row.get::<_, Option<_>>(4)?.unwrap_or_default(),
                    reason: row.get::<_, Option<_>>(5)?.unwrap_or_default(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn stage_deletes(&self, requested: Option<&[Id]>) -> Result<DeleteStage> {
        self.write_library(|tx| {
            let mut pending = tx.prepare("SELECT t.id,t.content_hash,t.path,t.title,t.artist
                FROM pending_deletes p JOIN tracks t ON t.id=p.track_id")?;
            let tracks = pending.query_map([], |r| Ok((
                r.get::<_,Id>(0)?, r.get::<_,Option<String>>(1)?, r.get::<_,String>(2)?,
                r.get::<_,Option<String>>(3)?, r.get::<_,Option<String>>(4)?,
            )))?.collect::<rusqlite::Result<Vec<_>>>()?;
            let by_id: HashMap<_, _> = tracks.iter().map(|track| (track.0, track)).collect();
            let (entries, mut skipped) = if let Some(ids) = requested {
                let mut seen = HashSet::new();
                let entries: Vec<_> = ids.iter().filter(|id| seen.insert(**id))
                    .filter_map(|id| by_id.get(id).copied()).collect();
                let skipped = ids.len() - entries.len();
                (entries, skipped)
            } else {
                (tracks.iter().collect(), 0)
            };
            let mut select = tx.prepare("SELECT EXISTS(SELECT 1 FROM ops WHERE kind='delete_track' AND track_hash=? AND undone=0)")?;
            let mut insert = tx.prepare("INSERT INTO ops(at,kind,track_hash,track_path,track_label)
                VALUES(?,'delete_track',?,?,?)")?;
            let mut staged = 0;
            for (_, hash, path, title, artist) in entries {
                let already_open: bool = select.query_row([hash.as_deref().filter(|s| !s.is_empty())], |r| r.get(0))?;
                if already_open {
                    skipped += 1;
                    continue;
                }
                let label = [artist.as_deref(), title.as_deref()].into_iter().flatten()
                    .filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" - ");
                staged += insert.execute(params![now(),hash,path,label])?;
            }
            Ok(DeleteStage { staged, skipped })
        })
    }

    pub fn duplicates(&self) -> Result<duplicates::DuplicateList> {
        duplicates::find(&self.store.lock().unwrap().conn)
    }

    pub fn resolve_duplicates(&self) -> Result<duplicates::ResolvedDuplicates> {
        self.write_library(duplicates::resolve)
    }

    pub fn ops(&self, limit: usize, include_undone: bool) -> Result<Vec<LibraryOp>> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!(
            "{OP_SELECT} WHERE ? OR undone=0 ORDER BY at DESC,id DESC LIMIT ?"
        ))?;
        Ok(query
            .query_map(params![include_undone, i64::try_from(limit)?], read_op)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn track_history(&self, id: Id) -> Result<Vec<LibraryOp>> {
        let store = self.store.lock().unwrap();
        let track = store.track(id)?.context("track not found")?;
        let wsl = crate::paths::windows_to_wsl(&track.path);
        let mut query = store.conn.prepare(&format!(
            "{OP_SELECT}
            WHERE (?1 IS NOT NULL AND track_hash=?1) OR
            ((?1 IS NULL OR track_hash IS NULL) AND
                (track_path=?2 COLLATE NOCASE OR track_path=?3 COLLATE NOCASE))
            ORDER BY at DESC,id DESC"
        ))?;
        Ok(query
            .query_map(params![track.content_hash, track.path, wsl], read_op)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn ops_stats(&self) -> Result<OpsStats> {
        Ok(self.store.lock().unwrap().conn.query_row(
            "SELECT COUNT(*),COUNT(CASE WHEN undone=0 THEN 1 END),
            COUNT(CASE WHEN undone=0 AND applied_rekordbox=0 THEN 1 END),
            COUNT(CASE WHEN undone=0 AND applied_fs=0 THEN 1 END) FROM ops",
            [],
            |r| {
                Ok(OpsStats {
                    total: r.get(0)?,
                    open: r.get(1)?,
                    pending_rekordbox: r.get(2)?,
                    pending_fs: r.get(3)?,
                })
            },
        )?)
    }

    fn update_ops(&self, ids: &[Id], store: Option<OpTarget>) -> Result<usize> {
        let (sql, value) = match store {
            None => ("UPDATE ops SET undone=? WHERE id=?", 1),
            Some(OpTarget::Rekordbox) => ("UPDATE ops SET applied_rekordbox=? WHERE id=?", now()),
            Some(OpTarget::Filesystem) => ("UPDATE ops SET applied_fs=? WHERE id=?", now()),
        };
        self.write_library(|tx| {
            let mut changed = 0;
            let mut query = tx.prepare(sql)?;
            for id in ids {
                changed += query.execute(params![value, id])?;
            }
            Ok(changed)
        })
    }

    pub fn warm_art(&self) -> Result<WarmedArt> {
        let ids = {
            let store = self.store.lock().unwrap();
            let mut query = store
                .conn
                .prepare("SELECT DISTINCT video_id FROM tracks WHERE video_id IS NOT NULL")?;
            query
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<Vec<String>>>()?
        };
        Ok(media::Art::new(&self.data_dir).warm(&ids))
    }

    pub fn learn_queue(&self) -> Result<LearnQueue> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(&format!("{LEARN_SELECT} ORDER BY CASE status
            WHEN 'watching' THEN 0 WHEN 'queued' THEN 1 WHEN 'done' THEN 2 ELSE 3 END, sort, added_at"))?;
        let videos = query
            .query_map([], read_learn_video)?
            .collect::<rusqlite::Result<_>>()?;
        Ok(LearnQueue { videos })
    }

    fn learn_details(conn: &Connection, id: &str) -> Result<Option<LearnVideo>> {
        Ok(conn
            .query_row(
                &format!("{LEARN_SELECT} WHERE video_id=?"),
                [id],
                read_learn_video,
            )
            .optional()?)
    }

    pub fn learn_add(&self, url: &str, kind: LearnKind, topic: Option<&str>) -> Result<AddedVideo> {
        ensure!(
            (1..=400).contains(&url.encode_utf16().count()),
            "invalid URL length"
        );
        ensure!(
            topic.is_none_or(|s| s.encode_utf16().count() <= 80),
            "invalid topic length"
        );
        let id = &media::video_id(url)?;
        if let Some(video) = Self::learn_details(&self.store.lock().unwrap().conn, id)? {
            return Ok(AddedVideo {
                video,
                already_had: true,
            });
        }
        let details = media::probe(id)?;
        let store = self.store.lock().unwrap();
        store.conn.execute("INSERT INTO learn_videos(video_id,title,channel,duration,kind,topic,chapters,sort,added_at)
            VALUES(?,?,?,?,?,?,?,(SELECT COALESCE(MAX(sort),0)+1 FROM learn_videos),?)",
            params![id,details.title,details.channel,details.duration,kind.value(),topic,details.chapters,now()])?;
        let video = Self::learn_details(&store.conn, id)?.context("video was not saved")?;
        Ok(AddedVideo {
            video,
            already_had: false,
        })
    }

    pub fn learn_update(&self, id: &str, edit: LearnPatch) -> Result<LearnVideo> {
        let store = self.store.lock().unwrap();
        let mut sets = Vec::new();
        let mut values = Vec::new();
        let mut add = |name, value| {
            sets.push(name);
            values.push(value);
        };
        if let Some(title) = edit.title {
            ensure!(
                !title.is_empty() && title.encode_utf16().count() <= 300,
                "invalid title"
            );
            add("title=?", Sql::Text(title));
        }
        if let Some(kind) = edit.kind {
            add("kind=?", Sql::Text(kind.value().into()));
        }
        if let Some(topic) = edit.topic {
            ensure!(
                topic
                    .as_ref()
                    .is_none_or(|s| s.encode_utf16().count() <= 80),
                "invalid topic"
            );
            add("topic=?", topic.map_or(Sql::Null, Sql::Text));
        }
        if let Some(status) = edit.status {
            add("status=?", Sql::Text(status.value().into()));
            add(
                "watched_at=?",
                if status == LearnStatus::Done {
                    Sql::Integer(now())
                } else {
                    Sql::Null
                },
            );
        }
        if let Some(notes) = edit.notes {
            ensure!(notes.encode_utf16().count() <= 20000, "notes are too long");
            add("notes=?", Sql::Text(notes));
        }
        if let Some(position) = edit.position {
            add("position=?", Sql::Integer(i64::try_from(position)?));
        }
        if let Some(sort) = edit.sort {
            add("sort=?", Sql::Integer(i64::try_from(sort)?));
        }
        if !sets.is_empty() {
            values.push(Sql::Text(id.into()));
            store.conn.execute(
                &format!(
                    "UPDATE learn_videos SET {} WHERE video_id=?",
                    sets.join(",")
                ),
                params_from_iter(values),
            )?;
        }
        Self::learn_details(&store.conn, id)?.with_context(|| format!("Not in the watchlist: {id}"))
    }

    pub fn learn_refresh(&self, id: &str) -> Result<LearnVideo> {
        let store = self.store.lock().unwrap();
        ensure!(
            Self::learn_details(&store.conn, id)?.is_some(),
            "Not in the watchlist: {id}"
        );
        drop(store);
        let details = media::probe(id)?;
        let store = self.store.lock().unwrap();
        store.conn.execute(
            "UPDATE learn_videos SET title=?,channel=?,duration=?,chapters=? WHERE video_id=?",
            params![
                details.title,
                details.channel,
                details.duration,
                details.chapters,
                id
            ],
        )?;
        Self::learn_details(&store.conn, id)?.with_context(|| format!("Not in the watchlist: {id}"))
    }

    pub fn learn_remove(&self, id: &str) -> Result<()> {
        ensure!(
            self.store
                .lock()
                .unwrap()
                .conn
                .execute("DELETE FROM learn_videos WHERE video_id=?", [id])?
                != 0,
            "Not in the watchlist: {id}"
        );
        Ok(())
    }
}

const OP_SELECT: &str = "SELECT id,at,kind,playlist,to_playlist,track_label,undone,applied_rekordbox,applied_fs FROM ops";

fn read_op(row: &rusqlite::Row<'_>) -> rusqlite::Result<LibraryOp> {
    Ok(LibraryOp {
        id: row.get(0)?,
        at: row.get(1)?,
        kind: row.get(2)?,
        playlist: row.get(3)?,
        to_playlist: row.get(4)?,
        track_label: row.get(5)?,
        undone: row.get::<_, Option<bool>>(6)?.unwrap_or_default(),
        applied_rekordbox: row.get(7)?,
        applied_fs: row.get(8)?,
    })
}

const LEARN_SELECT: &str = "SELECT video_id,title,channel,duration,kind,topic,status,notes,chapters,position FROM learn_videos";

fn read_learn_video(row: &rusqlite::Row<'_>) -> rusqlite::Result<LearnVideo> {
    let bad_value = |index, value| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            Box::new(std::io::Error::new(std::io::ErrorKind::InvalidData, value)),
        )
    };
    let kind: String = row.get(4)?;
    let status: String = row.get(6)?;
    let chapters: Option<String> = row.get(8)?;
    Ok(LearnVideo {
        video_id: row.get(0)?,
        title: row.get(1)?,
        channel: row.get(2)?,
        duration: row.get(3)?,
        kind: match kind.as_str() {
            "tutorial" => LearnKind::Tutorial,
            "set" => LearnKind::Set,
            _ => return Err(bad_value(4, kind)),
        },
        topic: row.get(5)?,
        status: match status.as_str() {
            "queued" => LearnStatus::Queued,
            "watching" => LearnStatus::Watching,
            "done" => LearnStatus::Done,
            "skipped" => LearnStatus::Skipped,
            _ => return Err(bad_value(6, status)),
        },
        notes: row.get(7)?,
        chapters: chapters
            .filter(|s| !s.is_empty())
            .map(|s| serde_json::from_str(&s))
            .transpose()
            .map_err(|e| bad_value(8, e.to_string()))?
            .unwrap_or_default(),
        position: row.get(9)?,
    })
}

impl Backend {
    pub fn audio_path(&self, id: Id) -> Option<PathBuf> {
        let stored = self.store.lock().ok()?.track(id).ok()??;
        let path = PathBuf::from(local_path(&stored.path));
        path.is_file().then_some(path)
    }

    pub fn cover_thumbnail(&self, id: Id) -> Result<Vec<u8>> {
        let (analysis, video) = self.store.lock().unwrap().conn.query_row(
            "SELECT i.analysis_path, t.video_id FROM tracks t
             LEFT JOIN track_info i ON i.track_id=t.id AND i.source='rekordbox' WHERE t.id=?",
            [id],
            |row| Ok((row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?)),
        )?;
        if let Some(bytes) = analysis.as_deref().and_then(crate::rekordbox::artwork) {
            return Ok(bytes);
        }
        if let Some(bytes) = video.as_deref().and_then(|v| media::Art::new(&self.data_dir).cached(v)) {
            return Ok(bytes);
        }
        self.art(id)
    }

    pub fn art(&self, id: Id) -> Result<Vec<u8>> {
        let track = self.store.lock().unwrap().track(id)?.context("no track")?;
        if let Ok(file) = Probe::open(local_path(&track.path)).and_then(|probe| {
            probe
                .options(ParseOptions::new().read_properties(false))
                .read()
        }) && let Some(art) = file.tags().iter().find_map(|tag| {
            tag.get_picture_type(PictureType::CoverFront)
                .or_else(|| tag.pictures().first())
        }) {
            return Ok(art.data().to_vec());
        }
        self.learn_thumbnail(track.video_id.as_deref().context("no art")?)
    }

    pub fn art_stats(&self) -> Result<ArtStats> {
        media::Art::new(&self.data_dir).stats()
    }

    pub fn mark_ops_applied(&self, ids: &[Id], target: OpTarget) -> Result<usize> {
        self.update_ops(ids, Some(target))
    }

    pub fn undo_ops(&self, ids: &[Id]) -> Result<usize> {
        self.update_ops(ids, None)
    }

    pub fn learn_thumbnail(&self, id: &str) -> Result<Vec<u8>> {
        media::Art::new(&self.data_dir).get(id)
    }
}

#[test]
fn moving_tracks_preserves_playlist_order_and_undo_restores_it() -> Result<()> {
    let db = Backend::open_in_memory()?;
    let source = db.create_playlist("Main")?;
    let target = db.create_playlist("Late")?;
    let a = db.register_audio_file("A.wav".as_ref())?;
    let b = db.register_audio_file("B.wav".as_ref())?;
    let c = db.register_audio_file("C.wav".as_ref())?;
    db.membership(source, &[c, b, a], true)?;
    db.membership(target, &[b], true)?;
    let mut change = [
        PlaylistChange { playlist: Some(source), before: vec![c, b, a], after: vec![b] },
        PlaylistChange { playlist: Some(target), before: vec![b], after: vec![b, c, a] },
    ];
    db.edit_playlists(&change)?;
    let read = || -> Result<_> {
        Ok(db.state()?.playlists.into_iter().map(|p| p.track_ids).collect::<Vec<_>>())
    };
    assert_eq!(read()?, [vec![b], vec![b, c, a]]);
    for edit in &mut change {
        std::mem::swap(&mut edit.before, &mut edit.after);
    }
    db.edit_playlists(&change)?;
    assert_eq!(read()?, [vec![c, b, a], vec![b]]);
    db.membership(target, &[b], false)?;
    let stale = [
        PlaylistChange { playlist: Some(source), before: vec![c, b, a], after: vec![c, a] },
        PlaylistChange { playlist: Some(target), before: vec![b], after: vec![b] },
    ];
    assert!(db.edit_playlists(&stale).is_err());
    assert_eq!(read()?, [vec![c, b, a], vec![]]);
    db.rename_playlist(target, "Closer")?;
    let replacement = db.create_playlist("Late")?;
    let lists = db.state()?.playlists;
    let recent = |id| lists.iter().find(|p| p.id == id).unwrap().last_added;
    assert!(recent(target).is_some());
    assert_eq!(recent(replacement), None);
    Ok(())
}
