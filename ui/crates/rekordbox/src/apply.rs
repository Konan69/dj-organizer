use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Nullable, Text};
use dj_core::action::Outcome;
use dj_store::Store;
use rbox::masterdb::NewDjmdContent;
use rbox::{MasterDb, PlaylistType};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use crate::{audio_path, master_db, open_read_only, path_key};

/// One thing rekordbox still needs, folded from the ops log like `api/src/ops.ts:plan`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Step {
    CreatePlaylist { playlist: String },
    DeletePlaylist { playlist: String },
    RenamePlaylist { playlist: String, #[serde(rename = "toPlaylist")] to_playlist: String },
    Add { playlist: String, path: String, label: Option<String> },
    Remove { playlist: String, path: String, label: Option<String> },
    DeleteFile { path: String, label: Option<String> },
    EditMetadata { hash: String, label: Option<String> },
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Planned {
    #[serde(flatten)]
    step: Step,
    satisfied: bool,
    op_ids: Vec<i64>,
}

struct OpRow {
    id: i64,
    kind: String,
    playlist: Option<String>,
    to_playlist: Option<String>,
    track_hash: Option<String>,
    track_path: Option<String>,
    track_label: Option<String>,
    applied: bool,
}

/// What master.db holds right now: playlist names and member paths per playlist.
struct Observed {
    names: Vec<String>,
    members: HashMap<String, HashSet<String>>,
}

impl Observed {
    fn read(db: &MasterDb) -> Result<Self> {
        let mut names = Vec::new();
        let mut members: HashMap<String, HashSet<String>> = HashMap::new();
        for row in playlist_members(db)? {
            if !names.contains(&row.name) {
                names.push(row.name.clone());
            }
            if let Some(path) = row.path {
                members.entry(row.name).or_default().insert(path_key(&path));
            }
        }
        Ok(Self { names, members })
    }

    fn find(&self, name: &str) -> Option<&str> {
        self.names.iter().find(|n| *n == name)
            .or_else(|| self.names.iter().find(|n| n.eq_ignore_ascii_case(name)))
            .map(String::as_str)
    }

    fn contains(&self, playlist: &str, path: &str) -> bool {
        self.find(playlist).and_then(|name| self.members.get(name))
            .is_some_and(|paths| paths.contains(&path_key(path)))
    }

    fn referenced(&self, path: &str) -> bool {
        let key = path_key(path);
        self.members.values().any(|paths| paths.contains(&key))
    }
}

#[derive(QueryableByName)]
struct MemberRow {
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Nullable<Text>)]
    path: Option<String>,
}

fn playlist_members(db: &MasterDb) -> Result<Vec<MemberRow>> {
    Ok(diesel::sql_query(
        "SELECT p.Name AS name, c.FolderPath AS path FROM djmdPlaylist p
         LEFT JOIN djmdSongPlaylist s ON s.PlaylistID = p.ID
         LEFT JOIN djmdContent c ON c.ID = s.ContentID
         WHERE p.Name IS NOT NULL AND p.Attribute = 0 ORDER BY p.Seq, p.ID",
    )
    .load(&mut db.pool.get()?)?)
}

