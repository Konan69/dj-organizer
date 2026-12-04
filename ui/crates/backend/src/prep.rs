mod exports;
mod sets;
mod suggestions;
mod transition;

use crate::model::{PlaylistId, TrackId};
use crate::{Backend, store::Store};
use anyhow::{Result, anyhow};
use std::collections::HashSet;

pub use sets::{Draft, OpenedSet, Registry, SetSummary};
pub use suggestions::{
    Gap, GapKind, NativeScope, Priority, SuggestionModel, SuggestionRequest, TrackFacts,
};
pub use transition::{
    Band, Eq, Fx, Mode, Point, PointKind, Preset, Rehearsal, Transition, anchors,
};

pub struct PrepPlaylist {
    pub id: PlaylistId,
    pub name: String,
    pub track_ids: Vec<TrackId>,
    pub unavailable: Vec<TrackId>,
}

impl Backend {
    pub fn prep_playlist(&self, playlist_id: PlaylistId) -> Result<PrepPlaylist> {
        let store = self.store.lock().unwrap();
        let playlist = store
            .playlists()?
            .into_iter()
            .find(|playlist| playlist.id == playlist_id)
            .ok_or_else(|| anyhow!("Playlist not found"))?;
        let pending = pending_deletes(&store)?;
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
        Ok(PrepPlaylist {
            id: playlist.id,
            name: playlist.name,
            track_ids,
            unavailable,
        })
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

impl Backend {
    pub fn draft(&self, set_id: Option<&str>) -> Result<Draft> {
        Registry::load(&self.store.lock().unwrap())?.draft(set_id)
    }

    pub fn sets(&self) -> Result<Vec<SetSummary>> {
        Ok(Registry::load(&self.store.lock().unwrap())?.list())
    }

    pub fn save_draft(&self, draft: Draft) -> Result<Draft> {
        let store = self.store.lock().unwrap();
        Registry::load(&store)?.save(&store, draft)
    }

    pub fn open_set(&self, id: &str, source: (&str, u64)) -> Result<OpenedSet> {
        let store = self.store.lock().unwrap();
        Registry::load(&store)?.open(&store, id, source)
    }

    pub fn create_set(
        &self,
        name: &str,
        from_current: bool,
        source: (&str, u64),
    ) -> Result<OpenedSet> {
        let store = self.store.lock().unwrap();
        Registry::load(&store)?.create(&store, name, from_current, source)
    }

    pub fn rename_set(&self, id: &str, name: &str) -> Result<SetSummary> {
        let store = self.store.lock().unwrap();
        Registry::load(&store)?.rename(&store, id, name)
    }

    pub fn delete_set(&self, id: &str) -> Result<OpenedSet> {
        let store = self.store.lock().unwrap();
        Registry::load(&store)?.delete(&store, id)
    }

    pub fn suggestion_model(&self) -> Result<SuggestionModel> {
        let catalog = self.prep_catalog();
        SuggestionModel::load(&self.store.lock().unwrap(), catalog)
    }

    pub fn suggestions(
        &self,
        set_id: Option<&str>,
        request: SuggestionRequest<'_>,
    ) -> Result<Vec<TrackFacts>> {
        let catalog = self.prep_catalog();
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        SuggestionModel::load(&store, catalog)?.suggest(&store, &draft, request)
    }

    pub fn gaps(&self, set_id: Option<&str>) -> Result<Vec<Gap>> {
        let catalog = self.prep_catalog();
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        Ok(SuggestionModel::load(&store, catalog)?.gaps(&draft))
    }
}
