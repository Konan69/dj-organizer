use crate::Backend;
use crate::ytm::model::{
    YtmClassification, YtmDiff, YtmLocalPlaylist, YtmLocalTrack, YtmPlaylist, YtmRemoteTrack,
};
use anyhow::{Result, bail, ensure};
use icu_collator::{Collator, options::CollatorOptions};
use indexmap::IndexMap;
use regex::Regex;
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashSet;
use std::sync::LazyLock;

impl Backend {
    pub fn ytm_candidates(&self) -> Result<Vec<YtmPlaylist>> {
        candidates(&self.store.lock().unwrap().conn)
    }
}

fn candidates(conn: &Connection) -> Result<Vec<YtmPlaylist>> {
    let mut stmt = conn.prepare(
        "SELECT ytm_id,COALESCE(title,ytm_id),local_playlist_id,fetched_at,count
         FROM ytm_playlists ORDER BY local_playlist_id IS NULL,title",
    )?;
    Ok(stmt
        .query_map([], |row| {
            Ok(YtmPlaylist {
                ytm_id: row.get(0)?,
                title: row.get(1)?,
                local_playlist_id: row.get(2)?,
                fetched_at: row.get(3)?,
                count: row.get::<_, Option<u32>>(4)?.map(|count| count as usize),
            })
        })?
        .collect::<rusqlite::Result<_>>()?)
}

impl Backend {
    pub fn ytm_classify(&self) -> Result<YtmClassification> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        let upstream_only = candidates(conn)?
            .into_iter()
            .filter(|p| p.local_playlist_id.is_none())
            .collect();
        let mut locals = conn.prepare(
            "SELECT p.name,(SELECT COUNT(*) FROM memberships m JOIN tracks t ON t.id=m.track_id
             WHERE m.playlist_id=p.id AND t.missing=0) FROM playlists p
             WHERE NOT EXISTS(SELECT 1 FROM ytm_playlists y WHERE y.local_playlist_id=p.id)
             ORDER BY p.name",
        )?;
        let local_only = locals
            .query_map([], |row| {
                Ok(YtmLocalPlaylist {
                    name: row.get(0)?,
                    local_count: row.get::<_, u32>(1)? as usize,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(YtmClassification {
            upstream_only,
            local_only,
        })
    }
}

struct Track {
    video_id: Option<String>,
    title: Option<String>,
    artist: Option<String>,
}

fn track(row: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        video_id: row.get(0)?,
        title: row.get(1)?,
        artist: row.get(2)?,
    })
}

impl Track {
    fn key(&self) -> String {
        static NOISE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(
            r"(?i)\s*[(\[]\s*(official\s*(music\s*)?(video|audio|visualizer)|lyrics?(\s*video)?|4k|hd|hq|free\s*download|out\s*now|extended\s*mix|radio\s*edit)\s*[)\]]"
        ).unwrap()
        });
        let label = format!(
            "{} {}",
            self.artist.as_deref().unwrap_or("null"),
            self.title.as_deref().unwrap_or("null")
        )
        .to_lowercase();
        NOISE
            .replace_all(&label, " ")
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

