use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum YtmAction {
    Status,
    Pull,
    Discover,
    Stage,
    ListStaged,
    SetStaged {
        video_id: String,
        status: String,
    },
    DownloadApproved,
    SyncNow,
    ArtGet {
        video_id: String,
    },
}
