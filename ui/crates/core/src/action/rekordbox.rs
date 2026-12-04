use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RekordboxAction {
    /// Compare rekordbox's master.db with the local library: counts and differences.
    Status,
    /// Pending ops not yet applied to rekordbox.
    Plan,
    /// Back up master.db, write pending ops, recycle queued deletes, then verify.
    Apply,
}
