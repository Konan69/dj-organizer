use crate::{Backend, rekordbox::StoreName};
use anyhow::{Context, Result, ensure};
use dj_core::paths::{library_dir, local_path};
use dj_store::{Art, video_id};
use std::path::PathBuf;

pub use dj_core::model::TrackId as Id;
pub use dj_store::{
    AddedVideo, ArtStats, DeleteStage, DuplicateGroup, DuplicateList, DuplicateTrack, EditedTrack,
    LearnChapter, LearnKind, LearnPatch, LearnQueue, LearnStatus, LibraryCounts as Counts,
    LibraryLearnVideo as LearnVideo, LibraryOp as Op, LibraryPlaylist as Playlist, LibraryState,
    LibraryTrack as Track, MoveTracks, OpTarget, OpsStats, PendingDelete, ResolvedDuplicates,
    ScanSummary, WarmedArt,
};

impl Backend {
    pub fn state(&self) -> Result<LibraryState> {
        let mut state = self.store.lock().unwrap().library_state()?;
        if let Ok(plan) = self.plan(StoreName::Rekordbox) {
            state.pending_rekordbox = plan.pending;
            state.rekordbox_stale = plan.stale;
        }
        if let Ok(changes) = self.changes() {
            state.changes_clean = changes.summary.clean;
        }
        Ok(state)
    }

    pub fn audio_path(&self, id: Id) -> Option<PathBuf> {
        let stored = self.store.lock().ok()?.track(id).ok()??;
        let path = PathBuf::from(local_path(&stored.path));
        path.is_file().then_some(path)
    }

    pub fn art(&self, id: Id) -> Result<Vec<u8>> {
        let id = self
            .store
            .lock()
            .unwrap()
            .track(id)?
            .and_then(|track| track.video_id)
            .context("no art")?;
        self.learn_thumbnail(&id)
    }

    pub fn art_stats(&self) -> Result<ArtStats> {
        Art::new(&self.data_dir).stats()
    }

    pub fn warm_art(&self) -> Result<WarmedArt> {
        let ids = self.store.lock().unwrap().art_ids()?;
        Ok(Art::new(&self.data_dir).warm(&ids))
    }

    pub fn rescan(&self, full: bool) -> Result<ScanSummary> {
        self.store.lock().unwrap().rescan(&library_dir()?, full)
    }

    pub fn set_favorite(&self, id: Id, favorite: bool) -> Result<()> {
        self.store.lock().unwrap().set_favorite(id, favorite)
    }

    pub fn edit_track(
        &self,
        id: Id,
        title: Option<Option<String>>,
        artist: Option<Option<String>>,
    ) -> Result<EditedTrack> {
        self.store.lock().unwrap().edit_track(id, title, artist)
    }

    pub fn track_history(&self, id: Id) -> Result<Vec<Op>> {
        self.store.lock().unwrap().track_history(id)
    }

    pub fn create_playlist(&self, name: &str) -> Result<Id> {
        self.store.lock().unwrap().create_playlist(name)
    }

    pub fn rename_playlist(&self, id: Id, name: &str) -> Result<()> {
        self.store.lock().unwrap().rename_playlist(id, name)
    }

    pub fn delete_playlist(&self, id: Id) -> Result<()> {
        self.store.lock().unwrap().delete_playlist(id)
    }

    pub fn order_playlists(&self, ids: &[Id]) -> Result<()> {
        self.store.lock().unwrap().order_playlists(ids)
    }

    pub fn move_tracks(&self, from: Option<Id>, to: Id, tracks: &[Id]) -> Result<MoveTracks> {
        self.store.lock().unwrap().move_tracks(from, to, tracks)
    }

    pub fn pending_deletes(&self) -> Result<Vec<PendingDelete>> {
        self.store.lock().unwrap().pending_deletes()
    }

    pub fn stage_deletes(&self, tracks: Option<&[Id]>) -> Result<DeleteStage> {
        self.store.lock().unwrap().stage_deletes(tracks)
    }

    pub fn duplicates(&self) -> Result<DuplicateList> {
        self.store.lock().unwrap().duplicates()
    }

    pub fn resolve_duplicates(&self) -> Result<ResolvedDuplicates> {
        self.store.lock().unwrap().resolve_duplicates()
    }

    pub fn ops(&self, limit: usize, include_undone: bool) -> Result<Vec<Op>> {
        self.store.lock().unwrap().ops(limit, include_undone)
    }

    pub fn ops_stats(&self) -> Result<OpsStats> {
        self.store.lock().unwrap().ops_stats()
    }

    pub fn mark_ops_applied(&self, ids: &[Id], target: OpTarget) -> Result<usize> {
        self.store.lock().unwrap().update_ops(ids, Some(target))
    }

    pub fn undo_ops(&self, ids: &[Id]) -> Result<usize> {
        self.store.lock().unwrap().update_ops(ids, None)
    }

    pub fn membership(&self, playlist: Id, tracks: &[Id], add: bool) -> Result<usize> {
        self.store.lock().unwrap().membership(playlist, tracks, add)
    }

    pub fn queue_delete(&self, tracks: &[Id], reason: &str) -> Result<usize> {
        self.store.lock().unwrap().queue_delete(tracks, reason)
    }

    pub fn unqueue_delete(&self, tracks: &[Id]) -> Result<()> {
        self.store.lock().unwrap().unqueue_delete(tracks)
    }

    pub fn learn_queue(&self) -> Result<LearnQueue> {
        self.store.lock().unwrap().learn_queue()
    }

    pub fn learn_add(&self, url: &str, kind: LearnKind, topic: Option<&str>) -> Result<AddedVideo> {
        ensure!(
            (1..=400).contains(&url.encode_utf16().count()),
            "invalid URL length"
        );
        ensure!(
            topic.is_none_or(|s| s.encode_utf16().count() <= 80),
            "invalid topic length"
        );
        self.store
            .lock()
            .unwrap()
            .learn_add(&video_id(url)?, kind, topic)
    }

    pub fn learn_update(&self, id: &str, edit: LearnPatch) -> Result<LearnVideo> {
        self.store.lock().unwrap().learn_update(id, edit)
    }

    pub fn learn_refresh(&self, id: &str) -> Result<LearnVideo> {
        self.store.lock().unwrap().learn_refresh(id)
    }

    pub fn learn_remove(&self, id: &str) -> Result<()> {
        self.store.lock().unwrap().learn_remove(id)
    }

    pub fn learn_thumbnail(&self, id: &str) -> Result<Vec<u8>> {
        Art::new(&self.data_dir).get(id)
    }
}
