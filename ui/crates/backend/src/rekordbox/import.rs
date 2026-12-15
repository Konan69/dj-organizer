use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use chrono::{DateTime, NaiveDate, NaiveDateTime};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use rbox::MasterDb;
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::Backend;
use crate::analysis::CueKind;
use crate::model::PlaylistKind;
use crate::paths::{library_dir, wsl_to_windows};

use super::anlz;
use super::dump::{self, ContentRow, CueRow};
use super::model::NativeTrack;
use super::{audio_path, path_key, rb_path};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub tracks_matched: usize,
    pub tracks_added: usize,
    pub track_info: usize,
    pub playlists: usize,
    pub folders: usize,
    pub smart_lists: usize,
    pub histories: usize,
    pub memberships: usize,
    pub history_entries: usize,
    pub tags: usize,
    pub tag_links: usize,
    pub cues: usize,
    pub beats: usize,
    pub sections: usize,
    pub key_segments: usize,
    pub curves: usize,
    pub issues: Vec<String>,
}

impl ImportReport {
    pub fn to_json(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(self)?)
    }
}

#[derive(QueryableByName)]
struct TrackRow {
    #[diesel(embed)]
    content: ContentRow,
    #[diesel(sql_type = Nullable<BigInt>)]
    rating: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    color: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    genre: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    album: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    label: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    remixer: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    year: Option<i64>,
    #[diesel(sql_type = Nullable<Text>)]
    stock_date: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    date_created: Option<String>,
    #[diesel(sql_type = Nullable<BigInt>)]
    play_count: Option<i64>,
}

struct TrackImport {
    row: TrackRow,
    analysis: anlz::Raw,
    present: bool,
}

#[derive(QueryableByName)]
struct TreeRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Nullable<Text>)]
    parent: Option<String>,
    #[diesel(sql_type = BigInt)]
    sort: i64,
}

#[derive(QueryableByName)]
struct PlaylistRow {
    #[diesel(embed)]
    node: TreeRow,
    #[diesel(sql_type = BigInt)]
    attribute: i64,
    #[diesel(sql_type = Nullable<Text>)]
    smart_rule: Option<String>,
    #[diesel(sql_type = Nullable<Text>)]
    date: Option<String>,
}

struct PlaylistImport {
    node: TreeRow,
    kind: PlaylistKind,
    smart_rule: Option<String>,
    created_at: Option<i64>,
}

#[derive(QueryableByName)]
struct MemberRow {
    #[diesel(sql_type = Text)]
    group_id: String,
    #[diesel(sql_type = Text)]
    content_id: String,
    #[diesel(sql_type = BigInt)]
    sort: i64,
    #[diesel(sql_type = Nullable<Text>)]
    date: Option<String>,
}

struct Organize {
    tags: Vec<TreeRow>,
    tag_links: Vec<MemberRow>,
    playlists: Vec<PlaylistImport>,
    members: Vec<MemberRow>,
}

struct Snapshot {
    tracks: Vec<TrackImport>,
    cues: Vec<CueRow>,
    organize: Option<Organize>,
}

impl Backend {
    pub fn import_rekordbox(&self) -> Result<ImportReport> {
        dump::ensure_readable()?;
        let db = self.rekordbox_master()?;
        self.import_snapshot(&db, db.get_local_usn()?, true)
    }

    pub fn sync_rekordbox(&self) -> Result<bool> {
        if !super::master_db().is_ok_and(|path| path.exists()) {
            return Ok(false);
        }
        let db = self.rekordbox_master()?;
        let usn = db.get_local_usn()?;
        if self.store.lock().unwrap().meta_get("rekordbox_usn")? == Some(usn.to_string()) {
            return Ok(false);
        }
        self.import_snapshot(&db, usn, false)?;
        Ok(true)
    }

    fn import_snapshot(&self, db: &MasterDb, usn: i32, organize: bool) -> Result<ImportReport> {
        let mut report = ImportReport::default();
        let snapshot = Snapshot::read(db, organize, &mut report)?;
        let root = library_dir().ok();
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        snapshot.write(&tx, root.as_deref(), &mut report)?;
        crate::store::set_meta(&tx, "rekordbox_usn", &usn.to_string())?;
        tx.commit()?;
        Ok(report)
    }
}

