use dj_core::model::TrackId;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dump {
    pub tracks: Vec<NativeTrack>,
    pub playlist_records: Vec<NativePlaylist>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeTrack {
    pub source_id: String,
    pub path: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub bpm: Option<f64>,
    pub key: Option<String>,
    pub comment: Option<String>,
    pub analysis_data_path: Option<String>,
    pub cues: Vec<NativeCue>,
    pub track_no: Option<i64>,
    pub file_size: Option<i64>,
    pub bit_rate: Option<i64>,
    pub length: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CueKind {
    Hot,
    Memory,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeCue {
    pub id: String,
    pub time: f64,
    pub end_time: Option<f64>,
    pub kind: CueKind,
    pub index: Option<u8>,
    pub raw_kind: i64,
    pub label: String,
    pub comment: Option<String>,
}

pub type AnalysisCue = NativeCue;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativePlaylist {
    pub source_id: String,
    pub name: String,
    pub parent_source_id: Option<String>,
    pub sort: Option<i64>,
    pub members: Vec<NativeMember>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeMember {
    pub source_id: String,
    pub track_source_id: String,
    pub position: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisStatus {
    Ready,
    Partial,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBeat {
    pub time: f64,
    pub beat: u8,
    pub bpm: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisPhrase {
    pub start: f64,
    pub end: f64,
    pub label: String,
    pub kind: u16,
    pub mood: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Waveform {
    pub samples: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnalysisBands {
    pub rate: f64,
    pub low: Vec<f32>,
    pub mid: Vec<f32>,
    pub high: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Analysis {
    pub status: AnalysisStatus,
    pub duration: f64,
    pub beats: Vec<AnalysisBeat>,
    pub phrases: Vec<AnalysisPhrase>,
    pub cues: Vec<AnalysisCue>,
    pub waveform: Option<Waveform>,
    pub bands: Option<AnalysisBands>,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StoreName {
    Rekordbox,
    Fs,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PerStore<T> {
    pub rekordbox: T,
    pub fs: T,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Missing {
    pub not_in_rekordbox: usize,
    pub rekordbox_not_on_disk: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreGroup {
    pub name: String,
    pub rekordbox: usize,
    pub fs: usize,
    pub agree: bool,
    pub case_mismatch: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub totals: PerStore<usize>,
    pub available: PerStore<bool>,
    pub rekordbox_reason: Option<String>,
    pub missing: Missing,
    pub dangling_rekordbox: usize,
    pub groups: Vec<StoreGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum PlanStep {
    CreatePlaylist {
        playlist: String,
    },
    DeletePlaylist {
        playlist: String,
    },
    RenamePlaylist {
        playlist: String,
        to_playlist: String,
    },
    Add {
        playlist: String,
        path: String,
        label: Option<String>,
    },
    Remove {
        playlist: String,
        path: String,
        label: Option<String>,
    },
    DeleteFile {
        path: String,
        label: Option<String>,
    },
    EditMetadata {
        hash: String,
        label: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanAction {
    pub step: PlanStep,
    pub satisfied: bool,
    pub op_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub store: StoreName,
    pub observed_at: Option<u64>,
    pub stale: bool,
    pub pending: usize,
    pub satisfied: usize,
    pub actions: Vec<PlanAction>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangedTrack {
    pub id: Option<TrackId>,
    pub path: String,
    pub filename: String,
    pub title: Option<String>,
    pub artist: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistCount {
    pub name: String,
    pub tracks: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Modified {
    pub name: String,
    pub added: Vec<ChangedTrack>,
    pub removed: Vec<ChangedTrack>,
    pub baseline: usize,
    pub staged: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Renamed {
    pub from: String,
    pub to: String,
    pub tracks: usize,
    pub added: Vec<ChangedTrack>,
    pub removed: Vec<ChangedTrack>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlaylistChanges {
    pub created: Vec<PlaylistCount>,
    pub deleted: Vec<PlaylistCount>,
    pub renamed: Vec<Renamed>,
    pub modified: Vec<Modified>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletedFile {
    pub id: TrackId,
    pub path: String,
    pub filename: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    pub folder: Option<String>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSummary {
    pub created: usize,
    pub deleted: usize,
    pub renamed: usize,
    pub modified: usize,
    pub tracks_added: usize,
    pub tracks_removed: usize,
    pub pending_deletes: usize,
    pub clean: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeList {
    pub playlists: PlaylistChanges,
    pub deletes: Vec<DeletedFile>,
    pub summary: ChangeSummary,
    pub baseline_reason: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    pub playlists_created: Vec<String>,
    pub playlists_renamed: Vec<String>,
    pub playlists_deleted: Vec<String>,
    pub content_created: usize,
    pub content_reused: usize,
    pub links_added: usize,
    pub links_removed: usize,
    pub content_dropped: usize,
    pub recycled: usize,
    pub edited: usize,
    pub failed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Applied {
    pub ok: bool,
    pub nothing_to_do: bool,
    pub backup: Option<std::path::PathBuf>,
    pub content_rows: PerCount,
    pub duplicate_paths: i64,
    pub bad_mnt_paths: i64,
    pub playlist_counts: Vec<(String, usize)>,
    pub ops_marked_applied: usize,
    pub report: ApplyReport,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct PerCount {
    pub before: i64,
    pub after: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportInfo {
    pub tracks: usize,
    pub playlists: usize,
    pub missing_files: usize,
    pub steps: Vec<String>,
    pub sample: String,
}
