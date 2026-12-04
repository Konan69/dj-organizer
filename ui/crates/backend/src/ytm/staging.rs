use crate::Backend;
use crate::ytm::model::{
    StageReport, StagedDecision, StagedFlag, StagedGroup, StagedStatus, StagedTrack,
};
use anyhow::{Context, Result, bail};
use indexmap::{IndexMap, map::Entry};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashSet};

pub(crate) const SYNC_EXCLUSIONS: &str = "'Chill house','Dubstep'";
const MEMBERSHIP_EXCLUSIONS: &str = "'BANGERS !!!!','Chill house','Dubstep','OG Grime'";

struct Candidate {
    video_id: String,
    ytm_id: String,
    playlist: String,
    title: Option<String>,
    artist: Option<String>,
    flags: Vec<&'static str>,
}

impl Backend {
    pub fn stage(&self) -> Result<StageReport> {
        let mut store = self.store.lock().unwrap();
        let conn = &mut store.conn;
        let mut unique = IndexMap::new();
        let mut stmt = conn.prepare(&format!(
            "SELECT t.video_id,t.ytm_id,p.name,t.title,t.artist,
                    COALESCE(y.count,0),COALESCE(t.unavailable,0)
             FROM ytm_playlists y
             JOIN playlists p ON p.id=y.local_playlist_id
             JOIN ytm_tracks t ON t.ytm_id=y.ytm_id
             WHERE t.video_id IS NOT NULL AND p.name NOT IN ({SYNC_EXCLUSIONS})
               AND NOT EXISTS (SELECT 1 FROM tracks l WHERE l.missing=0 AND l.video_id=t.video_id)
             ORDER BY p.name,y.ytm_id,t.sort,t.video_id"
        ))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let title: Option<String> = row.get(3)?;
            let junk = title.as_ref().is_some_and(|title| {
                let lower = title.to_ascii_lowercase();
                lower.trim().is_empty()
                    || lower.contains("rain sounds")
                    || lower.contains("your popular")
            });
            let flags = [
                (row.get::<_, i64>(5)? > 300, "oversized"),
                (junk, "junk"),
                (row.get::<_, bool>(6)?, "unavailable"),
            ];
            let video_id: String = row.get(0)?;
            let candidate = match unique.entry(video_id.clone()) {
                Entry::Occupied(entry) => entry.into_mut(),
                Entry::Vacant(entry) => entry.insert(Candidate {
                    video_id,
                    ytm_id: row.get(1)?,
                    playlist: row.get(2)?,
                    title,
                    artist: row.get(4)?,
                    flags: Vec::new(),
                }),
            };
            for (present, flag) in flags {
                if present && !candidate.flags.contains(&flag) {
                    candidate.flags.push(flag);
                }
            }
        }
        drop(rows);
        drop(stmt);

        let tx = conn.transaction()?;
        let now = super::now();
        let mut by_playlist = BTreeMap::new();
        let mut skipped = 0;
        let mut staged = 0;
        for row in unique.into_values() {
            let inserted = tx.execute(
                "INSERT OR IGNORE INTO ytm_staged
                 (video_id,ytm_id,local_playlist,title,artist,status,flags,staged_at)
                 VALUES(?,?,?,?,?,'pending',?,?)",
                params![
                    row.video_id,
                    row.ytm_id,
                    row.playlist,
                    row.title,
                    row.artist,
                    row.flags.join(","),
                    now
                ],
            )?;
            if inserted > 0 {
                staged += 1;
                *by_playlist.entry(row.playlist).or_insert(0) += 1;
            } else {
                if row.flags.contains(&"unavailable") {
                    add_flag(&tx, &row.video_id, "unavailable")?;
                }
                skipped += 1;
            }
        }
        tx.commit()?;
        Ok(StageReport {
            staged,
            skipped,
            by_playlist,
        })
    }

    pub fn staged(&self) -> Result<Vec<StagedGroup>> {
        let store = self.store.lock().unwrap();
        let mut groups = BTreeMap::new();
        for row in store.staged()? {
            let local_playlist = row
                .local_playlist
                .context("staged track has no destination")?;
            let status = match row.status.as_str() {
                "pending" => StagedStatus::Pending,
                "approved" => StagedStatus::Approved,
                "rejected" => StagedStatus::Rejected,
                "downloaded" => StagedStatus::Downloaded,
                status => bail!("unknown staged status {status}"),
            };
            let group = groups
                .entry(local_playlist.clone())
                .or_insert_with(|| StagedGroup {
                    local_playlist,
                    rows: Vec::new(),
                });
            group.rows.push(StagedTrack {
                video_id: row.video_id,
                title: row.title,
                artist: row.artist,
                status,
                flags: row.flags,
            });
        }
        Ok(groups.into_values().collect())
    }

    pub fn set_staged(&self, ids: &[String], decision: StagedDecision) -> Result<usize> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        let (status, other) = match decision {
            StagedDecision::Approve => ("approved", "rejected"),
            StagedDecision::Reject => ("rejected", "approved"),
        };
        let tx = conn.unchecked_transaction()?;
        let mut updated = 0;
        for id in ids.iter().collect::<HashSet<_>>() {
            updated += tx.execute(
                "UPDATE ytm_staged SET status=?1 WHERE video_id=?2 AND status IN ('pending',?3)",
                params![status, id, other],
            )?;
        }
        tx.commit()?;
        Ok(updated)
    }

    pub fn flag_staged(&self, ids: &[String], flag: StagedFlag) -> Result<usize> {
        let store = self.store.lock().unwrap();
        let conn = &store.conn;
        let flag = match flag {
            StagedFlag::Unavailable => "unavailable",
            StagedFlag::Premium => "premium",
            StagedFlag::InLibrary => "in-library",
        };
        let tx = conn.unchecked_transaction()?;
        let mut updated = 0;
        for id in ids.iter().collect::<HashSet<_>>() {
            updated += add_flag(&tx, id, flag)?;
        }
        tx.commit()?;
        Ok(updated)
    }
}

