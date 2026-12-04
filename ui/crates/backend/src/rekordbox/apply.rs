use crate::Backend;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::store::Store;
use anyhow::{Context, Result, bail};
use diesel::prelude::*;
use diesel::sql_types::{BigInt, Text};
use rbox::masterdb::NewDjmdContent;
use rbox::{MasterDb, PlaylistType};
use rusqlite::{OptionalExtension, params};

use crate::rekordbox::model::{Applied, ApplyReport, PerCount, PlanStep, StoreName};
use crate::rekordbox::stores::{observe_rekordbox, steps};
use crate::rekordbox::{audio_path, dump::read, master_db, now, path_key, rb_path};

fn backup(db_path: &Path) -> Result<PathBuf> {
    let root = crate::paths::data_dir().join("backups");
    let dir = root.join(format!("rekordbox-{}", now()));
    std::fs::create_dir_all(&dir)?;
    let source = db_path
        .parent()
        .context("master.db has no parent directory")?;
    for name in [
        "master.db",
        "master.db-wal",
        "master.db-shm",
        "masterPlaylists6.xml",
    ] {
        let file = source.join(name);
        if file.exists() {
            std::fs::copy(&file, dir.join(name))
                .with_context(|| format!("back up {}", file.display()))?;
        }
    }
    let mut old: Vec<_> = std::fs::read_dir(&root)?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| {
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("rekordbox-"))
        })
        .collect();
    old.sort();
    for stale in old.iter().rev().skip(5) {
        let _ = std::fs::remove_dir_all(stale);
    }
    Ok(dir)
}

#[derive(QueryableByName)]
struct Id {
    #[diesel(sql_type = Text)]
    id: String,
}

fn content_ids(db: &MasterDb, path: &str) -> Result<Vec<String>> {
    Ok(
        diesel::sql_query("SELECT ID AS id FROM djmdContent WHERE lower(FolderPath) = lower(?1)")
            .bind::<Text, _>(rb_path(path))
            .load::<Id>(&mut db.pool.get()?)?
            .into_iter()
            .map(|row| row.id)
            .collect(),
    )
}