impl Organize {
    fn read(db: &MasterDb, report: &mut ImportReport, issues: &mut usize) -> Result<Self> {
        let mut conn = db.pool.get()?;
        let tags = diesel::sql_query(
            "SELECT ID AS id, COALESCE(Name, '(unnamed)') AS name,
                    CASE WHEN Attribute = 0 THEN ParentID END AS parent, COALESCE(Seq, 0) AS sort
             FROM djmdMyTag WHERE rb_local_deleted = 0 AND Attribute IN (0, 1)
             ORDER BY Attribute DESC, Seq, ID",
        )
        .load(&mut conn)
        .context("read rekordbox tags")?;
        let tag_links = diesel::sql_query(
            "SELECT MyTagID AS group_id, ContentID AS content_id, COALESCE(TrackNo, 0) AS sort,
                    NULL AS date
             FROM djmdSongMyTag WHERE rb_local_deleted = 0
                 AND MyTagID IS NOT NULL AND ContentID IS NOT NULL",
        )
        .load(&mut conn)
        .context("read rekordbox tag links")?;
        let rows_playlist: Vec<PlaylistRow> = diesel::sql_query(
            "SELECT ID AS id, COALESCE(Name, '(unnamed)') AS name, ParentID AS parent,
                    COALESCE(Seq, 0) AS sort, Attribute AS attribute,
                    SmartList AS smart_rule, created_at AS date
             FROM djmdPlaylist WHERE rb_local_deleted = 0 AND Attribute IN (0, 1, 4)
             UNION ALL
             SELECT 'history:' || ID, COALESCE(Name, '(unnamed)'), 'history:' || ParentID,
                    COALESCE(Seq, 0), CASE WHEN Attribute = 0 THEN 5 ELSE 1 END,
                    NULL, DateCreated
             FROM djmdHistory WHERE rb_local_deleted = 0 AND Attribute IN (0, 1)
             ORDER BY sort, id",
        )
        .load(&mut conn)
        .context("read rekordbox playlists and history")?;
        let mut members: Vec<MemberRow> = diesel::sql_query(
            "SELECT m.PlaylistID AS group_id, m.ContentID AS content_id,
                    COALESCE(m.TrackNo, 0) AS sort, m.created_at AS date
             FROM djmdSongPlaylist m JOIN djmdPlaylist p ON p.ID=m.PlaylistID
             WHERE m.rb_local_deleted=0 AND p.rb_local_deleted=0 AND p.Attribute=0
                 AND m.ContentID IS NOT NULL
             UNION ALL
             SELECT 'history:' || HistoryID, ContentID, COALESCE(TrackNo, 0), created_at
             FROM djmdSongHistory WHERE rb_local_deleted = 0
                 AND HistoryID IS NOT NULL AND ContentID IS NOT NULL
             ORDER BY sort",
        )
        .load(&mut conn)
        .context("read rekordbox playlist members and plays")?;
        drop(conn);
        let history_root = PlaylistImport {
            node: TreeRow {
                id: "history".into(),
                name: "History".into(),
                parent: None,
                sort: 0,
            },
            kind: PlaylistKind::Folder,
            smart_rule: None,
            created_at: None,
        };
        let mut playlists = vec![history_root];
        for row in rows_playlist {
            let kind = match row.attribute {
                0 => PlaylistKind::Playlist,
                1 => PlaylistKind::Folder,
                4 => PlaylistKind::Smart,
                _ => PlaylistKind::History,
            };
            if kind == PlaylistKind::Smart {
                match db.get_playlist_contents(&row.node.id) {
                    Ok(contents) => {
                        members.extend(contents.into_iter().enumerate().map(|(index, item)| {
                            MemberRow {
                                group_id: row.node.id.clone(),
                                content_id: item.id,
                                sort: index as i64 + 1,
                                date: None,
                            }
                        }));
                    }
                    Err(error) => push_issue(report, issues, || {
                        format!("smart playlist {}: {error}", row.node.name)
                    }),
                }
            }
            playlists.push(PlaylistImport {
                node: row.node,
                kind,
                smart_rule: row.smart_rule,
                created_at: timestamp(row.date.as_deref()),
            });
        }
        Ok(Self {
            tags,
            tag_links,
            playlists,
            members,
        })
    }
}

