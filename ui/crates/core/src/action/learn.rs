use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LearnAction {
    List,
    SetStatus { video_id: String, status: String },
    SetNotes { video_id: String, notes: String },
    SetPosition { video_id: String, seconds: i64 },
}
