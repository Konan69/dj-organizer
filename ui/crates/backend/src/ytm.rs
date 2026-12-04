use crate::Backend;
use anyhow::Result;
pub use dj_ytm::model::*;
use dj_ytm::{download, playlists, staging, upstream};

impl Backend {
    pub fn ytm_status(&self) -> Result<YtmStatus> {
        upstream::status(&self.store.lock().unwrap().conn)
    }

    pub fn ytm_diff(&self) -> Result<Vec<YtmDiff>> {
        playlists::diff(&self.store.lock().unwrap().conn)
    }

    pub fn ytm_candidates(&self) -> Result<Vec<YtmPlaylist>> {
        playlists::candidates(&self.store.lock().unwrap().conn)
    }

    pub fn ytm_classify(&self) -> Result<YtmClassification> {
        playlists::classify(&self.store.lock().unwrap().conn)
    }

    pub fn discover(&self) -> Result<DiscoveryReport> {
        upstream::discover(&mut self.store.lock().unwrap().conn)
    }

    pub fn ytm_refresh(
        &self,
        ids: Option<Vec<String>>,
        include_unlinked: bool,
    ) -> Result<RefreshReport> {
        upstream::refresh(&mut self.store.lock().unwrap().conn, ids, include_unlinked)
    }

    pub fn pull(&self) -> Result<PullReport> {
        upstream::pull(&mut self.store.lock().unwrap().conn)
    }

    pub fn ytm_link(&self, local_id: i64, upstream_id: &str) -> Result<()> {
        playlists::link(&self.store.lock().unwrap().conn, local_id, upstream_id)
    }

    pub fn ytm_unlink(&self, upstream_id: &str) -> Result<()> {
        playlists::unlink(&self.store.lock().unwrap().conn, upstream_id)
    }

    pub fn ytm_adopt(&self, upstream_id: &str) -> Result<i64> {
        playlists::adopt(&mut self.store.lock().unwrap().conn, upstream_id)
    }

    pub fn ytm_backfill_memberships(&self) -> Result<usize> {
        staging::backfill_memberships(&mut self.store.lock().unwrap().conn)
    }

    pub fn staged(&self) -> Result<Vec<StagedGroup>> {
        staging::list(&self.store.lock().unwrap())
    }

    pub fn stage(&self) -> Result<StageReport> {
        staging::stage(&mut self.store.lock().unwrap().conn)
    }

    pub fn set_staged(&self, ids: &[String], decision: StagedDecision) -> Result<usize> {
        staging::change_status(&self.store.lock().unwrap().conn, ids, decision)
    }

    pub fn flag_staged(&self, ids: &[String], flag: StagedFlag) -> Result<usize> {
        staging::flag(&self.store.lock().unwrap().conn, ids, flag)
    }

    pub fn download(&self, folder: String, source: DownloadSource) -> Result<DownloadJob> {
        download::enqueue(self.data_dir.join("library.db"), folder, source, false)
    }

    pub fn download_approved(&self, folder: String) -> Result<DownloadJob> {
        download::enqueue_staged(
            &self.store.lock().unwrap(),
            self.data_dir.join("library.db"),
            folder,
        )
    }

    pub fn download_job(&self, id: &str) -> Result<DownloadJob> {
        download::job(&self.data_dir.join("library.db"), id)
    }

    pub fn download_jobs(&self) -> Result<Vec<DownloadJob>> {
        Ok(download::jobs(&self.data_dir.join("library.db")))
    }
}
