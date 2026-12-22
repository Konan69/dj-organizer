use crate::Backend;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::store::Store;
use anyhow::Result;
use rusqlite::OptionalExtension;

use crate::rekordbox::model::{
    Comparison, Dump, Missing, PerStore, Plan, PlanAction, PlanStep, StoreGroup, StoreName,
};
use crate::rekordbox::{audio_path, library_prefix, library_relative, now, path_key};

pub(crate) type Groups = BTreeMap<String, Vec<String>>;

pub(crate) struct Observation {
    pub groups: Groups,
    pub paths: Vec<String>,
    pub dangling: Vec<String>,
    pub reason: Option<String>,
}

impl Observation {
    pub fn lookup(&self, name: &str) -> &[String] {
        self.groups
            .get(name)
            .or_else(|| {
                self.groups
                    .iter()
                    .find(|(key, _)| key.to_lowercase() == name.to_lowercase())
                    .map(|(_, paths)| paths)
            })
            .map_or(&[], Vec::as_slice)
    }
}

const AUDIO: [&str; 6] = ["m4a", "webm", "mp3", "wav", "aiff", "flac"];
const SKIP: [&str; 3] = ["_TRASH", "PioneerDJ", "rekordbox"];

pub(crate) fn observe_fs() -> Observation {
    let mut groups = Groups::new();
    let mut paths = Vec::new();
    if let Ok(root) = crate::paths::library_dir() {
        walk(&root, &root, &mut groups, &mut paths);
    }
    Observation {
        groups,
        paths,
        dangling: Vec::new(),
        reason: None,
    }
}

fn walk(root: &Path, dir: &Path, groups: &mut Groups, paths: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            if !SKIP.contains(&name.as_str()) && !name.starts_with('.') {
                walk(root, &path, groups, paths);
            }
            continue;
        }
        let audio = path
            .extension()
            .is_some_and(|ext| AUDIO.contains(&ext.to_string_lossy().to_lowercase().as_str()));
        if !audio {
            continue;
        }
        let folder = dir
            .strip_prefix(root)
            .ok()
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .filter(|rel| !rel.is_empty() && rel != ".")
            .unwrap_or_else(|| "(root)".into());
        let text = path.to_string_lossy().into_owned();
        groups.entry(folder).or_default().push(text.clone());
        paths.push(text);
    }
}

pub(crate) fn observe_rekordbox(dump: Result<Dump>) -> Observation {
    let dump = match dump {
        Ok(dump) => dump,
        Err(error) => {
            return Observation {
                groups: Groups::new(),
                paths: Vec::new(),
                dangling: Vec::new(),
                reason: Some(error.to_string()),
            };
        }
    };
    let by_id: HashMap<_, _> = dump
        .tracks
        .iter()
        .map(|t| (t.source_id.as_str(), t.path.as_str()))
        .collect();
    let mut groups = Groups::new();
    for playlist in &dump.playlist_records {
        for member in &playlist.members {
            if let Some(path) = by_id.get(member.track_source_id.as_str()) {
                groups
                    .entry(playlist.name.clone())
                    .or_default()
                    .push((*path).to_owned());
            }
        }
    }
    let mut seen = HashMap::new();
    let mut paths = Vec::new();
    for path in dump
        .tracks
        .iter()
        .map(|t| &t.path)
        .chain(groups.values().flatten())
    {
        match seen.get(&path_key(path)) {
            Some(&index) => paths[index] = path.clone(),
            None => {
                seen.insert(path_key(path), paths.len());
                paths.push(path.clone());
            }
        }
    }
    let dangling = paths
        .iter()
        .filter(|p| !audio_path(p).exists())
        .cloned()
        .collect();
    Observation {
        groups,
        paths,
        dangling,
        reason: None,
    }
}