impl Backend {
    pub fn ytm_diff(&self) -> Result<Vec<YtmDiff>> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        let mut stmt = conn.prepare(
            "SELECT y.ytm_id,y.local_playlist_id,p.name
             FROM ytm_playlists y JOIN playlists p ON p.id=y.local_playlist_id
             WHERE y.fetched_at>0 ORDER BY p.name,y.title",
        )?;
        let mut groups: IndexMap<(i64, String), Vec<String>> = IndexMap::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            groups
                .entry((row.get(1)?, row.get(2)?))
                .or_default()
                .push(row.get(0)?);
        }
        let mut upstream = conn
            .prepare("SELECT video_id,title,artist FROM ytm_tracks WHERE ytm_id=? ORDER BY sort")?;
        let mut local = conn.prepare(
            "SELECT t.video_id,t.title,t.artist FROM memberships m
             JOIN tracks t ON t.id=m.track_id WHERE m.playlist_id=? AND t.missing=0",
        )?;
        let collator = Collator::try_new(Default::default(), CollatorOptions::default())?;
        groups.sort_by(|(_, a), _, (_, b), _| collator.compare(a, b));
        let mut result = Vec::new();
        for ((id, name), sources) in groups {
            let mut union = IndexMap::new();
            for source in &sources {
                for row in upstream.query_map([source], track)? {
                    let row = row?;
                    if let Some(id) = &row.video_id {
                        union.insert(id.clone(), row);
                    }
                }
            }
            let up_keys: HashSet<_> = union.values().map(Track::key).collect();
            let locals = local
                .query_map([id], track)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let local_vids: HashSet<_> = locals
                .iter()
                .filter_map(|t| t.video_id.as_deref().filter(|id| !id.is_empty()))
                .collect();
            let local_keys: HashSet<_> = locals.iter().map(Track::key).collect();
            let up_ids: HashSet<_> = union.keys().cloned().collect();
            let ytm_count = union.len();
            let missing_locally = union
                .into_iter()
                .filter(|(id, track)| {
                    !local_vids.contains(id.as_str()) && !local_keys.contains(&track.key())
                })
                .map(|(video_id, track)| YtmRemoteTrack {
                    video_id,
                    title: track.title,
                    artist: track.artist,
                })
                .collect();
            let local_count = locals.len();
            let extra_locally: Vec<_> = locals
                .into_iter()
                .filter(|t| {
                    !t.video_id.as_deref().is_some_and(|id| up_ids.contains(id))
                        && !up_keys.contains(&t.key())
                })
                .map(|track| YtmLocalTrack {
                    title: track.title,
                    artist: track.artist,
                })
                .collect();
            result.push(YtmDiff {
                playlist: name,
                local_playlist_id: id,
                source_count: sources.len(),
                ytm_count,
                local_count,
                matched: local_count - extra_locally.len(),
                missing_locally,
                extra_locally,
            });
        }
        Ok(result)
    }

    pub fn ytm_unlink(&self, id: &str) -> Result<()> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        conn.execute(
            "UPDATE ytm_playlists SET local_playlist_id=NULL WHERE ytm_id=?",
            [id],
        )?;
        Ok(())
    }

    pub fn ytm_link(&self, local_id: i64, id: &str) -> Result<()> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        link(conn, local_id, id)
    }

    pub fn ytm_adopt(&self, id: &str) -> Result<i64> {
        let mut store = self.store.lock().unwrap();
        let conn = &mut store.conn;
        let tx = conn.transaction()?;
        let Some((name, local_id)) = tx
            .query_row(
                "SELECT title,local_playlist_id FROM ytm_playlists WHERE ytm_id=?",
                [id],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?)),
            )
            .optional()?
        else {
            bail!("unknown upstream playlist {id}");
        };
        ensure!(local_id.is_none(), "already linked");
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM playlists WHERE name=?)",
            [&name],
            |row| row.get(0),
        )?;
        ensure!(
            !exists,
            "a local playlist named “{name}” already exists — link to it instead"
        );
        tx.execute(
            "INSERT INTO playlists(name,is_manual,sort) SELECT ?1,0,COALESCE(MAX(sort),0)+1 FROM playlists",
            [&name],
        )?;
        let local_id = tx.last_insert_rowid();
        link(&tx, local_id, id)?;
        tx.commit()?;
        Ok(local_id)
    }
}

fn link(conn: &Connection, local_id: i64, id: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO ytm_playlists(ytm_id,local_playlist_id) VALUES(?,?)
             ON CONFLICT(ytm_id) DO UPDATE SET local_playlist_id=excluded.local_playlist_id",
        params![id, local_id],
    )?;
    Ok(())
}
