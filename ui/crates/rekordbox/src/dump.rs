use std::collections::HashMap;
use std::path::Path;

use anyhow::{Result, bail};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use dj_core::model::RbTrack;
use rbox::MasterDb;

use crate::model::{CueKind, Dump, NativeCue, NativeMember, NativePlaylist, NativeTrack};
use crate::{master_db, open_read_only};

pub fn dump(master_db_path: Option<&Path>) -> Result<Dump> {
    let path = match master_db_path {
        Some(path) => path.to_owned(),
        None => master_db()?,
    };
    if !path.exists() {
        bail!("master.db not found");
    }
    if rbox::is_rekordbox_running() {
        bail!("rekordbox is running — close it to read the library");
    }
    read(&open_read_only(&path)?)
}

pub fn catalog(master_db_path: Option<&Path>) -> Result<Vec<RbTrack>> {
    let dump = dump(master_db_path)?;
    let names: HashMap<_, _> = dump
        .playlist_records
        .iter()
        .map(|p| (p.source_id.as_str(), p.name.as_str()))
        .collect();
    let mut playlists: HashMap<&str, Vec<String>> = HashMap::new();
    for playlist in &dump.playlist_records {
        for member in &playlist.members {
            playlists
                .entry(member.track_source_id.as_str())
                .or_default()
                .push(names[playlist.source_id.as_str()].to_owned());
        }
    }
    Ok(dump
        .tracks
        .iter()
        .map(|track| {
            let mut lists = playlists
                .remove(track.source_id.as_str())
                .unwrap_or_default();
            lists.sort();
            lists.dedup();
            RbTrack {
                content_id: track.source_id.clone(),
                path: track.path.clone(),
                title: track.title.clone(),
                artist: track.artist.clone(),
                bpm: track.bpm,
                key: track.key.clone(),
                rating: None,
                color: None,
                comment: track.comment.clone(),
                cue_count: track.cues.len() as i64,
                hot_cue_count: track.cues.iter().filter(|c| c.kind == CueKind::Hot).count() as i64,
                analysed: track.analysis_data_path.is_some(),
                playlists: lists,
            }
        })
        .collect())
}

pub(crate) fn read(db: &MasterDb) -> Result<Dump> {
    let mut cues: HashMap<String, Vec<NativeCue>> = HashMap::new();
    for row in cue_rows(db, None)? {
        cues.entry(row.content_id.clone())
            .or_default()
            .push(row.cue());
    }
    let tracks = content_rows(db, None)?
        .into_iter()
        .map(|row| {
            let mut track = row.track();
            track.cues = cues.remove(&track.source_id).unwrap_or_default();
            track
        })
        .collect();
    Ok(Dump {
        tracks,
        playlist_records: playlists(db)?,
    })
}

pub(crate) fn track_by_path(db: &MasterDb, path: &str) -> Result<Option<NativeTrack>> {
    let Some(row) = content_rows(db, Some(path))?.into_iter().next() else {
        return Ok(None);
    };
    let mut track = row.track();
    track.cues = cue_rows(db, Some(&track.source_id))?
        .iter()
        .map(CueRow::cue)
        .collect();
    Ok(Some(track))
}

#[derive(QueryableByName)]
struct ContentRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    path: String,
    #[diesel(sql_type = Nullable<Text>)]
    title: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    artist: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    bpm: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    key: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    comment: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    analysis: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    track_no: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    file_size: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    bit_rate: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    length: Option<i64>,
}

impl ContentRow {
    fn track(self) -> NativeTrack {
        let bpm = self
            .bpm
            .map(|bpm| {
                if bpm > 1000 {
                    bpm as f64 / 100.0
                } else {
                    bpm as f64
                }
            })
            .filter(|bpm| (20.0..=300.0).contains(bpm))
            .map(|bpm| (bpm * 100.0).round() / 100.0);
        NativeTrack {
            source_id: self.id,
            path: self.path,
            title: self.title,
            artist: self.artist,
            bpm,
            key: self.key,
            comment: self.comment.filter(|c| !c.is_empty()),
            analysis_data_path: self.analysis.filter(|a| !a.is_empty()),
            cues: Vec::new(),
            track_no: self.track_no,
            file_size: self.file_size,
            bit_rate: self.bit_rate,
            length: self.length,
        }
    }
}

