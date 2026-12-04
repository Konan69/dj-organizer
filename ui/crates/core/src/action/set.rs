use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SetAction {
    ListSets,
    /// Full saved draft, looked up by stable ID or name.
    GetSet {
        name: String,
    },
    GetDraft {
        set_id: Option<String>,
    },
    /// Save the full draft at its expected revision. An empty name targets the active draft.
    SaveSet {
        name: String,
        doc: serde_json::Value,
    },
    CreateSet {
        name: String,
        #[serde(default)]
        from_current: bool,
        set_id: Option<String>,
        revision: Option<u64>,
    },
    OpenSet {
        id: String,
        set_id: Option<String>,
        revision: Option<u64>,
    },
    RenameSet {
        id: String,
        name: String,
    },
    DeleteSet {
        id: String,
    },
    Playlist {
        playlist_id: i64,
    },
    Analysis {
        track_id: i64,
    },
    SuggestionModel,
    Suggest {
        seed: i64,
    },
    SuggestNext {
        seed: Option<i64>,
        set_id: Option<String>,
        local_playlist_id: Option<i64>,
        /// A native playlist name from the rekordbox catalog.
        playlist_id: Option<String>,
        limit: Option<usize>,
        /// "balanced", "tempo" or "key".
        priority: Option<String>,
        #[serde(default)]
        allow_half_double: bool,
    },
    Gaps {
        set_id: Option<String>,
    },
    RunSheet {
        set_id: Option<String>,
    },
    ExportM3u8 {
        set_id: Option<String>,
    },
}
