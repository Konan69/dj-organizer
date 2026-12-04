//! Set preparation and rule-based track suggestions for the native app.

mod exports;
mod sets;
mod suggestions;

use anyhow::{Result, anyhow};
use dj_core::action::{Outcome, SetAction};
use dj_core::model::TrackId;
use dj_store::Store;
use serde_json::json;
use std::collections::HashSet;

use sets::Registry;
use suggestions::{Model, Priority, Request};

pub use suggestions::{key_relationship_distance, tempo_difference};

pub fn handle(store: &mut Store, action: SetAction) -> Outcome {
    let registry = || Registry::load(store);

    match action {
        SetAction::Playlist { playlist_id } => {
            let playlist = store
                .playlists()?
                .into_iter()
                .find(|playlist| playlist.id == playlist_id)
                .ok_or_else(|| anyhow!("Playlist not found"))?;
            let pending = pending_deletes(store)?;
            let mut track_ids = Vec::new();
            let mut unavailable = Vec::new();
            for id in playlist.track_ids {
                if store
                    .track(id)?
                    .is_some_and(|track| !track.missing && !pending.contains(&id))
                {
                    track_ids.push(id);
                } else {
                    unavailable.push(id);
                }
            }
            Ok(
                json!({"playlist": {"id": playlist.id, "name": playlist.name},
                "trackIds": track_ids, "unavailable": unavailable}),
            )
        }
        SetAction::Analysis { track_id } => {
            let pending = pending_deletes(store)?;
            let track = store
                .track(track_id)?
                .filter(|track| !track.missing && !pending.contains(&track_id))
                .ok_or_else(|| anyhow!("Track unavailable in the local library"))?;
            Ok(json!(dj_rekordbox::analysis(&track.path)?))
        }
        SetAction::SuggestionModel => Ok(Model::load(store)?.document()),
        SetAction::ListSets => Ok(registry()?.list()),
        SetAction::GetSet { name } => Ok(registry()?.get_named(&name)?.document(false)),
        SetAction::GetDraft { set_id } => Ok(registry()?.get(set_id.as_deref())?.document(false)),
        SetAction::SaveSet { name, doc } => registry()?.save(store, &name, doc),
        SetAction::CreateSet {
            name,
            from_current,
            set_id,
            revision,
        } => registry()?.create(store, &name, from_current, set_id.as_deref(), revision),
        SetAction::OpenSet {
            id,
            set_id,
            revision,
        } => registry()?.open(store, &id, set_id.as_deref(), revision),
        SetAction::RenameSet { id, name } => registry()?.rename(store, &id, &name),
        SetAction::DeleteSet { id } => registry()?.delete(store, &id),
        SetAction::Suggest { seed } => {
            let registry = registry()?;
            let draft = &registry.get(None)?.draft;
            Model::load(store)?.suggest(
                store,
                draft,
                Request {
                    seed: Some(seed),
                    ..Request::default()
                },
            )
        }
        SetAction::SuggestNext {
            seed,
            set_id,
            local_playlist_id,
            playlist_id,
            limit,
            priority,
            allow_half_double,
        } => {
            let registry = registry()?;
            let draft = &registry.get(set_id.as_deref())?.draft;
            let priority = Priority::parse(priority.as_deref())?;
            Model::load(store)?.suggest(
                store,
                draft,
                Request {
                    seed,
                    local_playlist: local_playlist_id,
                    playlist: playlist_id.as_deref(),
                    limit,
                    priority,
                    half_double: allow_half_double,
                },
            )
        }
        SetAction::Gaps { set_id } => {
            let registry = registry()?;
            Ok(Model::load(store)?.gaps(&registry.get(set_id.as_deref())?.draft))
        }
        SetAction::RunSheet { set_id } => {
            exports::run_sheet(store, registry()?.get(set_id.as_deref())?)
        }
        SetAction::ExportM3u8 { set_id } => {
            exports::m3u8(store, registry()?.get(set_id.as_deref())?)
        }
    }
}

fn pending_deletes(store: &Store) -> Result<HashSet<TrackId>> {
    let mut query = store.conn.prepare("SELECT track_id FROM pending_deletes")?;
    Ok(query
        .query_map([], |row| row.get(0))?
        .collect::<std::result::Result<_, _>>()?)
}

fn filename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}