impl Snapshot {
    fn read(db: &MasterDb, organize: bool, report: &mut ImportReport) -> Result<Self> {
        let mut conn = db.pool.get()?;
        let rows: Vec<TrackRow> = diesel::sql_query(
            "SELECT c.ID AS id, COALESCE(c.FolderPath, '') AS path, c.Title AS title,
                    a.Name AS artist, c.BPM AS bpm, NULLIF(k.ScaleName, '') AS key,
                    c.Commnt AS comment, c.AnalysisDataPath AS analysis, c.TrackNo AS track_no,
                    c.FileSize AS file_size, c.BitRate AS bit_rate, c.Length AS length,
                    c.Rating AS rating, NULLIF(col.Commnt, '') AS color, NULLIF(g.Name, '') AS genre,
                    NULLIF(al.Name, '') AS album, NULLIF(l.Name, '') AS label,
                    NULLIF(r.Name, '') AS remixer, c.ReleaseYear AS year,
                    c.StockDate AS stock_date, c.DateCreated AS date_created, c.DJPlayCount AS play_count
             FROM djmdContent c
             LEFT JOIN djmdArtist a ON a.ID = c.ArtistID
             LEFT JOIN djmdKey k ON k.ID = c.KeyID
             LEFT JOIN djmdColor col ON col.ID = NULLIF(c.ColorID, '0')
             LEFT JOIN djmdGenre g ON g.ID = c.GenreID
             LEFT JOIN djmdAlbum al ON al.ID = c.AlbumID
             LEFT JOIN djmdLabel l ON l.ID = c.LabelID
             LEFT JOIN djmdArtist r ON r.ID = c.RemixerID
             WHERE c.rb_local_deleted = 0
             ORDER BY c.rowid",
        )
        .load(&mut conn)
        .context("read rekordbox tracks")?;
        drop(conn);
        let mut issues = 0;
        let organize = if organize {
            Some(Organize::read(db, report, &mut issues)?)
        } else {
            None
        };
        let cues = dump::cue_rows(db).context("read rekordbox cues")?;
        let share = db.share_directory();
        let tracks = rows
            .into_iter()
            .map(|row| {
                let present = audio_path(&row.content.path).is_file();
                let analysis = match (share.as_deref(), row.content.analysis.as_deref()) {
                    (Some(share), Some(location)) if !location.is_empty() => {
                        match anlz::resolve(share, location) {
                            Ok(path) => anlz::read(&path),
                            Err(error) => anlz::Raw::missing(&error.to_string()),
                        }
                    }
                    (None, _) => anlz::Raw::missing("rekordbox share folder unavailable"),
                    _ => anlz::Raw::missing("no analysis path"),
                };
                if !analysis.issues.is_empty() {
                    push_issue(report, &mut issues, || {
                        format!("track {}: {}", row.content.id, analysis.issues.join("; "))
                    });
                }
                TrackImport {
                    row,
                    analysis,
                    present,
                }
            })
            .collect();
        if issues > report.issues.len() {
            report
                .issues
                .push(format!("{} more issues", issues - report.issues.len()));
        }
        Ok(Self {
            tracks,
            cues,
            organize,
        })
    }