fn plan_steps(store: &Store, observed: &Observed) -> Result<Vec<Planned>> {
    let mut stmt = store.conn.prepare(
        "SELECT id,kind,playlist,to_playlist,track_hash,track_path,track_label,
                COALESCE(applied_rekordbox,0)
         FROM ops WHERE undone=0 ORDER BY at ASC, id ASC",
    )?;
    let ops = stmt.query_map([], |row| Ok(OpRow {
        id: row.get(0)?, kind: row.get(1)?, playlist: row.get(2)?, to_playlist: row.get(3)?,
        track_hash: row.get(4)?, track_path: row.get(5)?, track_label: row.get(6)?,
        applied: row.get::<_, i64>(7)? != 0,
    }))?.collect::<rusqlite::Result<Vec<_>>>()?;

    let mut label_query = store.conn.prepare(
        "SELECT COALESCE(o.title,t.title), COALESCE(o.artist,t.artist), t.filename
         FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash
         WHERE t.content_hash=? ORDER BY t.missing,t.id LIMIT 1",
    )?;
    let mut label = |op: &OpRow| -> Result<Option<String>> {
        let Some(hash) = &op.track_hash else { return Ok(op.track_label.clone()) };
        let row = label_query.query_row([hash], |row| Ok((
            row.get::<_, Option<String>>(0)?, row.get::<_, Option<String>>(1)?, row.get::<_, String>(2)?,
        ))).optional()?;
        Ok(match row {
            Some((title, artist, filename)) => {
                let text = [artist, title].into_iter().flatten().collect::<Vec<_>>().join(" - ");
                Some(if text.is_empty() { filename } else { text })
            }
            None => op.track_label.clone(),
        })
    };

    // Last write per (playlist, track) wins; a key keeps the position of its first op.
    let mut membership: Vec<(&OpRow, Vec<i64>)> = Vec::new();
    let mut deletions: Vec<(&OpRow, Vec<i64>)> = Vec::new();
    let mut slots: HashMap<String, usize> = HashMap::new();
    let mut playlist_ops = Vec::new();
    for op in &ops {
        let track = op.track_hash.clone().or_else(|| op.track_path.as_deref().map(path_key));
        let (list, key) = match op.kind.as_str() {
            "add_to" | "remove_from" => (&mut membership,
                format!("m\0{}\0{}", op.playlist.as_deref().unwrap_or(""), track.unwrap_or_default())),
            "delete_track" => (&mut deletions, format!("d\0{}", track.unwrap_or_else(|| op.id.to_string()))),
            _ => {
                playlist_ops.push(op);
                continue;
            }
        };
        match slots.get(&key) {
            Some(&index) => {
                list[index].0 = op;
                list[index].1.push(op.id);
            }
            None => {
                slots.insert(key, list.len());
                list.push((op, vec![op.id]));
            }
        }
    }

    let mut steps = Vec::new();
    for op in playlist_ops {
        let playlist = op.playlist.clone().unwrap_or_default();
        let exists = observed.find(&playlist).is_some();
        let (step, satisfied) = match op.kind.as_str() {
            "edit_metadata" => match &op.track_hash {
                Some(hash) => (Step::EditMetadata { hash: hash.clone(), label: label(op)? }, op.applied),
                None => continue,
            },
            "create_playlist" => (Step::CreatePlaylist { playlist }, exists),
            "delete_playlist" => (Step::DeletePlaylist { playlist }, !exists),
            "rename_playlist" => {
                let to_playlist = op.to_playlist.clone().unwrap_or_default();
                let satisfied = !exists && observed.find(&to_playlist).is_some();
                (Step::RenamePlaylist { playlist, to_playlist }, satisfied)
            }
            _ => continue,
        };
        steps.push(Planned { step, satisfied, op_ids: vec![op.id] });
    }
    for (op, op_ids) in membership {
        let playlist = op.playlist.clone().unwrap_or_default();
        let path = op.track_path.clone().unwrap_or_default();
        let present = !path.is_empty() && observed.contains(&playlist, &path);
        let label = label(op)?;
        let (step, satisfied) = if op.kind == "add_to" {
            (Step::Add { playlist, path, label }, present)
        } else {
            (Step::Remove { playlist, path, label }, !present)
        };
        steps.push(Planned { step, satisfied, op_ids });
    }
    for (op, op_ids) in deletions {
        let path = op.track_path.clone().unwrap_or_default();
        let satisfied = !observed.referenced(&path);
        steps.push(Planned { step: Step::DeleteFile { path, label: label(op)? }, satisfied, op_ids });
    }
    Ok(steps)
}

