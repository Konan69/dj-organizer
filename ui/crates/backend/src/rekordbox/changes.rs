use crate::Backend;
use std::collections::{HashMap, HashSet};

use anyhow::Result;

use crate::rekordbox::model::{
    ChangeList, ChangeSummary, ChangedTrack, DeletedFile, Modified, PlaylistChanges, PlaylistCount,
    Renamed, StoreName,
};
use crate::rekordbox::{library_relative, now, path_key};

impl Backend {
    pub fn changes(&self) -> Result<ChangeList> {
        let observed = self.observe(StoreName::Rekordbox);
        self.changes_with_observation(&observed)
    }

    pub(crate) fn changes_with_observation(
        &self,
        observed: &crate::rekordbox::stores::Observation,
    ) -> Result<ChangeList> {
        let store = self.store.lock().unwrap();
        let baseline = &observed.groups;
        let mut known: HashMap<String, ChangedTrack> = HashMap::new();
        {
            let mut stmt = store
                .conn
                .prepare("SELECT id,path,filename,title,artist FROM tracks")?;
            let rows = stmt.query_map([], |row| {
                Ok(ChangedTrack {
                    id: Some(row.get(0)?),
                    path: row.get(1)?,
                    filename: row.get(2)?,
                    title: row.get(3)?,
                    artist: row.get(4)?,
                })
            })?;
            for track in rows {
                let track = track?;
                known.insert(path_key(&track.path), track);
            }
        }
        let reference = |path: &str| {
            known
                .get(&path_key(path))
                .cloned()
                .unwrap_or_else(|| ChangedTrack {
                    id: None,
                    path: path.to_owned(),
                    filename: path.rsplit(['/', '\\']).next().unwrap_or(path).to_owned(),
                    title: None,
                    artist: None,
                })
        };

        let mut staged: Vec<(String, Vec<String>)> = Vec::new();
        {
            let mut lists = store
                .conn
                .prepare("SELECT id,name FROM playlists WHERE kind='playlist' ORDER BY sort,name")?;
            let mut members = store.conn.prepare(
                "SELECT t.path FROM memberships m JOIN tracks t ON t.id=m.track_id
                 WHERE m.playlist_id=? AND t.missing=0 ORDER BY m.sort",
            )?;
            let rows: Vec<(i64, String)> = lists
                .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<_>>()?;
            for (id, name) in rows {
                let paths = members
                    .query_map([id], |row| row.get(0))?
                    .collect::<rusqlite::Result<Vec<String>>>()?;
                staged.push((name, paths));
            }
        }
        let staged_names: HashSet<&str> = staged.iter().map(|(n, _)| n.as_str()).collect();
        let diff = |from: &[String], to: &[String]| -> Vec<ChangedTrack> {
            let keys: HashSet<_> = to.iter().map(|p| path_key(p)).collect();
            from.iter()
                .filter(|p| !keys.contains(&path_key(p)))
                .map(|p| reference(p))
                .collect()
        };

        let mut changes = PlaylistChanges::default();
        for (name, paths) in &staged {
            let Some(base) = baseline.get(name) else {
                changes.created.push(PlaylistCount {
                    name: name.clone(),
                    tracks: paths.len(),
                });
                continue;
            };
            let added = diff(paths, base);
            let removed = diff(base, paths);
            if !added.is_empty() || !removed.is_empty() {
                changes.modified.push(Modified {
                    name: name.clone(),
                    added,
                    removed,
                    baseline: base.len(),
                    staged: paths.len(),
                });
            }
        }
        for (name, paths) in baseline {
            if !staged_names.contains(name.as_str()) {
                changes.deleted.push(PlaylistCount {
                    name: name.clone(),
                    tracks: paths.len(),
                });
            }
        }

        let created_locally: HashSet<String> = store
            .conn
            .prepare("SELECT playlist FROM ops WHERE undone=0 AND kind='create_playlist' AND playlist IS NOT NULL")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let renames: Vec<(String, String)> = store
            .conn
            .prepare(
                "SELECT playlist,to_playlist FROM ops
                 WHERE undone=0 AND kind='rename_playlist' AND playlist IS NOT NULL AND to_playlist IS NOT NULL
                 ORDER BY at DESC,id DESC",
            )?
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (from, to) in renames {
            let Some(new_index) = changes.created.iter().position(|p| p.name == to) else {
                continue;
            };
            let new_paths = &staged
                .iter()
                .find(|(n, _)| *n == to)
                .expect("created playlists are staged")
                .1;
            let Some(old_index) = changes.deleted.iter().position(|p| p.name == from) else {
                if created_locally.contains(&from) && !staged_names.contains(from.as_str()) {
                    changes.renamed.push(Renamed {
                        from,
                        to,
                        tracks: new_paths.len(),
                        added: Vec::new(),
                        removed: Vec::new(),
                    });
                }
                continue;
            };
            let old_paths = &baseline[&from];
            changes.renamed.push(Renamed {
                added: diff(new_paths, old_paths),
                removed: diff(old_paths, new_paths),
                from,
                to,
                tracks: new_paths.len(),
            });
            changes.deleted.remove(old_index);
            changes.created.remove(new_index);
        }

        let deletes = store
            .conn
            .prepare(
                "SELECT t.id,t.path,t.filename,t.title,t.artist,t.folder,p.reason
                 FROM pending_deletes p JOIN tracks t ON t.id=p.track_id",
            )?
            .query_map([], |row| {
                Ok(DeletedFile {
                    id: row.get(0)?,
                    path: row.get(1)?,
                    filename: row.get(2)?,
                    title: row.get(3)?,
                    artist: row.get(4)?,
                    folder: row.get(5)?,
                    reason: row.get(6)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let summary = ChangeSummary {
            created: changes.created.len(),
            deleted: changes.deleted.len(),
            renamed: changes.renamed.len(),
            modified: changes.modified.len(),
            tracks_added: changes
                .modified
                .iter()
                .map(|m| m.added.len())
                .sum::<usize>()
                + changes.created.iter().map(|c| c.tracks).sum::<usize>()
                + changes.renamed.iter().map(|r| r.added.len()).sum::<usize>(),
            tracks_removed: changes
                .modified
                .iter()
                .map(|m| m.removed.len())
                .sum::<usize>()
                + changes
                    .renamed
                    .iter()
                    .map(|r| r.removed.len())
                    .sum::<usize>(),
            pending_deletes: deletes.len(),
            clean: changes.created.is_empty()
                && changes.deleted.is_empty()
                && changes.renamed.is_empty()
                && changes.modified.is_empty()
                && deletes.is_empty(),
        };
        Ok(ChangeList {
            playlists: changes,
            deletes,
            summary,
            baseline_reason: observed.reason.clone(),
        })
    }
}

impl Backend {
    pub fn changes_text(&self) -> Result<String> {
        let c = self.changes()?;
        let mut lines = vec![
            "# dj-organizer changeset".to_owned(),
            format!("# generated {}", crate::rekordbox::stores::iso(now())),
            String::new(),
        ];
        if c.summary.clean {
            lines.push("No changes. Staged state matches the rekordbox observation.".into());
            return Ok(lines.join("\n"));
        }
        for p in &c.playlists.created {
            lines.push(format!("NEW PLAYLIST  {}  ({} tracks)", p.name, p.tracks));
        }
        for p in &c.playlists.deleted {
            lines.push(format!(
                "DROP PLAYLIST {}  (was {} tracks)",
                p.name, p.tracks
            ));
        }
        for r in &c.playlists.renamed {
            if r.added.is_empty() && r.removed.is_empty() {
                lines.push(format!(
                    "RENAME  {} -> {}   ({} tracks, unchanged)",
                    r.from, r.to, r.tracks
                ));
                continue;
            }
            lines.push(format!(
                "RENAME  {} -> {}   ({} tracks, +{} -{})",
                r.from,
                r.to,
                r.tracks,
                r.added.len(),
                r.removed.len()
            ));
            lines.extend(
                r.added
                    .iter()
                    .map(|t| format!("  + {}", library_relative(&t.path))),
            );
            lines.extend(
                r.removed
                    .iter()
                    .map(|t| format!("  - {}", library_relative(&t.path))),
            );
        }
        if !c.playlists.created.is_empty()
            || !c.playlists.deleted.is_empty()
            || !c.playlists.renamed.is_empty()
        {
            lines.push(String::new());
        }
        for m in &c.playlists.modified {
            lines.push(format!("## {}   {} -> {}", m.name, m.baseline, m.staged));
            lines.extend(
                m.added
                    .iter()
                    .map(|t| format!("  + {}", library_relative(&t.path))),
            );
            lines.extend(
                m.removed
                    .iter()
                    .map(|t| format!("  - {}", library_relative(&t.path))),
            );
            lines.push(String::new());
        }
        if !c.deletes.is_empty() {
            lines.push(format!(
                "## delete by hand ({}) — this app moves nothing",
                c.deletes.len()
            ));
            for d in &c.deletes {
                let reason = d
                    .reason
                    .as_deref()
                    .filter(|r| !r.is_empty())
                    .map(|r| format!("   [{r}]"))
                    .unwrap_or_default();
                lines.push(format!("  x {}{reason}", library_relative(&d.path)));
            }
        }
        Ok(lines.join("\n"))
    }
}
