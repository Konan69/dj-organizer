mod actions;
mod duplicates;
mod library_api;
mod media;
mod scan;

use dj_core::model::{LearnVideo, Playlist, StagedTrack, Track, TrackId};
use dj_core::paths::wsl_to_windows;
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, OptionalExtension, Row, params, params_from_iter};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const TRACKS: &str = "SELECT t.id, t.path, COALESCE(o.title,t.title), COALESCE(o.artist,t.artist),
    t.album,t.genre,t.duration,t.bitrate,t.size,t.video_id,t.added_at,
    COALESCE(t.missing,0),COALESCE(t.favorite,0),t.content_hash
    FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash";

const LEARN: &str = "SELECT video_id,title,channel,duration,kind,topic,status,notes,position
    FROM learn_videos";

pub use actions::EditedTrack;
pub use duplicates::{DuplicateGroup, DuplicateList, DuplicateTrack, ResolvedDuplicates};
pub use library_api::{
    AddedVideo, DeleteStage, LearnChapter, LearnKind, LearnPatch, LearnQueue, LearnStatus,
    LearnVideo as LibraryLearnVideo, LibraryCounts, LibraryOp, LibraryPlaylist, LibraryState,
    LibraryTrack, MoveTracks, OpTarget, OpsStats, PendingDelete,
};
pub use media::{Art, ArtStats, WarmedArt, video_id};
pub use scan::ScanSummary;

pub struct Store {
    pub conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(include_str!("schema.sql"))?;
        Ok(Self { conn })
    }

    pub fn import_legacy(&mut self, old_db: &Path) -> anyhow::Result<()> {
        let source = Connection::open_with_flags(old_db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let source = source.unchecked_transaction()?;
        let dest = self.conn.transaction()?;
        for table in [
            "tracks",
            "track_overrides",
            "playlists",
            "memberships",
            "pending_deletes",
            "meta",
            "ytm_playlists",
            "ytm_tracks",
            "ytm_staged",
            "track_replacements",
            "learn_videos",
            "ops",
        ] {
            let mut read = source.prepare(&format!("SELECT * FROM {table}"))?;
            let column_count = read.column_count();
            let columns = read.column_names().join(",");
            let placeholders = vec!["?"; column_count].join(",");
            let mut write = dest.prepare(&format!(
                "INSERT INTO {table} ({columns}) VALUES ({placeholders}) ON CONFLICT DO NOTHING"
            ))?;
            let path_col = (table == "tracks")
                .then(|| read.column_index("path"))
                .transpose()?;
            let mut rows = read.query([])?;
            while let Some(row) = rows.next()? {
                let mut values = (0..column_count)
                    .map(|index| row.get::<_, Value>(index))
                    .collect::<rusqlite::Result<Vec<_>>>()?;
                if let Some(index) = path_col {
                    let path: String = row.get(index)?;
                    values[index] = Value::Text(wsl_to_windows(&path));
                }
                write.execute(params_from_iter(values))?;
            }
        }
        dest.commit()?;
        self.conn.execute_batch("VACUUM;")?;
        Ok(())
    }

    pub fn tracks(&self) -> anyhow::Result<Vec<Track>> {
        let mut query = self.conn.prepare(&format!(
            "{TRACKS} WHERE t.missing=0 ORDER BY COALESCE(o.artist,t.artist),COALESCE(o.title,t.title)"
        ))?;
        Ok(query
            .query_map([], read_track)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn track(&self, id: TrackId) -> anyhow::Result<Option<Track>> {
        Ok(self
            .conn
            .query_row(&format!("{TRACKS} WHERE t.id=?"), [id], read_track)
            .optional()?)
    }

    pub fn playlists(&self) -> anyhow::Result<Vec<Playlist>> {
        let mut query = self.conn.prepare(
            "SELECT id,name,COALESCE(sort,0),COALESCE(is_manual,0) FROM playlists ORDER BY sort,name",
        )?;
        let mut playlists = query
            .query_map([], |row| {
                Ok(Playlist {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    sort: row.get(2)?,
                    is_manual: row.get(3)?,
                    track_ids: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut members = self.conn.prepare(
            "SELECT track_id FROM memberships WHERE playlist_id=? ORDER BY sort,track_id",
        )?;
        for playlist in &mut playlists {
            playlist.track_ids = members
                .query_map([playlist.id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
        }
        Ok(playlists)
    }

    pub fn staged(&self) -> anyhow::Result<Vec<StagedTrack>> {
        let mut query = self.conn.prepare(
            "SELECT video_id,ytm_id,local_playlist,title,artist,status,flags,staged_at
             FROM ytm_staged ORDER BY local_playlist,title,artist,video_id",
        )?;
        Ok(query
            .query_map([], |row| {
                Ok(StagedTrack {
                    video_id: row.get(0)?,
                    ytm_id: row.get(1)?,
                    local_playlist: row.get(2)?,
                    title: row.get(3)?,
                    artist: row.get(4)?,
                    status: row.get(5)?,
                    flags: row.get(6)?,
                    staged_at: row.get(7)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn learn(&self) -> anyhow::Result<Vec<LearnVideo>> {
        let mut query = self.conn.prepare(&format!(
            "{LEARN} ORDER BY CASE status WHEN 'watching' THEN 0 WHEN 'queued' THEN 1
                                         WHEN 'done' THEN 2 ELSE 3 END, sort, added_at"
        ))?;
        Ok(query
            .query_map([], read_video)?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn meta_get(&self, key: &str) -> anyhow::Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM meta WHERE key=?", [key], |r| r.get(0))
            .optional()?
            .flatten())
    }

    pub fn meta_set(&self, key: &str, value: &str) -> anyhow::Result<()> {
        set_meta(&self.conn, key, value)?;
        Ok(())
    }
}

fn read_track(row: &Row<'_>) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get(0)?,
        path: row.get(1)?,
        title: row.get(2)?,
        artist: row.get(3)?,
        album: row.get(4)?,
        genre: row.get(5)?,
        duration: row.get(6)?,
        bitrate: row.get(7)?,
        size: row.get(8)?,
        video_id: row.get(9)?,
        added_at: row.get(10)?,
        missing: row.get(11)?,
        favorite: row.get(12)?,
        content_hash: row.get(13)?,
    })
}

fn read_video(row: &Row<'_>) -> rusqlite::Result<LearnVideo> {
    Ok(LearnVideo {
        video_id: row.get(0)?,
        title: row.get(1)?,
        channel: row.get(2)?,
        duration: row.get(3)?,
        kind: row.get(4)?,
        topic: row.get(5)?,
        status: row.get(6)?,
        notes: row.get(7)?,
        position: row.get(8)?,
    })
}

fn set_meta(db: &Connection, key: &str, value: &str) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO meta(key,value) VALUES(?,?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
