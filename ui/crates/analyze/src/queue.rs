use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use backend::Backend;
use backend::Id as TrackId;

use crate::{TrackReport, analyze_track_with, measure_loudness_track_with, source};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Background,
    Foreground,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobKind {
    Full,
    Loudness,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueueStatus {
    pub pending: usize,
    pub loudness_only: bool,
    pub active: Option<TrackId>,
}

#[derive(Debug, Clone)]
pub enum QueueEvent {
    Synced(Result<bool, String>),
    Started(TrackId),
    Finished(TrackReport),
    Failed(TrackId, String),
    Idle,
}

#[derive(Default)]
struct State {
    foreground: VecDeque<TrackId>,
    background: VecDeque<TrackId>,
    pending: HashMap<TrackId, JobKind>,
    active: Option<TrackId>,
    shutdown: bool,
}

impl State {
    fn enqueue(&mut self, track: TrackId, priority: Priority, kind: JobKind) -> bool {
        if self.active == Some(track) && self.pending.contains_key(&track) {
            return false;
        }
        if let Some(existing) = self.pending.get_mut(&track) {
            if kind == JobKind::Full {
                *existing = JobKind::Full;
            }
            if priority == Priority::Foreground
                && let Some(index) = self.background.iter().position(|&id| id == track)
            {
                self.background.remove(index);
                self.foreground.push_back(track);
            }
            return false;
        }
        self.pending.insert(track, kind);
        match priority {
            Priority::Foreground => self.foreground.push_back(track),
            Priority::Background => self.background.push_back(track),
        }
        true
    }
}

pub struct AnalysisQueue {
    backend: Arc<Backend>,
    shared: Arc<(Mutex<State>, Condvar)>,
    worker: Option<JoinHandle<()>>,
}

impl AnalysisQueue {
    pub fn start(backend: Arc<Backend>, on_event: impl Fn(QueueEvent) + Send + 'static) -> Self {
        let shared = Arc::new((Mutex::new(State::default()), Condvar::new()));
        let worker_state = Arc::clone(&shared);
        let worker_backend = Arc::clone(&backend);
        let worker = thread::spawn(move || {
            let (mutex, ready) = &*worker_state;
            on_event(QueueEvent::Synced(
                worker_backend
                    .sync_rekordbox()
                    .map_err(|error| format!("{error:#}")),
            ));
            loop {
                let (track, kind) = {
                    let mut state = ready
                        .wait_while(mutex.lock().unwrap(), |state| {
                            !state.shutdown && state.pending.is_empty()
                        })
                        .unwrap();
                    if state.shutdown {
                        break;
                    }
                    let track = state
                        .foreground
                        .pop_front()
                        .or_else(|| state.background.pop_front())
                        .unwrap();
                    let kind = state.pending.get(&track).copied().unwrap_or(JobKind::Full);
                    state.active = Some(track);
                    (track, kind)
                };
                on_event(QueueEvent::Started(track));
                let analyzed = if mutex.lock().unwrap().pending.contains_key(&track) {
                    let commit = |payload: &backend::analysis_write::AnalysisPayload| {
                        if !mutex.lock().unwrap().pending.contains_key(&track) {
                            return Ok(false);
                        }
                        worker_backend.write_analysis(track, &source(), payload)?;
                        Ok(true)
                    };
                    match kind {
                        JobKind::Full => analyze_track_with(&worker_backend, track, commit),
                        JobKind::Loudness => {
                            measure_loudness_track_with(&worker_backend, track, commit)
                        }
                    }
                } else {
                    Ok(None)
                };
                let was_pending = {
                    let mut state = mutex.lock().unwrap();
                    state.active = None;
                    state.pending.remove(&track).is_some()
                };
                match analyzed {
                    Ok(Some(report)) => on_event(QueueEvent::Finished(report)),
                    Err(error) if was_pending => {
                        on_event(QueueEvent::Failed(track, format!("{error:#}")))
                    }
                    _ => {}
                }
                if mutex.lock().unwrap().pending.is_empty() {
                    on_event(QueueEvent::Idle);
                }
            }
        });
        Self {
            backend,
            shared,
            worker: Some(worker),
        }
    }

    pub fn enqueue(&self, track: TrackId, priority: Priority) {
        let (mutex, ready) = &*self.shared;
        if mutex
            .lock()
            .unwrap()
            .enqueue(track, priority, JobKind::Full)
        {
            ready.notify_one();
        }
    }

    pub fn enqueue_loudness(&self, track: TrackId, priority: Priority) {
        let (mutex, ready) = &*self.shared;
        if mutex
            .lock()
            .unwrap()
            .enqueue(track, priority, JobKind::Loudness)
        {
            ready.notify_one();
        }
    }

    pub fn enqueue_missing(&self) -> anyhow::Result<usize> {
        let missing = self.backend.tracks_missing_analysis()?;
        let (mutex, ready) = &*self.shared;
        let mut state = mutex.lock().unwrap();
        let count = missing
            .into_iter()
            .filter(|&track| state.enqueue(track, Priority::Background, JobKind::Full))
            .count();
        if count > 0 {
            ready.notify_one();
        }
        Ok(count)
    }

    pub fn enqueue_missing_loudness(&self) -> anyhow::Result<usize> {
        let missing = self.backend.tracks_missing_loudness()?;
        let (mutex, ready) = &*self.shared;
        let mut state = mutex.lock().unwrap();
        let count = missing
            .into_iter()
            .filter(|&track| state.enqueue(track, Priority::Background, JobKind::Loudness))
            .count();
        if count > 0 {
            ready.notify_one();
        }
        Ok(count)
    }

    pub fn enqueue_missing_track_brain(&self) -> anyhow::Result<usize> {
        let missing = self.backend.tracks_missing_track_brain()?;
        let (mutex, ready) = &*self.shared;
        let mut state = mutex.lock().unwrap();
        let count = missing
            .into_iter()
            .filter(|&track| state.enqueue(track, Priority::Background, JobKind::Full))
            .count();
        if count > 0 {
            ready.notify_one();
        }
        Ok(count)
    }

    pub fn cancel(&self, track: TrackId) {
        let mut state = self.shared.0.lock().unwrap();
        if state.pending.remove(&track).is_some() {
            state.foreground.retain(|&id| id != track);
            state.background.retain(|&id| id != track);
        }
    }

    pub fn cancel_all(&self) {
        let mut state = self.shared.0.lock().unwrap();
        state.pending.clear();
        state.foreground.clear();
        state.background.clear();
    }

    pub fn pending(&self) -> usize {
        self.shared.0.lock().unwrap().pending.len()
    }

    pub fn status(&self) -> QueueStatus {
        let state = self.shared.0.lock().unwrap();
        let pending = state.pending.len();
        let loudness_only =
            pending > 0 && state.pending.values().all(|&kind| kind == JobKind::Loudness);
        QueueStatus {
            pending,
            loudness_only,
            active: state.active,
        }
    }
}

impl Drop for AnalysisQueue {
    fn drop(&mut self) {
        let (mutex, ready) = &*self.shared;
        {
            let mut state = mutex.lock().unwrap();
            state.shutdown = true;
            state.pending.clear();
        }
        ready.notify_one();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
