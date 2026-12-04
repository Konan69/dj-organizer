//! The control surface. Each sub-enum lives in its own file so one worker owns each.
//! Every variant derives `JsonSchema`, so `crates/agent` exposes each one as an MCP tool.

mod learn;
mod library;
mod player;
mod rekordbox;
mod set;
mod ytm;

pub use learn::LearnAction;
pub use library::LibraryAction;
pub use player::PlayerAction;
pub use rekordbox::RekordboxAction;
pub use set::SetAction;
pub use ytm::YtmAction;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "area", content = "action", rename_all = "snake_case")]
pub enum Action {
    Library(LibraryAction),
    Player(PlayerAction),
    Set(SetAction),
    Learn(LearnAction),
    Ytm(YtmAction),
    Rekordbox(RekordboxAction),
}

/// What a dispatch returns to its caller (UI, agent or MCP client).
pub type Outcome = anyhow::Result<serde_json::Value>;

/// The app's one dispatcher, shared with the MCP server thread.
pub type Dispatch = std::sync::Arc<dyn Fn(Action) -> Outcome + Send + Sync>;