pub(crate) fn plan(store: &Store) -> Outcome {
    let db = open_read_only(&master_db()?)?;
    let steps = plan_steps(store, &Observed::read(&db)?)?;
    let satisfied = steps.iter().filter(|step| step.satisfied).count();
    Ok(json!({
        "store": "rekordbox",
        "observedAt": now(),
        "stale": false,
        "pending": steps.len() - satisfied,
        "satisfied": satisfied,
        "actions": steps,
    }))
}

/// Any app that reads the rekordbox library can hold master.db-shm open. While it does,
/// SQLite on the Windows share fails with a bare "disk I/O error", so refuse up front.
fn holders() -> Result<Vec<&'static str>> {
    let out = Command::new("tasklist.exe").output().context("run tasklist.exe")?;
    let text = String::from_utf8_lossy(&out.stdout).to_lowercase();
    Ok(["rekordbox", "dj.studio"].into_iter().filter(|name| text.contains(name)).collect())
}

fn backup(db_path: &Path) -> Result<PathBuf> {
    let root = dj_core::paths::data_dir().join("backups");
    let dir = root.join(format!("rekordbox-{}", now()));
    std::fs::create_dir_all(&dir)?;
    let source = db_path.parent().context("master.db has no parent directory")?;
    for name in ["master.db", "master.db-wal", "master.db-shm", "masterPlaylists6.xml"] {
        let file = source.join(name);
        if file.exists() {
            std::fs::copy(&file, dir.join(name)).with_context(|| format!("back up {}", file.display()))?;
        }
    }
    let mut old: Vec<_> = std::fs::read_dir(&root)?.filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.file_name().is_some_and(|n| n.to_string_lossy().starts_with("rekordbox-")))
        .collect();
    old.sort();
    for stale in old.iter().rev().skip(5) {
        let _ = std::fs::remove_dir_all(stale);
    }
    Ok(dir)
}

