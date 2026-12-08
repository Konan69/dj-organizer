use std::sync::Arc;

use dj_backend::Backend;
use dj_backend::Id as TrackId;

use crate::TrackReport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Background,
    Foreground,
}

#[derive(Debug, Clone)]
pub enum QueueEvent {
    Started(TrackId),
    Finished(TrackReport),
    Failed(TrackId, String),
    Idle,
}

pub struct AnalysisQueue {
    _backend: Arc<Backend>,
}

impl AnalysisQueue {
    pub fn start(_backend: Arc<Backend>, _on_event: impl Fn(QueueEvent) + Send + 'static) -> Self {
        todo!()
    }

    pub fn enqueue(&self, _track: TrackId, _priority: Priority) {
        todo!()
    }

    pub fn enqueue_missing(&self) -> anyhow::Result<usize> {
        todo!()
    }

    pub fn cancel(&self, _track: TrackId) {
        todo!()
    }

    pub fn pending(&self) -> usize {
        todo!()
    }
}