    fn write(
        self,
        tx: &Transaction<'_>,
        root: Option<&Path>,
        report: &mut ImportReport,
    ) -> Result<()> {
        tx.execute_batch(
            "DELETE FROM track_info WHERE source='rekordbox';
             DELETE FROM cues WHERE source='rekordbox';
             DELETE FROM beats WHERE source='rekordbox';
             DELETE FROM sections WHERE source='rekordbox';
             DELETE FROM key_segments WHERE source='rekordbox';
             DELETE FROM loudness WHERE source='rekordbox';
             DELETE FROM curves WHERE source='rekordbox';",
        )?;

        let mut existing = tx.prepare("SELECT path, id FROM tracks ORDER BY missing, id")?;
        let mut paths = HashMap::new();
        for row in existing.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })? {
            let (path, id) = row?;
            paths.entry(path_key(&path)).or_insert(id);
        }
        let mut tracks = HashMap::new();
        let mut imported = HashSet::new();
        let mut beat = tx.prepare(
            "INSERT INTO beats(track_id,source,idx,time,bar_beat,bpm) VALUES (?,'rekordbox',?,?,?,?)",
        )?;
        let mut section = tx.prepare(
            "INSERT INTO sections(track_id,source,idx,start,end,label,kind,mood)
             VALUES (?,'rekordbox',?,?,?,?,?,?)",
        )?;
        let mut curve = tx.prepare(
            "INSERT INTO curves(track_id,source,kind,rate,data) VALUES (?,'rekordbox',?,?,?)",
        )?;
        for track in self.tracks {
            let TrackImport {
                row,
                analysis,
                present,
            } = track;
            let TrackRow {
                content,
                rating,
                color,
                genre,
                album,
                label,
                remixer,
                year,
                stock_date,
                date_created,
                play_count,
            } = row;
            let track = content.track();
            if track.path.trim().is_empty() {
                if report.issues.len() < 50 {
                    report
                        .issues
                        .push(format!("track {}: empty path, skipped", track.source_id));
                }
                continue;
            }
            let added_at =
                timestamp(stock_date.as_deref()).or_else(|| timestamp(date_created.as_deref()));
            let key = path_key(&track.path);
            let id = if let Some(&id) = paths.get(&key) {
                tx.execute(
                    "UPDATE tracks SET missing=? WHERE id=? AND missing<>?",
                    params![!present, id, !present],
                )?;
                report.tracks_matched += 1;
                id
            } else {
                let id = insert_track(
                    tx,
                    &track,
                    root,
                    present,
                    added_at,
                    album.as_deref(),
                    genre.as_deref(),
                )?;
                paths.insert(key, id);
                report.tracks_added += 1;
                id
            };
            tracks.insert(track.source_id.clone(), id);
            if !imported.insert(id) {
                continue;
            }
            let rating = rating.map(|value| {
                if value > 5 {
                    ((value.min(255) + 25) / 51).max(1)
                } else {
                    value.max(0)
                }
            });
            report.track_info += tx.execute(
                "INSERT INTO track_info(track_id,source,source_id,rating,color,genre,album,label,
                                        remixer,year,comment,bpm,key,added_at,play_count,analysis_path)
                 VALUES (?,'rekordbox',?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![id, track.source_id, rating, color, genre, album, label, remixer, year,
                    track.comment, track.bpm, track.key, added_at, play_count, track.analysis_data_path],
            )?;
            if let Some(key) = &track.key {
                report.key_segments += tx.execute(
                    "INSERT INTO key_segments(track_id,source,idx,start,key) VALUES (?,'rekordbox',0,0,?)",
                    params![id, key],
                )?;
            }
            for (index, value) in analysis.beats.into_iter().enumerate() {
                report.beats +=
                    beat.execute(params![id, index, value.time, value.beat, value.bpm])?;
            }
            for (index, value) in analysis.phrases.into_iter().enumerate() {
                report.sections += section.execute(params![
                    id,
                    index,
                    value.start,
                    value.end,
                    value.label,
                    value.kind,
                    value.mood
                ])?;
            }
            if let Some(waveform) = analysis.waveform {
                let data: Vec<u8> = waveform
                    .samples
                    .into_iter()
                    .map(|sample| sample as u8)
                    .collect();
                report.curves += curve.execute(params![id, "waveform", None::<f64>, data])?;
            }
            if let Some((bands, rate)) = analysis.bands {
                for (kind, samples) in ["low", "mid", "high"].into_iter().zip(bands) {
                    let data: Vec<u8> = samples.into_iter().map(|sample| sample as u8).collect();
                    report.curves += curve.execute(params![id, kind, rate, data])?;
                }
            }
        }

        import_cues(tx, self.cues, &tracks, report)?;
        if let Some(organize) = self.organize {
            import_tags(tx, organize.tags, organize.tag_links, &tracks, report)?;
            import_playlists(tx, organize.playlists, organize.members, &tracks, report)?;
        }
        Ok(())
    }
}

fn timestamp(value: Option<&str>) -> Option<i64> {
    let value = value?;
    rbox::masterdb::parse_datetime(value)
        .ok()
        .map(|date| date.timestamp())
        .or_else(|| {
            DateTime::parse_from_rfc3339(value)
                .ok()
                .map(|date| date.timestamp())
        })
        .or_else(|| {
            NaiveDateTime::parse_from_str(value, "%Y-%m-%d %H:%M:%S%.f")
                .ok()
                .map(|date| date.and_utc().timestamp())
        })
        .or_else(|| {
            NaiveDate::parse_from_str(value, "%Y-%m-%d")
                .ok()
                .map(|date| date.and_time(chrono::NaiveTime::MIN).and_utc().timestamp())
        })
}

