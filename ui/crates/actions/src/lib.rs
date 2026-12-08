use std::sync::Arc;

use anyhow::Result;
use dj_backend::Backend;
use dj_backend::Id as TrackId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

pub const SURFACE_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    PreviewPause,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Tab {
    Library,
    Set,
    Studio,
    Practise,
    Perform,
    Learn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "command", rename_all = "snake_case")]
pub enum UiCommand {
    PreviewPlay { track: TrackId },
    PreviewPause,
    ShowTab { tab: Tab },
    SelectTrack { track: TrackId },
    OpenSet { id: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scope", rename_all = "snake_case")]
pub enum Invalidation {
    Library,
    Sets,
    Analysis { tracks: Vec<TrackId> },
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ActionOutcome {
    pub data: serde_json::Value,
    pub invalidation: Vec<Invalidation>,
    pub ui_dispatched: bool,
}

pub trait UiControl: Send + Sync {
    fn send(&self, command: UiCommand) -> bool;
}

pub trait Invalidator: Send + Sync {
    fn invalidate(&self, scopes: &[Invalidation]);
}

pub trait AnalysisEnqueuer: Send + Sync {
    fn enqueue(&self, tracks: &[TrackId]) -> usize;
}

pub struct Dispatcher {
    _backend: Arc<Backend>,
}

impl Dispatcher {
    pub fn new(
        _backend: Arc<Backend>,
        _ui: Arc<dyn UiControl>,
        _invalidator: Arc<dyn Invalidator>,
        _analysis: Arc<dyn AnalysisEnqueuer>,
    ) -> Self {
        todo!()
    }

    pub fn dispatch(&self, _action: Action) -> Result<ActionOutcome> {
        todo!()
    }
}