fn content_rows(db: &MasterDb, path: Option<&str>) -> Result<Vec<ContentRow>> {
    let path = path.map(crate::rb_path);
    Ok(diesel::sql_query(
        "SELECT c.ID AS id, COALESCE(c.FolderPath, '') AS path, c.Title AS title, a.Name AS artist,
                c.BPM AS bpm, k.ScaleName AS key, c.Commnt AS comment,
                c.AnalysisDataPath AS analysis, c.TrackNo AS track_no, c.FileSize AS file_size,
                c.BitRate AS bit_rate, c.Length AS length
         FROM djmdContent c
         LEFT JOIN djmdArtist a ON a.ID = c.ArtistID
         LEFT JOIN djmdKey k ON k.ID = c.KeyID
         WHERE (?1 IS NULL OR lower(c.FolderPath) = lower(?1))
         ORDER BY c.rowid",
    )
    .bind::<Nullable<Text>, _>(path)
    .load(&mut db.pool.get()?)?)
}

#[derive(QueryableByName)]
struct CueRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    content_id: String,
    #[diesel(sql_type = BigInt)]
    start: i64,
    #[diesel(sql_type = BigInt)]
    end: i64,
    #[diesel(sql_type = BigInt)]
    kind: i64,
    #[diesel(sql_type = Nullable<Text>)]
    comment: Option<String>,
}

impl CueRow {
    fn cue(&self) -> NativeCue {
        let index = match self.kind {
            1..=3 => Some(self.kind as u8),
            5..=17 => Some((self.kind - 1) as u8),
            _ => None,
        };
        let comment = self
            .comment
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        let label = comment.clone().unwrap_or_else(|| match index {
            Some(slot) => format!("Hot cue {}", char::from(b'A' + slot - 1)),
            None => "Memory cue".into(),
        });
        let time = self.start.max(0) as f64 / 1000.0;
        let end = (self.end >= 0)
            .then(|| self.end as f64 / 1000.0)
            .filter(|end| *end > time);
        NativeCue {
            id: self.id.clone(),
            time,
            end_time: end,
            kind: if index.is_some() {
                CueKind::Hot
            } else {
                CueKind::Memory
            },
            index,
            raw_kind: self.kind,
            label,
            comment,
        }
    }
}

fn cue_rows(db: &MasterDb, content: Option<&str>) -> Result<Vec<CueRow>> {
    Ok(diesel::sql_query(
        "SELECT ID AS id, ContentID AS content_id, COALESCE(InMsec, 0) AS start,
                COALESCE(OutMsec, -1) AS end, COALESCE(Kind, 0) AS kind, Comment AS comment
         FROM djmdCue WHERE ContentID IS NOT NULL AND (?1 IS NULL OR ContentID = ?1) ORDER BY MAX(0, InMsec), ID",
    )
    .bind::<Nullable<Text>, _>(content)
    .load(&mut db.pool.get()?)?)
}

#[derive(QueryableByName)]
struct PlaylistRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Nullable<Text>)]
    name: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    parent: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    seq: Option<i64>,
}

#[derive(QueryableByName)]
struct MemberRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    playlist: String,
    #[diesel(sql_type = Text)]
    content: String,
    #[diesel(sql_type = Nullable<BigInt>)]
    position: Option<i64>,
}

fn playlists(db: &MasterDb) -> Result<Vec<NativePlaylist>> {
    let mut conn = db.pool.get()?;
    let rows: Vec<PlaylistRow> = diesel::sql_query(
        "SELECT ID AS id, Name AS name, ParentID AS parent, Seq AS seq FROM djmdPlaylist",
    )
    .load(&mut conn)?;
    let members: Vec<MemberRow> = diesel::sql_query(
        "SELECT s.ID AS id, s.PlaylistID AS playlist, s.ContentID AS content, s.TrackNo AS position
         FROM djmdSongPlaylist s JOIN djmdContent c ON c.ID = s.ContentID
         WHERE s.PlaylistID IS NOT NULL",
    )
    .load(&mut conn)?;
    let mut by_playlist: HashMap<String, Vec<NativeMember>> = HashMap::new();
    for row in members {
        by_playlist
            .entry(row.playlist)
            .or_default()
            .push(NativeMember {
                source_id: row.id,
                track_source_id: row.content,
                position: row.position,
            });
    }
    let mut records: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let mut members = by_playlist.remove(&row.id).unwrap_or_default();
            members.sort_by(|a, b| {
                (a.position.is_none(), a.position.unwrap_or(0), &a.source_id).cmp(&(
                    b.position.is_none(),
                    b.position.unwrap_or(0),
                    &b.source_id,
                ))
            });
            NativePlaylist {
                source_id: row.id,
                name: row.name.unwrap_or_else(|| "(unnamed)".into()),
                parent_source_id: row.parent.filter(|p| !p.is_empty()),
                sort: row.seq,
                members,
            }
        })
        .collect();
    records.sort_by(|a, b| {
        (a.sort.is_none(), a.sort.unwrap_or(0), &a.name, &a.source_id).cmp(&(
            b.sort.is_none(),
            b.sort.unwrap_or(0),
            &b.name,
            &b.source_id,
        ))
    });
    Ok(records)
}
