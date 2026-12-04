use crate::Backend;
use anyhow::Result;
use dj_core::model::PlaylistId;
use dj_prep::Registry;

pub use dj_prep::{
    Band, Draft, Eq, Fx, Gap, GapKind, Mode, NativeScope, OpenedSet, Point, PointKind,
    PrepPlaylist, Preset, Priority, Rehearsal, SetSummary, SuggestionModel, SuggestionRequest,
    TrackFacts, Transition, anchors,
};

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

    pub fn prep_playlist(&self, id: PlaylistId) -> Result<PrepPlaylist> {
        dj_prep::playlist(&self.store.lock().unwrap(), id)
    }

    pub fn suggestion_model(&self) -> Result<SuggestionModel> {
        let catalog = SuggestionModel::catalog();
        SuggestionModel::load(&self.store.lock().unwrap(), catalog)
    }

    pub fn suggestions(
        &self,
        set_id: Option<&str>,
        request: SuggestionRequest<'_>,
    ) -> Result<Vec<TrackFacts>> {
        let catalog = SuggestionModel::catalog();
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        SuggestionModel::load(&store, catalog)?.suggest(&store, &draft, request)
    }

    pub fn gaps(&self, set_id: Option<&str>) -> Result<Vec<Gap>> {
        let catalog = SuggestionModel::catalog();
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        Ok(SuggestionModel::load(&store, catalog)?.gaps(&draft))
    }

    pub fn run_sheet(&self, set_id: Option<&str>) -> Result<String> {
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        dj_prep::run_sheet(&store, &draft)
    }

    pub fn export_m3u8(&self, set_id: Option<&str>) -> Result<String> {
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        dj_prep::m3u8(&store, &draft)
    }
}
