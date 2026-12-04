use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Owned by the YouTube Music worker. Port `api/src/ytm.ts`, `api/src/download.ts` and
/// `scripts/sync.ts`.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum YtmAction {
    Status,
    /// Pull linked playlist snapshots (Worker D1, falling back to direct reads).
    Pull,
    Discover,
    Stage,
    ListStaged,
    SetStaged {
        video_id: String,
        status: String,
    },
    DownloadApproved,
    /// Pull, stage, backfill memberships, auto-approve new clean rows and download.
    SyncNow,
    ArtGet {
        video_id: String,
    },
}