fn add_flag(conn: &Connection, video_id: &str, flag: &str) -> Result<usize> {
    Ok(conn.execute(
        "UPDATE ytm_staged SET
            flags=CASE WHEN COALESCE(flags,'')='' THEN ?1
                       WHEN instr(','||flags||',',','||?1||',')>0 THEN flags
                       ELSE flags||','||?1 END,
            status='pending'
         WHERE video_id=?2 AND status IN ('pending','approved')",
        params![flag, video_id],
    )?)
}

impl Backend {
    pub fn ytm_backfill_memberships(&self) -> Result<usize> {
        let mut store = self.store.lock().unwrap();
        let conn = &mut store.conn;
        let tx = conn.transaction()?;
        let targets: Vec<(i64, i64)> = {
            let mut stmt = tx.prepare(&format!(
                "WITH own AS (
                    SELECT video_id,MIN(id) AS id FROM tracks
                    WHERE missing=0 AND video_id IS NOT NULL GROUP BY video_id
                 )
                 SELECT DISTINCT p.id,COALESCE(r.track_id,o.id) AS track_id FROM own o
                 LEFT JOIN track_replacements r ON r.video_id=o.video_id
                 JOIN ytm_tracks t ON t.video_id=o.video_id
                 JOIN ytm_playlists y ON y.ytm_id=t.ytm_id
                 JOIN playlists p ON p.id=y.local_playlist_id
                 WHERE p.name NOT IN ({MEMBERSHIP_EXCLUSIONS})
                 ORDER BY p.name,p.id,track_id"
            ))?;
            stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        let mut added = 0;
        for (playlist_id, track_id) in targets {
            added += add_membership(&tx, playlist_id, track_id)?;
        }
        tx.commit()?;
        Ok(added)
    }
}

pub(crate) fn add_download_memberships(
    conn: &Connection,
    primary: &str,
    video_id: &str,
    track_id: i64,
) -> Result<usize> {
    let mut stmt = conn.prepare(&format!(
        "SELECT id FROM playlists WHERE name=?1
         UNION
         SELECT p.id FROM ytm_tracks t
         JOIN ytm_playlists y ON y.ytm_id=t.ytm_id
         JOIN playlists p ON p.id=y.local_playlist_id
         WHERE t.video_id=?2 AND p.name NOT IN ({MEMBERSHIP_EXCLUSIONS})"
    ))?;
    let mut added = 0;
    for id in stmt.query_map(params![primary, video_id], |row| row.get(0))? {
        added += add_membership(conn, id?, track_id)?;
    }
    Ok(added)
}

pub(crate) fn add_membership(conn: &Connection, playlist_id: i64, track_id: i64) -> Result<usize> {
    let added = conn.execute(
        "INSERT OR IGNORE INTO memberships(playlist_id,track_id,sort)
         SELECT ?1,?2,COALESCE(MAX(sort),0)+1 FROM memberships WHERE playlist_id=?1",
        params![playlist_id, track_id],
    )?;
    if added > 0 {
        conn.execute(
            "INSERT INTO ops(at,kind,playlist,track_hash,track_path,track_label)
             SELECT ?1,'add_to',p.name,t.content_hash,t.path,
                    CASE WHEN COALESCE(t.artist,'')='' THEN COALESCE(NULLIF(t.title,''),t.filename)
                         WHEN COALESCE(t.title,'')='' THEN t.artist
                         ELSE t.artist||' - '||t.title END
             FROM playlists p,tracks t WHERE p.id=?2 AND t.id=?3",
            params![super::now(), playlist_id, track_id],
        )?;
        conn.execute(
            "INSERT INTO meta(key,value) VALUES('changes_dirty','1')
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [],
        )?;
    }
    Ok(added)
}