fn exec(db: &MasterDb, sql: &str, binds: &[&str]) -> Result<usize> {
    let mut conn = db.pool.get()?;
    Ok(match binds {
        [a] => diesel::sql_query(sql)
            .bind::<Text, _>(*a)
            .execute(&mut conn)?,
        [a, b] => diesel::sql_query(sql)
            .bind::<Text, _>(*a)
            .bind::<Text, _>(*b)
            .execute(&mut conn)?,
        _ => bail!("exec takes one or two binds"),
    })
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

fn count(db: &MasterDb, sql: &str) -> Result<i64> {
    Ok(diesel::sql_query(sql)
        .get_result::<Count>(&mut db.pool.get()?)?
        .n)
}
fn store_tags(
    store: &Store,
) -> Result<HashMap<String, (Option<String>, Option<String>, Option<f64>)>> {
    let mut stmt = store.conn.prepare(
        "SELECT t.path, COALESCE(o.title,t.title), COALESCE(o.artist,t.artist), t.duration
         FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok((
            path_key(&row.get::<_, String>(0)?),
            (row.get(1)?, row.get(2)?, row.get(3)?),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
fn comments() -> Result<HashMap<String, String>> {
    let file = crate::paths::data_dir().join("rekordbox-comments.json");
    if !file.exists() {
        return Ok(HashMap::new());
    }
    let raw: HashMap<String, String> = serde_json::from_str(&std::fs::read_to_string(file)?)?;
    Ok(raw
        .into_iter()
        .map(|(path, comment)| (path_key(&path), comment))
        .collect())
}

#[cfg(windows)]
fn recycle(path: &Path) -> Result<()> {
    Ok(trash::delete(path)?)
}

#[cfg(not(windows))]
fn recycle(_: &Path) -> Result<()> {
    bail!("the Recycle Bin is only reachable from the Windows build")
}

fn fail(report: &mut ApplyReport, step: &PlanStep, error: impl std::fmt::Display) {
    report.failed.push(format!("{step:?}: {error:#}"));
}

impl Backend {
    pub fn apply(&self) -> Result<Applied> {
        let store = self.store.lock().unwrap();
        let tasks = Command::new("tasklist.exe")
            .output()
            .context("run tasklist.exe")?;
        let tasks = String::from_utf8_lossy(&tasks.stdout).to_lowercase();
        let held: Vec<_> = ["rekordbox", "dj.studio"]
            .into_iter()
            .filter(|name| tasks.contains(name))
            .collect();
        if !held.is_empty() {
            bail!(
                "These hold the rekordbox database: {}. Close them, then apply again.",
                held.join(", ")
            );
        }
        let db_path = master_db()?;
        let open_error = || format!("cannot open {}; close any DJ app", db_path.display());
        let read_db = self.rekordbox_master().with_context(open_error)?;
        let before =
            count(&read_db, "SELECT COUNT(*) AS n FROM djmdContent").with_context(open_error)?;

        let observed = observe_rekordbox(read(&read_db));
        let todo: Vec<_> = steps(&store, StoreName::Rekordbox, &observed)?
            .into_iter()
            .filter(|step| !step.satisfied)
            .collect();

        store.conn.execute(
            "DELETE FROM pending_deletes WHERE track_id IN (SELECT id FROM tracks WHERE missing=1)",
            [],
        )?;
        let trash: Vec<(i64, String)> = store.conn
            .prepare("SELECT t.id, t.path FROM pending_deletes p JOIN tracks t ON t.id=p.track_id WHERE t.missing=0")?
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter().filter(|(_, path)| audio_path(path).exists()).collect();
        if todo.is_empty() && trash.is_empty() {
            return Ok(Applied {
                ok: true,
                nothing_to_do: true,
                backup: None,
                content_rows: PerCount {
                    before,
                    after: before,
                },
                duplicate_paths: 0,
                bad_mnt_paths: 0,
                playlist_counts: Vec::new(),
                ops_marked_applied: 0,
                report: ApplyReport::default(),
            });
        }

        let backup = backup(&db_path)?;
        let db = MasterDb::new(&db_path)?;
        let mut report = ApplyReport::default();
        let mut done_ops: Vec<i64> = Vec::new();

        let mut playlists: HashMap<String, String> = db
            .get_playlists()?
            .into_iter()
            .filter(|row| row.attribute == PlaylistType::List)
            .map(|row| (row.name, row.id))
            .collect();
        for planned in &todo {
            let result = match &planned.step {
                PlanStep::CreatePlaylist { playlist } if !playlists.contains_key(playlist) => db
                    .create_playlist(playlist.clone(), None, None, None, None)
                    .map(|row| {
                        playlists.insert(playlist.clone(), row.id);
                        report.playlists_created.push(playlist.clone());
                    }),
                PlanStep::RenamePlaylist {
                    playlist,
                    to_playlist,
                } => match playlists.remove(playlist) {
                    Some(id) => db.rename_playlist(&id, to_playlist.clone()).map(|_| {
                        playlists.insert(to_playlist.clone(), id);
                        report
                            .playlists_renamed
                            .push(format!("{playlist} -> {to_playlist}"));
                    }),
                    None => Ok(()),
                },
                PlanStep::DeletePlaylist { playlist } => match playlists.remove(playlist) {
                    Some(id) => db
                        .delete_playlist(&id)
                        .map(|_| report.playlists_deleted.push(playlist.clone())),
                    None => Ok(()),
                },
                PlanStep::CreatePlaylist { .. } => Ok(()),
                _ => continue,
            };
            match result {
                Ok(()) => done_ops.extend(&planned.op_ids),
                Err(error) => fail(&mut report, &planned.step, error),
            }
        }

        let tags = store_tags(&store)?;
        let comments = comments()?;
        let mut touched = BTreeSet::new();
        for planned in &todo {
            let PlanStep::Add { playlist, path, .. } = &planned.step else {
                continue;
            };
            touched.insert(playlist.clone());
            let result = (|| -> Result<()> {
                let file = audio_path(path);
                if !file.is_file() {
                    bail!("file missing on disk");
                }
                let playlist_id = match playlists.get(playlist) {
                    Some(id) => id.clone(),
                    None => {
                        let id = db
                            .create_playlist(playlist.clone(), None, None, None, None)?
                            .id;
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
                        let (title, artist, duration) =
                            tags.get(&path_key(path)).cloned().unwrap_or_default();
                        let title = title.unwrap_or_else(|| {
                            file.file_stem()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_default()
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
                        exec(
                            &db,
                            "UPDATE djmdContent SET FolderPath = ?1 WHERE ID = ?2",
                            &[&rb_path(path), &id],
                        )?;
                        report.content_created += 1;
                        id
                    }
                };
                if let Some(comment) = comments.get(&path_key(path)) {
                    exec(
                        &db,
                        "UPDATE djmdContent SET Commnt = ?1 WHERE ID = ?2 AND (Commnt IS NULL OR Commnt = '')",
                        &[comment, &content_id],
                    )?;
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
                Err(error) => fail(&mut report, &planned.step, error),
            }
        }
        let mut drop_paths: Vec<String> = trash.iter().map(|(_, path)| path.clone()).collect();
        for planned in &todo {
            if let PlanStep::DeleteFile { path, .. } = &planned.step {
                drop_paths.push(path.clone());
                done_ops.extend(&planned.op_ids);
            }
        }
        for path in &drop_paths {
            for id in content_ids(&db, path)? {
                exec(
                    &db,
                    "DELETE FROM djmdSongPlaylist WHERE ContentID = ?1",
                    &[&id],
                )?;
                report.content_dropped +=
                    exec(&db, "DELETE FROM djmdContent WHERE ID = ?1", &[&id])?;
            }
        }

        for planned in &todo {
            let PlanStep::Remove { playlist, path, .. } = &planned.step else {
                continue;
            };
            touched.insert(playlist.clone());
            let result = (|| -> Result<()> {
                let Some(playlist_id) = playlists.get(playlist) else {
                    return Ok(());
                };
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
                Err(error) => fail(&mut report, &planned.step, error),
            }
        }

        for (track_id, path) in &trash {
            match recycle(&audio_path(path)) {
                Ok(()) => {
                    store
                        .conn
                        .execute("UPDATE tracks SET missing=1 WHERE id=?", [track_id])?;
                    store
                        .conn
                        .execute("DELETE FROM pending_deletes WHERE track_id=?", [track_id])?;
                    report.recycled += 1;
                }
                Err(error) => report.failed.push(format!("recycle {path}: {error:#}")),
            }
        }

        for planned in &todo {
            let PlanStep::EditMetadata { hash, .. } = &planned.step else {
                continue;
            };
            let result = (|| -> Result<()> {
                let row: Option<(String, Option<String>, Option<String>)> = store.conn.query_row(
                    "SELECT t.path, o.title, o.artist FROM tracks t JOIN track_overrides o ON o.track_hash=t.content_hash
                     WHERE t.content_hash=? AND t.missing=0", [hash], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                ).optional()?;
                let Some((path, title, artist)) = row else {
                    bail!("no current override for this track")
                };
                let Some(id) = content_ids(&db, &path)?.into_iter().next() else {
                    bail!("track not in rekordbox yet")
                };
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
                Err(error) => fail(&mut report, &planned.step, error),
            }
        }
        drop(db);

        let at = now();
        let mut mark = store
            .conn
            .prepare("UPDATE ops SET applied_rekordbox=? WHERE id=?")?;
        for id in &done_ops {
            mark.execute(params![at, id])?;
        }

        let after = count(&read_db, "SELECT COUNT(*) AS n FROM djmdContent")?;
        let duplicates = count(
            &read_db,
            "SELECT COUNT(*) AS n FROM (SELECT lower(FolderPath) FROM djmdContent
            GROUP BY lower(FolderPath) HAVING COUNT(*) > 1)",
        )?;
        let bad_paths = count(
            &read_db,
            "SELECT COUNT(*) AS n FROM djmdContent WHERE FolderPath LIKE '/mnt/%'",
        )?;
        let observed = observe_rekordbox(read(&read_db));
        let playlist_counts = touched
            .into_iter()
            .map(|name| {
                let n = observed.lookup(&name).len();
                (name, n)
            })
            .collect();
        let ok = report.failed.is_empty() && duplicates == 0 && bad_paths == 0;
        Ok(Applied {
            ok,
            nothing_to_do: false,
            backup: Some(backup),
            content_rows: PerCount { before, after },
            duplicate_paths: duplicates,
            bad_mnt_paths: bad_paths,
            playlist_counts,
            ops_marked_applied: done_ops.len(),
            report,
        })
    }
}
