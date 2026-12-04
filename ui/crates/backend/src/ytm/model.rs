use std::collections::BTreeMap;
use std::path::PathBuf;

pub struct YtmStatus {
    pub reachable: bool,
    pub reason: Option<String>,
    pub owner: Option<String>,
    pub last_sync: Option<i64>,
    pub discovered: usize,
    pub linked: usize,
    pub fetched: usize,
}

pub struct YtmPlaylist {
    pub ytm_id: String,
    pub title: String,
    pub local_playlist_id: Option<i64>,
    pub fetched_at: Option<i64>,
    pub count: Option<usize>,
}

pub struct YtmLocalPlaylist {
    pub name: String,
    pub local_count: usize,
}

pub struct YtmClassification {
    pub upstream_only: Vec<YtmPlaylist>,
    pub local_only: Vec<YtmLocalPlaylist>,
}

pub struct YtmDiff {
    pub playlist: String,
    pub local_playlist_id: i64,
    pub source_count: usize,
    pub ytm_count: usize,
    pub local_count: usize,
    pub matched: usize,
    pub missing_locally: Vec<YtmRemoteTrack>,
    pub extra_locally: Vec<YtmLocalTrack>,
}

pub struct YtmRemoteTrack {
    pub video_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
}

pub struct YtmLocalTrack {
    pub title: Option<String>,
    pub artist: Option<String>,
}

pub struct StagedGroup {
    pub local_playlist: String,
    pub rows: Vec<StagedTrack>,
}

pub struct StagedTrack {
    pub video_id: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub status: StagedStatus,
    pub flags: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum StagedStatus {
    Pending,
    Approved,
    Rejected,
    Downloaded,
}

#[derive(Clone, Copy)]
pub enum StagedDecision {
    Approve,
    Reject,
}

#[derive(Clone, Copy)]
pub enum StagedFlag {
    Unavailable,
    Premium,
    InLibrary,
}

#[derive(Debug, PartialEq, Eq)]
pub struct StageReport {
    pub staged: usize,
    pub skipped: usize,
    pub by_playlist: BTreeMap<String, usize>,
}

pub struct DiscoveryReport {
    pub owner: String,
    pub channel: String,
    pub found: usize,
    pub linked: usize,
    pub ambiguous: usize,
    pub unlinked_local: Vec<String>,
}

pub struct RefreshReport {
    pub refreshed: Vec<RefreshedPlaylist>,
    pub errors: Vec<PlaylistError>,
}

pub struct RefreshedPlaylist {
    pub playlist: String,
    pub count: usize,
}

#[derive(serde::Deserialize)]
pub struct PlaylistError {
    pub playlist: String,
    pub error: String,
}

pub struct PullReport {
    pub refresh: RefreshReport,
    pub pending: Vec<String>,
    pub worker_error: Option<String>,
}

pub enum DownloadSource {
    Playlist(String),
    Videos(Vec<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JobState {
    Running,
    Done,
    Error,
}

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub job_id: String,
    pub folder: String,
    pub state: JobState,
    pub total: usize,
    pub completed: usize,
    pub skipped: Vec<DownloadSkip>,
    pub failed: Vec<DownloadFailure>,
    pub files: Vec<DownloadFile>,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct DownloadSkip {
    pub video_id: String,
    pub title: Option<String>,
    pub reason: &'static str,
}

#[derive(Clone, Debug)]
pub struct DownloadFailure {
    pub video_id: String,
    pub error: String,
}

#[derive(Clone, Debug)]
pub struct DownloadFile {
    pub video_id: String,
    pub title: String,
    pub path: PathBuf,
}
