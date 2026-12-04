use anyhow::{Context, Result};
use dj_core::model::TrackId;

use crate::Backend;

pub use dj_rekordbox::relative as library_relative;

pub use dj_rekordbox::{
    Analysis, AnalysisBands, AnalysisBeat, AnalysisCue, AnalysisPhrase, AnalysisStatus, Applied,
    ApplyReport, ChangeList, ChangeSummary, ChangedTrack, Comparison, CueKind, DeletedFile, Dump,
    Missing, Modified, NativeCue, NativeMember, NativePlaylist, NativeTrack, PerStore, Plan,
    PlanAction, PlanStep, PlaylistChanges, PlaylistCount, Renamed, StoreGroup, StoreName,
    Waveform,
};

impl Backend {
    pub fn analysis(&self, track: TrackId) -> Result<Analysis> {
        let stored = self
            .store
            .lock()
            .unwrap()
            .track(track)?
            .filter(|t| !t.missing)
            .context("track not found")?;
        dj_rekordbox::analysis(&stored.path, stored.duration)
    }

    pub fn stores(&self) -> Result<Comparison> {
        dj_rekordbox::comparison(&self.store.lock().unwrap())
    }

    pub fn plan(&self, store: StoreName) -> Result<Plan> {
        dj_rekordbox::plan(&self.store.lock().unwrap(), store)
    }

    pub fn plan_text(&self, store: StoreName) -> Result<String> {
        dj_rekordbox::plan_text(&self.store.lock().unwrap(), store)
    }

    pub fn changes(&self) -> Result<ChangeList> {
        dj_rekordbox::changes(&self.store.lock().unwrap())
    }

    pub fn changes_text(&self) -> Result<String> {
        dj_rekordbox::changes_text(&self.store.lock().unwrap())
    }

    pub fn apply(&self) -> Result<Applied> {
        dj_rekordbox::apply(&self.store.lock().unwrap())
    }
}
