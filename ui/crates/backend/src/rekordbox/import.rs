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

struct Snapshot {
    tracks: Vec<TrackImport>,
    cues: Vec<CueRow>,
    tags: Vec<TreeRow>,
    tag_links: Vec<MemberRow>,
    playlists: Vec<PlaylistImport>,
    members: Vec<MemberRow>,
}

impl Backend {
    pub fn import_rekordbox(&self) -> Result<ImportReport> {
        dump::ensure_readable()?;
        let mut report = ImportReport::default();
        let snapshot = Snapshot::read(&self.rekordbox_master()?, &mut report)?;
        let root = library_dir().ok();
        let mut store = self.store.lock().unwrap();
        let tx = store.conn.transaction()?;
        snapshot.write(&tx, root.as_deref(), &mut report)?;
        tx.commit()?;
        Ok(report)
    }
}

impl Snapshot {
    fn read(db: &MasterDb, report: &mut ImportReport) -> Result<Self> {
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
        let cues = dump::cue_rows(db).context("read rekordbox cues")?;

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
        let mut issues = 0;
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
                    Err(error) => push_issue(report, &mut issues, || {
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
            tags,
            tag_links,
            playlists,
            members,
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
             DELETE FROM curves WHERE source='rekordbox';
             DELETE FROM tags WHERE source='rekordbox';",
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
            let added_at =
                timestamp(stock_date.as_deref()).or_else(|| timestamp(date_created.as_deref()));
            let key = path_key(&track.path);
            let id = if let Some(&id) = paths.get(&key) {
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
        import_tags(tx, self.tags, self.tag_links, &tracks, report)?;
        import_playlists(tx, self.playlists, self.members, &tracks, report)?;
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
            cue.comment,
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
    let mut ids = HashMap::<String, i64>::new();
    for tag in tags {
        let parent = tag.parent.as_ref().and_then(|id| ids.get(id));
        let id = tx.query_row(
            "INSERT INTO tags(parent_id,name,sort,source,source_id)
             VALUES (?,?,?,'rekordbox',?) RETURNING id",
            params![parent, tag.name, tag.sort, tag.id],
            |row| row.get(0),
        )?;
        ids.insert(tag.id, id);
    }
    report.tags = ids.len();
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
            tx.execute(
                "UPDATE playlists SET source_id=NULL,parent_id=NULL WHERE id=?",
                [id],
            )?;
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
        let id = imported[node.id.as_str()].0;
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
