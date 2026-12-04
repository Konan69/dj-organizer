use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Component, Path};

use anyhow::{Context, Result, ensure};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use dj_core::action::Outcome;
use dj_core::model::{Analysis, Cue, Phrase, RbTrack};
use dj_store::Store;
use rbox::anlz::{Mood, WaveformColumn};
use rbox::{Anlz, MasterDb};
use serde_json::{Value, json};

use crate::{audio_path, master_db, open_read_only, path_key};

pub fn catalog(master_db_path: Option<&Path>) -> Result<Vec<RbTrack>> {
    let path = match master_db_path {
        Some(path) => path.to_owned(),
        None => master_db()?,
    };
    Ok(catalog_rows(&open_read_only(&path)?)?
        .into_iter()
        .map(|row| row.track)
        .collect())
}

pub(crate) struct CatalogRow {
    pub track: RbTrack,
    analysis_path: Option<String>,
    track_no: Option<i64>,
    file_size: Option<i64>,
    bit_rate: Option<i64>,
    length: Option<i64>,
}

pub(crate) fn catalog_rows(db: &MasterDb) -> Result<Vec<CatalogRow>> {
    #[derive(QueryableByName)]
    struct Row {
        #[diesel(sql_type = Text)]
        content_id: String,
        #[diesel(sql_type = Text)]
        path: String,
        #[diesel(sql_type = Nullable<Text>)]
        title: Option<String>,
        #[diesel(sql_type = Nullable<Text>)]
        artist: Option<String>,
        #[diesel(sql_type = Nullable<BigInt>)]
        bpm: Option<i64>,
        #[diesel(sql_type = Nullable<Text>)]
        key_name: Option<String>,
        #[diesel(sql_type = Nullable<BigInt>)]
        rating: Option<i64>,
        #[diesel(sql_type = Nullable<Text>)]
        color: Option<String>,
        #[diesel(sql_type = Nullable<Text>)]
        comment: Option<String>,
        #[diesel(sql_type = BigInt)]
        cue_count: i64,
        #[diesel(sql_type = BigInt)]
        hot_cue_count: i64,
        #[diesel(sql_type = BigInt)]
        analysed: i64,
        #[diesel(sql_type = Text)]
        playlists: String,
        #[diesel(sql_type = Nullable<Text>)]
        analysis_path: Option<String>,
        #[diesel(sql_type = Nullable<BigInt>)]
        track_no: Option<i64>,
        #[diesel(sql_type = Nullable<BigInt>)]
        file_size: Option<i64>,
        #[diesel(sql_type = Nullable<BigInt>)]
        bit_rate: Option<i64>,
        #[diesel(sql_type = Nullable<BigInt>)]
        length: Option<i64>,
    }
    let rows = diesel::sql_query(
        "WITH cues AS (
            SELECT ContentID, COUNT(*) AS cue_count,
                   SUM(CASE WHEN Kind BETWEEN 1 AND 3 OR Kind BETWEEN 5 AND 17 THEN 1 ELSE 0 END)
                     AS hot_cue_count
            FROM djmdCue GROUP BY ContentID
         ), memberships AS (
            SELECT s.ContentID, json_group_array(DISTINCT p.Name) AS playlists
            FROM djmdSongPlaylist s JOIN djmdPlaylist p ON p.ID = s.PlaylistID
            WHERE p.Name IS NOT NULL GROUP BY s.ContentID
         )
         SELECT c.ID AS content_id, COALESCE(c.FolderPath, '') AS path,
                c.Title AS title, a.Name AS artist, c.BPM AS bpm, k.ScaleName AS key_name,
                c.Rating AS rating, col.ColorCode AS color, NULLIF(c.Commnt, '') AS comment,
                COALESCE(q.cue_count, 0) AS cue_count, COALESCE(q.hot_cue_count, 0) AS hot_cue_count,
                COALESCE(c.Analysed, 0) AS analysed, COALESCE(m.playlists, '[]') AS playlists,
                NULLIF(c.AnalysisDataPath, '') AS analysis_path, c.TrackNo AS track_no,
                c.FileSize AS file_size, c.BitRate AS bit_rate, c.Length AS length
         FROM djmdContent c
         LEFT JOIN djmdArtist a ON a.ID = c.ArtistID
         LEFT JOIN djmdKey k ON k.ID = c.KeyID
         LEFT JOIN djmdColor col ON col.ID = c.ColorID
         LEFT JOIN cues q ON q.ContentID = c.ID
         LEFT JOIN memberships m ON m.ContentID = c.ID
         ORDER BY c.ID",
    )
    .load::<Row>(&mut db.pool.get()?)?;

    rows.into_iter()
        .map(|row| {
            let mut playlists: Vec<String> = serde_json::from_str(&row.playlists)?;
            playlists.sort();
            let bpm = row.bpm.map(|bpm| if bpm > 1000 { bpm as f64 / 100.0 } else { bpm as f64 });
            Ok(CatalogRow {
                track: RbTrack {
                    content_id: row.content_id,
                    path: row.path,
                    title: row.title,
                    artist: row.artist,
                    bpm: bpm.filter(|bpm| (20.0..=300.0).contains(bpm)),
                    key: row.key_name,
                    rating: row.rating,
                    color: row.color,
                    comment: row.comment,
                    cue_count: row.cue_count,
                    hot_cue_count: row.hot_cue_count,
                    analysed: row.analysed != 0,
                    playlists,
                },
                analysis_path: row.analysis_path,
                track_no: row.track_no,
                file_size: row.file_size,
                bit_rate: row.bit_rate,
                length: row.length,
            })
        })
        .collect()
}