/// rekordbox stores `C:/Users/...`; the store keeps native or legacy WSL paths.
fn rb_path(path: &str) -> String {
    dj_core::paths::wsl_to_windows(path).replace('\\', "/")
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

fn content_ids(db: &MasterDb, path: &str) -> Result<Vec<String>> {
    Ok(diesel::sql_query("SELECT ID AS id FROM djmdContent WHERE lower(FolderPath) = lower(?1)")
        .bind::<Text, _>(rb_path(path))
        .load::<Id>(&mut db.pool.get()?)?
        .into_iter().map(|row| row.id).collect())
}

fn exec(db: &MasterDb, sql: &str, binds: &[&str]) -> Result<usize> {
    let mut conn = db.pool.get()?;
    Ok(match binds {
        [a] => diesel::sql_query(sql).bind::<Text, _>(*a).execute(&mut conn)?,
        [a, b] => diesel::sql_query(sql).bind::<Text, _>(*a).bind::<Text, _>(*b).execute(&mut conn)?,
        _ => bail!("exec takes one or two binds"),
    })
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

fn count(db: &MasterDb, sql: &str) -> Result<i64> {
    Ok(diesel::sql_query(sql).get_result::<Count>(&mut db.pool.get()?)?.n)
}

/// Title, artist and length the store already scanned off the file, keyed by `path_key`.
fn store_tags(store: &Store) -> Result<HashMap<String, (Option<String>, Option<String>, Option<f64>)>> {
    let mut stmt = store.conn.prepare(
        "SELECT t.path, COALESCE(o.title,t.title), COALESCE(o.artist,t.artist), t.duration
         FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash",
    )?;
    let rows = stmt.query_map([], |row| Ok((
        path_key(&row.get::<_, String>(0)?), (row.get(1)?, row.get(2)?, row.get(3)?),
    )))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `{path: comment}` DJ notes written to rekordbox's Comment field where it is still empty.
fn comments() -> Result<HashMap<String, String>> {
    let file = dj_core::paths::data_dir().join("rekordbox-comments.json");
    if !file.exists() {
        return Ok(HashMap::new());
    }
    let raw: HashMap<String, String> = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    Ok(raw.into_iter().map(|(path, comment)| (path_key(&path), comment)).collect())
}

#[cfg(windows)]
fn recycle(path: &Path) -> Result<()> {
    let quoted = path.display().to_string().replace('\'', "''");
    let script = format!("Add-Type -AssemblyName Microsoft.VisualBasic; \
        [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile('{quoted}', 'OnlyErrorDialogs', 'SendToRecycleBin')");
    let out = Command::new("powershell.exe").args(["-NoProfile", "-Command", &script]).output()?;
    if !out.status.success() || path.exists() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

#[cfg(not(windows))]
fn recycle(_: &Path) -> Result<()> {
    bail!("the Recycle Bin is only reachable from the Windows build")
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Report {
    playlists_created: Vec<String>,
    playlists_renamed: Vec<String>,
    playlists_deleted: Vec<String>,
    content_created: usize,
    content_reused: usize,
    links_added: usize,
    links_removed: usize,
    content_dropped: usize,
    recycled: usize,
    edited: usize,
    failed: Vec<serde_json::Value>,
}

impl Report {
    fn fail(&mut self, step: &Step, error: String) {
        self.failed.push(json!({"step": step, "error": error}));
    }
}

pub(crate) fn apply(store: &mut Store) -> Outcome {
    let held = holders()?;
    if !held.is_empty() {
        bail!("These hold the rekordbox database: {}. Close them, then apply again.", held.join(", "));
    }
    let db_path = master_db()?;
    let probe = open_read_only(&db_path).and_then(|db| count(&db, "SELECT COUNT(*) AS n FROM djmdContent"));
    let before = probe.with_context(|| format!("cannot open {}; close any DJ app", db_path.display()))?;

    let observed = Observed::read(&open_read_only(&db_path)?)?;
    let todo: Vec<_> = plan_steps(store, &observed)?.into_iter().filter(|step| !step.satisfied).collect();

    store.conn.execute("DELETE FROM pending_deletes WHERE track_id IN (SELECT id FROM tracks WHERE missing=1)", [])?;
    let trash: Vec<(i64, String)> = store.conn
        .prepare("SELECT t.id, t.path FROM pending_deletes p JOIN tracks t ON t.id=p.track_id WHERE t.missing=0")?
        .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter().filter(|(_, path)| audio_path(path).exists()).collect();
    if todo.is_empty() && trash.is_empty() {
        return Ok(json!({"ok": true, "nothingToDo": true, "contentRows": before}));
    }

    let backup = backup(&db_path)?;
    let db = MasterDb::new(&db_path)?;
    let usn_before = db.get_local_usn()?;
    let mut report = Report::default();
    let mut done_ops: Vec<i64> = Vec::new();

    let mut playlists: HashMap<String, String> = db.get_playlists()?.into_iter()
        .filter(|row| row.attribute == PlaylistType::List)
        .map(|row| (row.name, row.id)).collect();
    // Playlist ops first, in log order, so a rename lands before adds that name the new playlist.
    for planned in &todo {
        let result = match &planned.step {
            Step::CreatePlaylist { playlist } if !playlists.contains_key(playlist) => {
                db.create_playlist(playlist.clone(), None, None, None, None).map(|row| {
                    playlists.insert(playlist.clone(), row.id);
                    report.playlists_created.push(playlist.clone());
                })
            }
            Step::RenamePlaylist { playlist, to_playlist } => match playlists.remove(playlist) {
                Some(id) => db.rename_playlist(&id, to_playlist.clone()).map(|_| {
                    playlists.insert(to_playlist.clone(), id);
                    report.playlists_renamed.push(format!("{playlist} -> {to_playlist}"));
                }),
                None => Ok(()),
            },
            Step::DeletePlaylist { playlist } => match playlists.remove(playlist) {
                Some(id) => db.delete_playlist(&id).map(|_| report.playlists_deleted.push(playlist.clone())),
                None => Ok(()),
            },
            Step::CreatePlaylist { .. } => Ok(()),
            _ => continue,
        };
        match result {
            Ok(()) => done_ops.extend(&planned.op_ids),
            Err(error) => report.fail(&planned.step, error.to_string()),
        }
    }

    let tags = store_tags(store)?;
    let comments = comments()?;
    let mut touched = BTreeSet::new();
    for planned in &todo {
        let Step::Add { playlist, path, .. } = &planned.step else { continue };
        touched.insert(playlist.clone());
        let result = (|| -> Result<()> {
            let file = audio_path(path);
            if !file.is_file() {
                bail!("file missing on disk");
            }
            let playlist_id = match playlists.get(playlist) {
                Some(id) => id.clone(),
                None => {
                    let id = db.create_playlist(playlist.clone(), None, None, None, None)?.id;
                    report.playlists_created.push(playlist.clone());
                    playlists.insert(playlist.clone(), id.clone());
                    id
                }
            };
            let content_id = match content_ids(&db, path)?.into_iter().next() {
                Some(id) => {
                    report.content_reused += 1;
                    id
                }
                None => {
                    let (title, artist, duration) = tags.get(&path_key(path)).cloned().unwrap_or_default();
                    let title = title.unwrap_or_else(|| {
                        file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
                    });
                    let mut item = NewDjmdContent::new(file.to_string_lossy()).title(title);
                    if let Some(seconds) = duration {
                        item = item.length(seconds.round() as i32);
                    }
                    if let Some(name) = artist.filter(|name| !name.is_empty()) {
                        let artist = match db.get_artist_by_name(&name)? {
                            Some(artist) => artist,
                            None => db.create_artist(name)?,
                        };
                        item = item.artist_id(artist.id);
                    }
                    let id = db.add_content(item)?.id;
                    exec(&db, "UPDATE djmdContent SET FolderPath = ?1 WHERE ID = ?2", &[&rb_path(path), &id])?;
                    report.content_created += 1;
                    id
                }
            };
            if let Some(comment) = comments.get(&path_key(path)) {
                exec(&db, "UPDATE djmdContent SET Commnt = ?1 WHERE ID = ?2 AND (Commnt IS NULL OR Commnt = '')",
                    &[comment, &content_id])?;
            }
            let linked = diesel::sql_query(
                "SELECT COUNT(*) AS n FROM djmdSongPlaylist WHERE PlaylistID = ?1 AND ContentID = ?2",
            ).bind::<Text, _>(&playlist_id).bind::<Text, _>(&content_id)
                .get_result::<Count>(&mut db.pool.get()?)?.n;
            if linked == 0 {
                db.create_playlist_song(&playlist_id, &content_id, None)?;
                report.links_added += 1;
            }
            Ok(())
        })();
        match result {
            Ok(()) => done_ops.extend(&planned.op_ids),
            Err(error) => report.fail(&planned.step, format!("{error:#}")),
        }
    }

    // Deleted tracks leave rekordbox entirely: their playlist links and the collection row.
    let mut drop_paths: Vec<String> = trash.iter().map(|(_, path)| path.clone()).collect();
    for planned in &todo {
        if let Step::DeleteFile { path, .. } = &planned.step {
            drop_paths.push(path.clone());
            done_ops.extend(&planned.op_ids);
        }
    }
    for path in &drop_paths {
        for id in content_ids(&db, path)? {
            exec(&db, "DELETE FROM djmdSongPlaylist WHERE ContentID = ?1", &[&id])?;
            report.content_dropped += exec(&db, "DELETE FROM djmdContent WHERE ID = ?1", &[&id])?;
        }
    }

    for planned in &todo {
        let Step::Remove { playlist, path, .. } = &planned.step else { continue };
        touched.insert(playlist.clone());
        let result = (|| -> Result<()> {
            let Some(playlist_id) = playlists.get(playlist) else { return Ok(()) };
            let rows = diesel::sql_query(
                "SELECT sp.ID AS id FROM djmdSongPlaylist sp JOIN djmdContent c ON c.ID = sp.ContentID
                 WHERE sp.PlaylistID = ?1 AND lower(c.FolderPath) = lower(?2)",
            ).bind::<Text, _>(playlist_id).bind::<Text, _>(rb_path(path)).load::<Id>(&mut db.pool.get()?)?;
            for row in rows {
                report.links_removed += db.delete_playlist_song(&row.id)?;
            }
            Ok(())
        })();
        match result {
            Ok(()) => done_ops.extend(&planned.op_ids),
            Err(error) => report.fail(&planned.step, format!("{error:#}")),
        }
    }

    for (track_id, path) in &trash {
        match recycle(&audio_path(path)) {
            Ok(()) => {
                store.conn.execute("UPDATE tracks SET missing=1 WHERE id=?", [track_id])?;
                store.conn.execute("DELETE FROM pending_deletes WHERE track_id=?", [track_id])?;
                report.recycled += 1;
            }
            Err(error) => report.failed.push(json!({"step": {"action": "recycle", "path": path}, "error": error.to_string()})),
        }
    }

    for planned in &todo {
        let Step::EditMetadata { hash, .. } = &planned.step else { continue };
        let result = (|| -> Result<()> {
            let row: Option<(String, Option<String>, Option<String>)> = store.conn.query_row(
                "SELECT t.path, o.title, o.artist FROM tracks t JOIN track_overrides o ON o.track_hash=t.content_hash
                 WHERE t.content_hash=? AND t.missing=0", [hash], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            ).optional()?;
            let Some((path, title, artist)) = row else { bail!("no current override for this track") };
            let Some(id) = content_ids(&db, &path)?.into_iter().next() else { bail!("track not in rekordbox yet") };
            if let Some(title) = title {
                let mut content = db.get_content_by_id(&id)?.context("content row vanished")?;
                content.title = Some(title);
                db.update_content(&content)?;
            }
            if let Some(artist) = artist {
                db.update_content_artist(&id, &artist)?;
            }
            report.edited += 1;
            Ok(())
        })();
        match result {
            Ok(()) => done_ops.extend(&planned.op_ids),
            Err(error) => report.fail(&planned.step, format!("{error:#}")),
        }
    }
    drop(db);

    let at = now();
    let mut mark = store.conn.prepare("UPDATE ops SET applied_rekordbox=? WHERE id=?")?;
    for id in &done_ops {
        mark.execute(params![at, id])?;
    }

    let verify = open_read_only(&db_path)?;
    let after = count(&verify, "SELECT COUNT(*) AS n FROM djmdContent")?;
    let duplicates = count(&verify, "SELECT COUNT(*) AS n FROM (SELECT lower(FolderPath) FROM djmdContent
        GROUP BY lower(FolderPath) HAVING COUNT(*) > 1)")?;
    let bad_paths = count(&verify, "SELECT COUNT(*) AS n FROM djmdContent WHERE FolderPath LIKE '/mnt/%'")?;
    let observed = Observed::read(&verify)?;
    let playlist_counts: serde_json::Map<_, _> = touched.into_iter()
        .map(|name| {
            let n = observed.find(&name).and_then(|n| observed.members.get(n)).map_or(0, HashSet::len);
            (name, json!(n))
        }).collect();
    let ok = report.failed.is_empty() && duplicates == 0 && bad_paths == 0;
    Ok(json!({
        "ok": ok,
        "backup": backup,
        "contentRows": {"before": before, "after": after},
        "duplicatePaths": duplicates,
        "badMntPaths": bad_paths,
        "usn": {"before": usn_before, "after": verify.get_local_usn()?},
        "playlistCounts": playlist_counts,
        "opsMarkedApplied": done_ops.len(),
        "report": report,
    }))
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}