fn push_issue(report: &mut ImportReport, total: &mut usize, format: impl FnOnce() -> String) {
    *total += 1;
    if report.issues.len() < 50 {
        report.issues.push(format());
    }
}

fn insert_track(
    tx: &Transaction<'_>,
    track: &NativeTrack,
    root: Option<&Path>,
    present: bool,
    added_at: Option<i64>,
    album: Option<&str>,
    genre: Option<&str>,
) -> Result<i64> {
    let stored = wsl_to_windows(&track.path);
    let normalized = rb_path(&stored);
    let path = Path::new(&normalized);
    let filename = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(&track.path);
    let ext = path
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase());
    let local = audio_path(&stored);
    let folder = local.parent().map(|parent| {
        root.and_then(|root| parent.strip_prefix(root).ok())
            .unwrap_or(parent)
            .to_string_lossy()
            .replace('\\', "/")
    });
    Ok(tx.query_row(
        "INSERT INTO tracks(path,filename,folder,ext,title,artist,album,genre,duration,bitrate,
                            size,added_at,missing)
         VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?) RETURNING id",
        params![
            stored,
            filename,
            folder,
            ext,
            track.title,
            track.artist,
            album,
            genre,
            track.length,
            track.bit_rate,
            track.file_size,
            added_at,
            !present
        ],
        |row| row.get(0),
    )?)
}

fn import_cues(
    tx: &Transaction<'_>,
    rows: Vec<CueRow>,
    tracks: &HashMap<String, i64>,
    report: &mut ImportReport,
) -> Result<()> {
    let mut indexes = HashMap::<i64, usize>::new();
    let mut insert = tx.prepare(
        "INSERT INTO cues(track_id,source,idx,source_id,kind,slot,start,end,label,comment,color)
         VALUES (?,'rekordbox',?,?,?,?,?,?,?,?,?)",
    )?;
    for row in rows {
        let Some(&track) = tracks.get(&row.content_id) else {
            continue;
        };
        let index = indexes.entry(track).or_default();
        let cue = row.cue();
        let kind = match cue.kind {
            CueKind::Hot => "hot",
            CueKind::Memory => "memory",
        };
        report.cues += insert.execute(params![
            track,
            *index,
            cue.id,
            kind,
            cue.index,
            cue.time,
            cue.end_time,
            cue.label,
            cue.comment,
            row.color
        ])?;
        *index += 1;
    }
    Ok(())
}

fn import_tags(
    tx: &Transaction<'_>,
    tags: Vec<TreeRow>,
    links: Vec<MemberRow>,
    tracks: &HashMap<String, i64>,
    report: &mut ImportReport,
) -> Result<()> {
    let mut existing = tx.prepare(
        "SELECT source_id, id FROM tags WHERE source='rekordbox' AND source_id IS NOT NULL",
    )?;
    let mut previous = existing
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;
    let incoming: HashSet<_> = tags.iter().map(|tag| tag.id.as_str()).collect();
    for (_, id) in previous
        .iter()
        .filter(|(source_id, _)| !incoming.contains(source_id.as_str()))
    {
        tx.execute("UPDATE tags SET parent_id=NULL WHERE parent_id=?", [id])?;
        tx.execute("DELETE FROM tags WHERE id=?", [id])?;
    }
    let mut ids = HashMap::<String, i64>::new();
    for tag in tags {
        let parent = tag.parent.as_ref().and_then(|id| ids.get(id));
        let id = if let Some(id) = previous.remove(&tag.id) {
            tx.execute(
                "UPDATE tags SET parent_id=?,name=?,sort=? WHERE id=?",
                params![parent, tag.name, tag.sort, id],
            )?;
            id
        } else {
            tx.query_row(
                "INSERT INTO tags(parent_id,name,sort,source,source_id)
                 VALUES (?,?,?,'rekordbox',?) RETURNING id",
                params![parent, tag.name, tag.sort, tag.id],
                |row| row.get(0),
            )?
        };
        ids.insert(tag.id, id);
    }
    report.tags = ids.len();
    tx.execute(
        "DELETE FROM track_tags WHERE tag_id IN (SELECT id FROM tags WHERE source='rekordbox')",
        [],
    )?;
    let mut insert = tx.prepare(
        "INSERT INTO track_tags(track_id,tag_id,sort) VALUES (?,?,?) ON CONFLICT DO NOTHING",
    )?;
    for link in links {
        if let (Some(track), Some(tag)) = (tracks.get(&link.content_id), ids.get(&link.group_id)) {
            report.tag_links += insert.execute(params![track, tag, link.sort])?;
        }
    }
    Ok(())
}