#[derive(QueryableByName)]
struct NativeCue {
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

impl NativeCue {
    fn cue(&self) -> Cue {
        let hot_cue = match self.kind {
            1..=3 => Some(self.kind as u8),
            5..=17 => Some((self.kind - 1) as u8),
            _ => None,
        };
        let label = self.comment.as_deref().map(str::trim).filter(|text| !text.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| match hot_cue {
                Some(slot) => format!("Hot cue {}", char::from(b'A' + slot - 1)),
                None => "Memory cue".into(),
            });
        Cue { seconds: self.start.max(0) as f64 / 1000.0, label: Some(label), hot_cue }
    }

    fn json(&self) -> Value {
        let cue = self.cue();
        let end = self.end as f64 / 1000.0;
        json!({
            "id": self.id, "time": cue.seconds, "endTime": (end > cue.seconds).then_some(end),
            "kind": if cue.hot_cue.is_some() { "hot" } else { "memory" },
            "index": cue.hot_cue, "rawKind": self.kind, "label": cue.label,
            "comment": self.comment.as_deref().map(str::trim).filter(|text| !text.is_empty()),
        })
    }
}

fn cues(db: &MasterDb, id: Option<&str>) -> Result<Vec<NativeCue>> {
    Ok(diesel::sql_query(
        "SELECT ID AS id, ContentID AS content_id, COALESCE(InMsec, 0) AS start,
                COALESCE(OutMsec, -1) AS end, COALESCE(Kind, 0) AS kind, Comment AS comment
         FROM djmdCue WHERE (?1 IS NULL OR ContentID = ?1) ORDER BY MAX(0, InMsec), ID",
    )
    .bind::<Nullable<Text>, _>(id)
    .load(&mut db.pool.get()?)?)
}

pub fn analysis(path: &str) -> Result<Analysis> {
    let db = open_read_only(&master_db()?)?;
    let key = path_key(path);
    let Some(row) = catalog_rows(&db)?.into_iter().find(|row| path_key(&row.track.path) == key)
    else {
        return Ok(Analysis::default());
    };
    let mut result = Analysis {
        bpm: row.track.bpm,
        key: row.track.key,
        cues: cues(&db, Some(&row.track.content_id))?.iter().map(NativeCue::cue).collect(),
        ..Default::default()
    };
    let Some(location) = row.analysis_path else {
        return Ok(result);
    };
    let location = location.replace('\\', "/");
    let relative = Path::new(location.trim_start_matches('/'));
    ensure!(
        relative.starts_with("PIONEER/USBANLZ")
            && relative.components().all(|part| matches!(part, Component::Normal(_))),
        "invalid Rekordbox analysis path: {location}"
    );
    let file = db.share_directory().context("Rekordbox share directory unavailable")?.join(relative);
    if !file.with_extension("DAT").try_exists()? {
        return Ok(result);
    }
    let mut dat = Anlz::load(file.with_extension("DAT"))?;
    if let Some(grid) = dat.get_beat_grid()? {
        result.beats = grid.beats.iter().map(|beat| f64::from(beat.time) / 1000.0).collect();
        result.downbeats = grid.beats.iter().map(|beat| beat.beat_number == 1).collect();
    }
    if file.with_extension("EXT").try_exists()? {
        let mut ext = Anlz::load(file.with_extension("EXT"))?;
        if let Some(structure) = ext.get_song_structure()? {
            result.phrases = structure.phrases.iter().filter_map(|phrase| {
                let index = usize::from(phrase.beat.checked_sub(1)?);
                Some(Phrase {
                    start: *result.beats.get(index)?,
                    kind: phrase_label(structure.mood, phrase),
                })
            }).collect();
        }
        if let Some(detail) = ext.get_waveform_detail()? {
            result.waveform = waveform(&detail.data);
        }
    }
    if result.waveform.is_empty() && let Some(preview) = dat.get_waveform_preview()? {
        result.waveform = waveform(&preview.data);
    }
    Ok(result)
}

fn waveform(data: &[WaveformColumn]) -> Vec<f32> {
    let columns = data.len().min(1000);
    (0..columns)
        .map(|index| {
            let start = index * data.len() / columns;
            let end = (index + 1) * data.len() / columns;
            f32::from(data[start..end].iter().map(WaveformColumn::height).max().unwrap_or(0)) / 31.0
        })
        .collect()
}

fn phrase_label(mood: Mood, phrase: &rbox::anlz::Phrase) -> String {
    let variation = if phrase.k1 == 1 { 1 } else { 2 };
    match (mood, phrase.kind) {
        (Mood::High, 1) => return format!("Intro {variation}"),
        (Mood::High, 2) => match (phrase.k2, phrase.k3) {
            (0, 0) => "Up 1",
            (0, 1) => "Up 2",
            (1, 0) => "Up 3",
            _ => "Up",
        },
        (Mood::High, 3) => "Down",
        (Mood::High, 5) => return format!("Chorus {}", 3 - variation),
        (Mood::High, 6) => return format!("Outro {variation}"),
        (_, 1) => "Intro",
        (Mood::Mid, 2..=7) => return format!("Verse {}", phrase.kind - 1),
        (Mood::Low, 2..=4) => "Verse 1",
        (Mood::Low, 5..=7) => "Verse 2",
        (Mood::Mid | Mood::Low, 8) => "Bridge",
        (Mood::Mid | Mood::Low, 9) => "Chorus",
        (Mood::Mid | Mood::Low, 10) => "Outro",
        _ => "Unclassified phrase",
    }.into()
}

pub(crate) fn status(store: &Store) -> Outcome {
    let mut hash_by_path = HashMap::new();
    let mut fs_paths = Vec::new();
    let mut fs_groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut stmt = store.conn.prepare("SELECT path, content_hash, folder, COALESCE(missing, 0) FROM tracks")?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if let Some(hash) = row.get::<_, Option<String>>(1)? {
            hash_by_path.insert(path_key(&path), hash);
        }
        if row.get::<_, i64>(3)? == 0 {
            let folder = row.get::<_, Option<String>>(2)?.filter(|s| !s.is_empty() && s != ".")
                .unwrap_or_else(|| "(root)".into());
            fs_groups.entry(folder).or_default().push(path.clone());
            fs_paths.push(path);
        }
    }
    let key = |path: &str| {
        let path = path_key(path);
        hash_by_path.get(&path).cloned().unwrap_or_else(|| format!("p:{path}"))
    };
    let fs: HashSet<_> = fs_paths.iter().map(|path| key(path)).collect();
    let db = master_db().and_then(|path| open_read_only(&path)).and_then(|db| {
        ensure!(!rbox::is_rekordbox_running(), "Close Rekordbox to read its library");
        dump(&db)
    });
    let (dump, rb_groups, rb_paths, reason) = match db {
        Ok((dump, groups, paths)) => (dump, groups, paths, None),
        Err(error) => (Value::Null, BTreeMap::new(), Vec::new(), Some(error.to_string())),
    };
    let in_library = |path: &str| path_key(path).starts_with("c:/users/kixey/music/tracks/");
    let rb: HashSet<_> = rb_paths.iter().filter(|path| in_library(path)).map(|path| key(path)).collect();
    let dangling: Vec<_> = rb_paths.iter().filter(|path| !audio_path(path).is_file()).collect();
    let names: BTreeSet<_> = fs_groups.keys().chain(rb_groups.keys()).filter(|name| *name != "(root)").collect();
    let groups: Vec<_> = names.into_iter().map(|name| {
        let f = group_count(&fs_groups, name);
        let r = group_count(&rb_groups, name);
        json!({"name":name, "fs":f, "rekordbox":r, "agree":f == r,
            "caseMismatch": (!fs_groups.contains_key(name) || !rb_groups.contains_key(name)) && (f > 0 || r > 0)})
    }).collect();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_millis() as u64;
    Ok(json!({
        "comparison": {
            "totals": {"fs":fs.len(), "rekordbox":rb.len()},
            "missing": {"notInRekordbox":fs.difference(&rb).count(), "rekordboxNotOnDisk":rb.difference(&fs).count()},
            "dangling": {"rekordbox":dangling.iter().filter(|path| in_library(path)).count()},
            "available": {"fs":true, "rekordbox":reason.is_none(), "rekordboxReason":reason},
            "groups":groups,
        },
        "observations": {
            "fs":{"store":"fs", "available":true, "observedAt":now, "paths":fs_paths, "groups":fs_groups, "dangling":[]},
            "rekordbox":{"store":"rekordbox", "available":reason.is_none(), "reason":reason, "observedAt":now,
                "paths":rb_paths, "groups":rb_groups, "dangling":dangling,
                "tracks":dump["tracks"], "playlists":dump["playlistRecords"]},
        },
        "dump":dump,
    }))
}