impl Backend {
    pub fn stores(&self) -> Result<Comparison> {
        let fs = observe_fs();
        let rekordbox = self.observe(StoreName::Rekordbox);
        let store = self.store.lock().unwrap();
        let mut stmt = store
            .conn
            .prepare("SELECT path, content_hash FROM tracks")?;
        let hash_by_path: HashMap<String, String> = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?
            .filter_map(|row| row.ok())
            .filter_map(|(path, hash)| Some((path_key(&path), hash?)))
            .collect();
        let key = |path: &str| {
            let path = path_key(path);
            hash_by_path
                .get(&path)
                .cloned()
                .unwrap_or_else(|| format!("p:{path}"))
        };
        let prefix = library_prefix();
        let in_library = |path: &str| path_key(path).starts_with(&prefix);
        let fs_keys: HashSet<_> = fs.paths.iter().map(|p| key(p)).collect();
        let rb_keys: HashSet<_> = rekordbox
            .paths
            .iter()
            .filter(|p| in_library(p))
            .map(|p| key(p))
            .collect();
        let names: BTreeSet<_> = fs
            .groups
            .keys()
            .chain(rekordbox.groups.keys())
            .filter(|n| *n != "(root)")
            .collect();
        let groups = names
            .into_iter()
            .map(|name| {
                let f = fs.lookup(name).len();
                let r = rekordbox.lookup(name).len();
                let exact = fs.groups.contains_key(name) && rekordbox.groups.contains_key(name);
                StoreGroup {
                    name: name.clone(),
                    fs: f,
                    rekordbox: r,
                    agree: f == r,
                    case_mismatch: !exact && (f > 0 || r > 0),
                }
            })
            .collect();
        Ok(Comparison {
            totals: PerStore {
                fs: fs_keys.len(),
                rekordbox: rb_keys.len(),
            },
            available: PerStore {
                fs: true,
                rekordbox: rekordbox.reason.is_none(),
            },
            rekordbox_reason: rekordbox.reason,
            missing: Missing {
                not_in_rekordbox: fs_keys.difference(&rb_keys).count(),
                rekordbox_not_on_disk: rb_keys.difference(&fs_keys).count(),
            },
            dangling_rekordbox: rekordbox.dangling.iter().filter(|p| in_library(p)).count(),
            groups,
        })
    }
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

pub(crate) fn steps(
    store: &Store,
    which: StoreName,
    observed: &Observation,
) -> Result<Vec<PlanAction>> {
    let mut stmt = store.conn.prepare(
        "SELECT id,kind,playlist,to_playlist,track_hash,track_path,track_label,
                COALESCE(applied_rekordbox,0)
         FROM ops WHERE undone=0 ORDER BY at ASC, id ASC",
    )?;
    let mut ops = stmt
        .query_map([], |row| {
            Ok(OpRow {
                id: row.get(0)?,
                kind: row.get(1)?,
                playlist: row.get(2)?,
                to_playlist: row.get(3)?,
                track_hash: row.get(4)?,
                track_path: row.get(5)?,
                track_label: row.get(6)?,
                applied: row.get::<_, i64>(7)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut label_query = store.conn.prepare(
        "SELECT COALESCE(o.title,t.title), COALESCE(o.artist,t.artist), t.filename
         FROM tracks t LEFT JOIN track_overrides o ON o.track_hash=t.content_hash
         WHERE t.content_hash=? ORDER BY t.missing,t.id LIMIT 1",
    )?;
    let mut label = |op: &OpRow| -> Result<Option<String>> {
        let Some(hash) = &op.track_hash else {
            return Ok(op.track_label.clone());
        };
        let row = label_query
            .query_row([hash], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .optional()?;
        Ok(match row {
            Some((title, artist, filename)) => {
                let text = [artist, title]
                    .into_iter()
                    .flatten()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" - ");
                Some(if text.is_empty() { filename } else { text })
            }
            None => op.track_label.clone(),
        })
    };

    let mut renamed: HashMap<String, String> = HashMap::new();
    for op in ops.iter_mut().rev() {
        match (op.kind.as_str(), &mut op.playlist) {
            ("rename_playlist", Some(from)) => {
                if let Some(to) = &op.to_playlist {
                    let last = renamed.get(to).unwrap_or(to).clone();
                    renamed.insert(from.clone(), last);
                }
            }
            ("add_to" | "remove_from" | "create_playlist", Some(name)) => {
                if let Some(last) = renamed.get(name) {
                    *name = last.clone();
                }
            }
            _ => (),
        }
    }

    let mut membership: Vec<(&OpRow, Vec<i64>)> = Vec::new();
    let mut deletions: Vec<(&OpRow, Vec<i64>)> = Vec::new();
    let mut slots: HashMap<String, usize> = HashMap::new();
    let mut playlist_ops = Vec::new();
    for op in &ops {
        let track = op
            .track_hash
            .clone()
            .or_else(|| op.track_path.as_deref().map(path_key));
        let (list, key) = match op.kind.as_str() {
            "add_to" | "remove_from" => (
                &mut membership,
                format!(
                    "m\0{}\0{}",
                    op.playlist.as_deref().unwrap_or(""),
                    track.unwrap_or_default()
                ),
            ),
            "delete_track" => (
                &mut deletions,
                format!("d\0{}", track.unwrap_or_else(|| op.id.to_string())),
            ),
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

    let mut actions = Vec::new();
    for op in playlist_ops {
        let playlist = op.playlist.clone().unwrap_or_default();
        let exists = !observed.lookup(&playlist).is_empty()
            || observed
                .groups
                .keys()
                .any(|key| key.to_lowercase() == playlist.to_lowercase());
        let (step, satisfied) = match op.kind.as_str() {
            "edit_metadata" if which == StoreName::Fs => continue,
            "edit_metadata" => match &op.track_hash {
                Some(hash) => (
                    PlanStep::EditMetadata {
                        hash: hash.clone(),
                        label: label(op)?,
                    },
                    op.applied,
                ),
                None => continue,
            },
            "create_playlist" => (PlanStep::CreatePlaylist { playlist }, exists),
            "delete_playlist" => (PlanStep::DeletePlaylist { playlist }, !exists),
            "rename_playlist" => {
                let to_playlist = op.to_playlist.clone().unwrap_or_default();
                let satisfied = !exists
                    && observed
                        .groups
                        .keys()
                        .any(|k| k.to_lowercase() == to_playlist.to_lowercase());
                (
                    PlanStep::RenamePlaylist {
                        playlist,
                        to_playlist,
                    },
                    satisfied,
                )
            }
            _ => continue,
        };
        actions.push(PlanAction {
            step,
            satisfied,
            op_ids: vec![op.id],
        });
    }
    for (op, op_ids) in membership {
        let playlist = op.playlist.clone().unwrap_or_default();
        let path = op.track_path.clone().unwrap_or_default();
        let key = path_key(&path);
        let present = !path.is_empty()
            && observed
                .lookup(&playlist)
                .iter()
                .any(|p| path_key(p) == key);
        let label = label(op)?;
        let (step, satisfied) = if op.kind == "add_to" {
            (
                PlanStep::Add {
                    playlist,
                    path,
                    label,
                },
                present,
            )
        } else {
            (
                PlanStep::Remove {
                    playlist,
                    path,
                    label,
                },
                !present,
            )
        };
        actions.push(PlanAction {
            step,
            satisfied,
            op_ids,
        });
    }
    for (op, op_ids) in deletions {
        let path = op.track_path.clone().unwrap_or_default();
        let key = path_key(&path);
        let referenced = observed
            .groups
            .values()
            .flatten()
            .any(|p| path_key(p) == key);
        actions.push(PlanAction {
            step: PlanStep::DeleteFile {
                path,
                label: label(op)?,
            },
            satisfied: !referenced,
            op_ids,
        });
    }
    Ok(actions)
}

impl Backend {
    pub(crate) fn observe(&self, which: StoreName) -> Observation {
        match which {
            StoreName::Fs => observe_fs(),
            StoreName::Rekordbox => observe_rekordbox(self.rekordbox_dump()),
        }
    }

    pub fn plan(&self, which: StoreName) -> Result<Plan> {
        let observed = self.observe(which);
        self.plan_with_observation(which, &observed)
    }

    pub(crate) fn plan_with_observation(
        &self,
        which: StoreName,
        observed: &Observation,
    ) -> Result<Plan> {
        let store = self.store.lock().unwrap();
        let observed_at = observed.reason.is_none().then(now);
        let actions = steps(&store, which, observed)?;
        let satisfied = actions.iter().filter(|a| a.satisfied).count();
        Ok(Plan {
            store: which,
            observed_at,
            stale: observed_at.is_none(),
            pending: actions.len() - satisfied,
            satisfied,
            actions,
        })
    }
}

impl Backend {
    pub fn plan_text(&self, which: StoreName) -> Result<String> {
        let plan = self.plan(which)?;
        let name = match which {
            StoreName::Rekordbox => "rekordbox",
            StoreName::Fs => "fs",
        };
        let mut lines = vec![
            format!("# dj-organizer — replay plan for {name}"),
            format!("# generated {}", iso(now())),
            match plan.observed_at {
                Some(at) => format!("# against observation from {}", iso(at)),
                None => "# NO OBSERVATION of this store yet — run a refresh first".into(),
            },
            format!(
                "# {} pending, {} already satisfied",
                plan.pending, plan.satisfied
            ),
            String::new(),
        ];
        let todo: Vec<_> = plan.actions.iter().filter(|a| !a.satisfied).collect();
        if todo.is_empty() {
            lines.push("Nothing to apply.".into());
            return Ok(lines.join("\n"));
        }
        let mut order: Vec<&str> = Vec::new();
        let mut by_playlist: HashMap<&str, Vec<&PlanStep>> = HashMap::new();
        for action in todo {
            let key = match &action.step {
                PlanStep::CreatePlaylist { playlist }
                | PlanStep::DeletePlaylist { playlist }
                | PlanStep::RenamePlaylist { playlist, .. }
                | PlanStep::Add { playlist, .. }
                | PlanStep::Remove { playlist, .. } => playlist.as_str(),
                PlanStep::DeleteFile { .. } | PlanStep::EditMetadata { .. } => "(files)",
            };
            if !by_playlist.contains_key(key) {
                order.push(key);
            }
            by_playlist.entry(key).or_default().push(&action.step);
        }
        for name in order {
            lines.push(format!("## {name}"));
            for step in &by_playlist[name] {
                let line = match step {
                    PlanStep::CreatePlaylist { playlist } => format!("  NEW PLAYLIST   {playlist}"),
                    PlanStep::DeletePlaylist { playlist } => format!("  DROP PLAYLIST  {playlist}"),
                    PlanStep::RenamePlaylist {
                        playlist,
                        to_playlist,
                    } => format!("  RENAME         {playlist} -> {to_playlist}"),
                    PlanStep::DeleteFile { path, label } => {
                        format!(
                            "  x {}  {}",
                            label.as_deref().unwrap_or(""),
                            library_relative(path)
                        )
                    }
                    PlanStep::EditMetadata { label, .. } => {
                        format!("  ~ {}  (edit metadata)", label.as_deref().unwrap_or(""))
                    }
                    PlanStep::Add { path, label, .. } => {
                        format!(
                            "  + {}  {}",
                            label.as_deref().unwrap_or(""),
                            library_relative(path)
                        )
                    }
                    PlanStep::Remove { path, label, .. } => {
                        format!(
                            "  - {}  {}",
                            label.as_deref().unwrap_or(""),
                            library_relative(path)
                        )
                    }
                };
                lines.push(line.trim_end().to_owned());
            }
            lines.push(String::new());
        }
        Ok(lines.join("\n"))
    }
}

pub(crate) fn iso(seconds: u64) -> String {
    chrono::DateTime::from_timestamp(seconds as i64, 0)
        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
        .unwrap_or_default()
}