fn import_playlists(
    tx: &Transaction<'_>,
    playlists: Vec<PlaylistImport>,
    members: Vec<MemberRow>,
    tracks: &HashMap<String, i64>,
    report: &mut ImportReport,
) -> Result<()> {
    let mut existing = tx.prepare(
        "SELECT source_id, id, source IS NOT NULL FROM playlists
         WHERE source_id IS NOT NULL AND (source='rekordbox' OR source IS NULL)",
    )?;
    let mut previous = existing
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                (row.get::<_, i64>(1)?, row.get::<_, bool>(2)?),
            ))
        })?
        .collect::<rusqlite::Result<HashMap<_, _>>>()?;

    let names: HashMap<_, _> = playlists
        .iter()
        .map(|p| (p.node.id.as_str(), p.node.name.as_str()))
        .collect();
    for (id, owned) in previous
        .iter()
        .filter(|(source_id, _)| !names.contains_key(source_id.as_str()))
        .map(|(_, entry)| *entry)
    {
        if owned {
            tx.execute(
                "UPDATE playlists SET parent_id=NULL WHERE parent_id=?",
                [id],
            )?;
            tx.execute("DELETE FROM playlists WHERE id=?", [id])?;
        } else {
            tx.execute("UPDATE playlists SET source_id=NULL WHERE id=?", [id])?;
        }
    }

    let mut imported = HashMap::new();
    for playlist in &playlists {
        let PlaylistImport {
            node,
            kind,
            smart_rule,
            created_at,
        } = playlist;
        let (id, owned) = if let Some((id, owned)) = previous.remove(&node.id) {
            if owned {
                let name = available_name(tx, playlist, &names, Some(id))?;
                tx.execute(
                    "UPDATE playlists SET name=?,sort=?,kind=?,smart_rule=?,created_at=? WHERE id=?",
                    params![name, node.sort, kind, smart_rule, created_at, id],
                )?;
            }
            (id, owned)
        } else {
            let linked = if *kind == PlaylistKind::Playlist {
                tx.query_row(
                    "UPDATE playlists SET source_id=?
                     WHERE name=? AND kind='playlist' AND source IS NULL AND source_id IS NULL
                     RETURNING id",
                    params![node.id, node.name],
                    |row| row.get(0),
                )
                .optional()?
            } else {
                None
            };
            if let Some(id) = linked {
                (id, false)
            } else {
                let name = available_name(tx, playlist, &names, None)?;
                let id = tx.query_row(
                    "INSERT INTO playlists(name,sort,kind,source,source_id,smart_rule,is_manual,created_at)
                     VALUES (?,?,?,'rekordbox',?,?,1,?) RETURNING id",
                    params![name, node.sort, kind, node.id, smart_rule, created_at],
                    |row| row.get(0),
                )?;
                (id, true)
            }
        };
        if owned {
            tx.execute("DELETE FROM memberships WHERE playlist_id=?", [id])?;
        }
        imported.insert(node.id.as_str(), (id, owned, *kind));
        match kind {
            PlaylistKind::Playlist => report.playlists += 1,
            PlaylistKind::Folder => report.folders += 1,
            PlaylistKind::Smart => report.smart_lists += 1,
            PlaylistKind::History => report.histories += 1,
        }
    }

    for playlist in &playlists {
        let node = &playlist.node;
        let (id, owned, _) = imported[node.id.as_str()];
        if !owned {
            continue;
        }
        let parent = node
            .parent
            .as_deref()
            .and_then(|parent| imported.get(parent))
            .or_else(|| {
                node.id
                    .starts_with("history:")
                    .then(|| &imported["history"])
            });
        tx.execute(
            "UPDATE playlists SET parent_id=? WHERE id=?",
            params![parent.map(|entry| entry.0), id],
        )?;
    }

    let mut insert = tx.prepare(
        "INSERT INTO memberships(playlist_id,track_id,sort,added_at)
         VALUES (?,?,?,?) ON CONFLICT DO NOTHING",
    )?;
    for member in members {
        let Some(&(id, true, kind)) = imported.get(member.group_id.as_str()) else {
            continue;
        };
        let Some(&track) = tracks.get(&member.content_id) else {
            continue;
        };
        let count = insert.execute(params![
            id,
            track,
            member.sort,
            timestamp(member.date.as_deref())
        ])?;
        if kind == PlaylistKind::History {
            report.history_entries += count;
        } else {
            report.memberships += count;
        }
    }
    Ok(())
}