fn group_count(groups: &BTreeMap<String, Vec<String>>, name: &str) -> usize {
    groups.get(name).or_else(|| groups.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, paths)| paths))
        .map_or(0, Vec::len)
}

type Groups = BTreeMap<String, Vec<String>>;

fn dump(db: &MasterDb) -> Result<(Value, Groups, Vec<String>)> {
    let mut cues_by_track: HashMap<String, Vec<Value>> = HashMap::new();
    for cue in cues(db, None)? {
        cues_by_track.entry(cue.content_id.clone()).or_default().push(cue.json());
    }
    let catalog = catalog_rows(db)?;
    let paths: BTreeMap<_, _> = catalog.iter().map(|row| (&row.track.content_id, &row.track.path)).collect();
    let playlists = db.get_playlists()?;
    let names: HashMap<_, _> = playlists.iter().map(|row| (&row.id, &row.name)).collect();
    let mut groups: Groups = BTreeMap::new();
    let mut records = Vec::new();
    let mut folders = BTreeMap::new();
    for row in &playlists {
        let mut members = Vec::new();
        let mut songs = db.get_playlist_songs(&row.id)?;
        songs.sort_by(|a, b| (a.track_no, &a.id).cmp(&(b.track_no, &b.id)));
        for song in songs {
            if let Some(path) = paths.get(&song.content_id) {
                groups.entry(row.name.clone()).or_default().push((*path).clone());
                members.push(json!({"sourceId":song.id, "trackSourceId":song.content_id, "position":song.track_no}));
            }
        }
        folders.insert(&row.name, names.get(&row.parent_id));
        records.push(json!({"sourceId":row.id, "name":row.name, "parentSourceId":row.parent_id,
            "sort":row.seq, "members":members}));
    }
    let tracks: Vec<_> = catalog.iter().map(|row| {
        let track = &row.track;
        json!({"sourceId":track.content_id, "path":track.path, "title":track.title, "artist":track.artist,
            "bpm":track.bpm, "key":track.key, "comment":track.comment, "analysisDataPath":row.analysis_path,
            "cues":cues_by_track.remove(&track.content_id).unwrap_or_default(), "trackNo":row.track_no,
            "fileSize":row.file_size, "bitRate":row.bit_rate, "length":row.length})
    }).collect();
    let content: Vec<_> = catalog.iter().map(|row| &row.track.path).collect();
    let unique: BTreeMap<_, _> = content.iter().filter(|path| !path.is_empty()).map(|path| (path_key(path), (*path).clone())).collect();
    let dump = json!({"running":false, "playlists":groups, "content":content, "tracks":tracks,
        "playlistRecords":records, "meta":{"contentRows":catalog.len(), "playlistRows":playlists.len(), "folders":folders}});
    Ok((dump, groups, unique.into_values().collect()))
}