fn available_name(
    tx: &Transaction<'_>,
    playlist: &PlaylistImport,
    names: &HashMap<&str, &str>,
    id: Option<i64>,
) -> Result<String> {
    let node = &playlist.node;
    let mut exists =
        tx.prepare("SELECT EXISTS(SELECT 1 FROM playlists WHERE name=? AND id IS NOT ?)")?;
    if !exists.query_row(params![node.name, id], |row| row.get::<_, bool>(0))? {
        return Ok(node.name.clone());
    }
    let parent = node
        .parent
        .as_deref()
        .and_then(|parent| names.get(parent).copied())
        .unwrap_or(if node.id.starts_with("history:") {
            "History"
        } else {
            "Rekordbox"
        });
    let base = format!("{} ({parent})", node.name);
    let mut name = base.clone();
    for suffix in 2.. {
        if !exists.query_row(params![name, id], |row| row.get::<_, bool>(0))? {
            break;
        }
        name = format!("{base} {suffix}");
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Store;

    fn sample_snapshot(include_techno: bool, present: bool) -> Snapshot {
        let mut playlists = vec![PlaylistImport {
            node: TreeRow {
                id: "folder-1".into(),
                name: "Club".into(),
                parent: None,
                sort: 1,
            },
            kind: PlaylistKind::Folder,
            smart_rule: None,
            created_at: None,
        }];
        if include_techno {
            playlists.push(PlaylistImport {
                node: TreeRow {
                    id: "pl-1".into(),
                    name: "Techno".into(),
                    parent: Some("folder-1".into()),
                    sort: 2,
                },
                kind: PlaylistKind::Playlist,
                smart_rule: None,
                created_at: None,
            });
        }
        Snapshot {
            tracks: vec![
                TrackImport {
                    row: TrackRow {
                        content: ContentRow {
                            id: "rb-1".into(),
                            path: "C:/music/a.m4a".into(),
                            title: Some("Track A".into()),
                            artist: Some("Artist A".into()),
                            bpm: Some(12800),
                            key: Some("8A".into()),
                            comment: None,
                            analysis: None,
                            track_no: None,
                            file_size: Some(1000),
                            bit_rate: Some(256),
                            length: Some(200),
                        },
                        rating: Some(255),
                        color: None,
                        genre: Some("Techno".into()),
                        album: None,
                        label: None,
                        remixer: None,
                        year: Some(2025),
                        stock_date: None,
                        date_created: None,
                        play_count: Some(3),
                    },
                    analysis: anlz::Raw::default(),
                    present,
                },
                TrackImport {
                    row: TrackRow {
                        content: ContentRow {
                            id: "rb-empty".into(),
                            path: "".into(),
                            title: Some("Ghost".into()),
                            artist: None,
                            bpm: None,
                            key: None,
                            comment: None,
                            analysis: None,
                            track_no: None,
                            file_size: None,
                            bit_rate: None,
                            length: None,
                        },
                        rating: None,
                        color: None,
                        genre: None,
                        album: None,
                        label: None,
                        remixer: None,
                        year: None,
                        stock_date: None,
                        date_created: None,
                        play_count: None,
                    },
                    analysis: anlz::Raw::default(),
                    present: false,
                },
            ],
            cues: Vec::new(),
            organize: Some(Organize {
                tags: vec![TreeRow {
                    id: "tag-cat".into(),
                    name: "Vibe".into(),
                    parent: None,
                    sort: 1,
                }],
                tag_links: vec![MemberRow {
                    group_id: "tag-cat".into(),
                    content_id: "rb-1".into(),
                    sort: 1,
                    date: None,
                }],
                playlists,
                members: Vec::new(),
            }),
        }
    }

    #[test]
    fn import_preserves_headroom_playlists_user_tags_and_updates_missing() {
        let mut store = Store::open(Path::new(":memory:")).unwrap();
        let curated_parent: i64 = store
            .conn
            .query_row(
                "INSERT INTO playlists(name,kind,is_manual) VALUES ('My Crates','folder',1) RETURNING id",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let curated_id: i64 = store
            .conn
            .query_row(
                "INSERT INTO playlists(name,parent_id,kind,is_manual) VALUES ('Techno',?,'playlist',1) RETURNING id",
                [curated_parent],
                |r| r.get(0),
            )
            .unwrap();

        let mut report = ImportReport::default();
        {
            let tx = store.conn.transaction().unwrap();
            sample_snapshot(true, true).write(&tx, None, &mut report).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(report.tracks_added, 1);
        assert!(report.issues.iter().any(|i| i.contains("empty path")));

        let parent_after: Option<i64> = store
            .conn
            .query_row(
                "SELECT parent_id FROM playlists WHERE id=?",
                [curated_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(parent_after, Some(curated_parent));

        let tag_cat_id: i64 = store
            .conn
            .query_row("SELECT id FROM tags WHERE source_id='tag-cat'", [], |r| r.get(0))
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO tags(parent_id,name,sort,source,source_id)
                 VALUES (?,'Custom',1,'user-edit','u1')",
                [tag_cat_id],
            )
            .unwrap();

        let mut report2 = ImportReport::default();
        {
            let tx = store.conn.transaction().unwrap();
            sample_snapshot(false, false).write(&tx, None, &mut report2).unwrap();
            tx.commit().unwrap();
        }
        assert_eq!(report2.tracks_matched, 1);

        let (parent_after_drop, source_id_after_drop): (Option<i64>, Option<String>) = store
            .conn
            .query_row(
                "SELECT parent_id, source_id FROM playlists WHERE id=?",
                [curated_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(parent_after_drop, Some(curated_parent));
        assert_eq!(source_id_after_drop, None);

        let user_tag_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM tags WHERE source='user-edit'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(user_tag_count, 1);

        let missing: i64 = store
            .conn
            .query_row("SELECT missing FROM tracks LIMIT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(missing, 1);

        let ops_count: i64 = store
            .conn
            .query_row("SELECT COUNT(*) FROM ops", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ops_count, 0);
    }

    #[test]
    #[ignore]
    fn real_rekordbox_import_idempotent_and_readable() {
        let dir = std::env::temp_dir().join(format!(
            "headroom-rb-verify-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        unsafe {
            std::env::set_var("DJ_DATA_DIR", &dir);
        }
        let backend = Backend::open().unwrap();
        let first = backend.import_rekordbox().unwrap();
        assert!(first.tracks_added > 100);
        assert!(first.beats > 1000);
        assert!(first.curves > 100);

        let state = backend.state().unwrap();
        assert!(!state.tracks.is_empty());
        let model = backend.suggestion_model().unwrap();
        assert!(model.tracks.iter().any(|t| t.bpm.is_some() && t.key.is_some()));
        let waves = backend.overview_waveforms(64).unwrap();
        assert!(!waves.is_empty());
        let sample_id = *waves.keys().next().unwrap();
        let analysis = backend.analysis(sample_id).unwrap();
        assert!(!analysis.beats.is_empty());

        let second = backend.import_rekordbox().unwrap();
        assert_eq!(second.tracks_added, 0);
        assert_eq!(second.tracks_matched, first.tracks_added);
        assert_eq!(backend.ops_stats().unwrap().total, 0);

        println!(
            "REAL IMPORT OK: tracks={} playlists={} folders={} smart={} histories={} tags={} cues={} beats={} sections={} curves={} overview_waves={} issues={}",
            first.tracks_added,
            first.playlists,
            first.folders,
            first.smart_lists,
            first.histories,
            first.tags,
            first.cues,
            first.beats,
            first.sections,
            first.curves,
            waves.len(),
            first.issues.len(),
        );
        drop(backend);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
