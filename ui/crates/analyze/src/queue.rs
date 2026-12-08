use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use dj_backend::Backend;
use dj_backend::Id as TrackId;

use crate::{TrackReport, analyze_track_with, source};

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

#[derive(Default)]
struct State {
    foreground: VecDeque<TrackId>,
    background: VecDeque<TrackId>,
    pending: HashSet<TrackId>,
    active: Option<TrackId>,
    shutdown: bool,
}

impl State {
    fn enqueue(&mut self, track: TrackId, priority: Priority) -> bool {
        if self.active == Some(track) {
            return false;
        }
        let inserted = self.pending.insert(track);
        if inserted {
            match priority {
                Priority::Foreground => self.foreground.push_back(track),
                Priority::Background => self.background.push_back(track),
            }
        } else if priority == Priority::Foreground
            && let Some(index) = self.background.iter().position(|&id| id == track)
        {
            self.background.remove(index);
            self.foreground.push_back(track);
        }
        inserted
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
            loop {
                let track = {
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
                    state.active = Some(track);
                    track
                };
                on_event(QueueEvent::Started(track));
                let analyzed = if mutex.lock().unwrap().pending.contains(&track) {
                    analyze_track_with(&worker_backend, track, |payload| {
                        let state = mutex.lock().unwrap();
                        if !state.pending.contains(&track) {
                            return Ok(false);
                        }
                        worker_backend.write_analysis(track, &source(), payload)?;
                        Ok(true)
                    })
                } else {
                    Ok(None)
                };
                let was_pending = {
                    let mut state = mutex.lock().unwrap();
                    state.active = None;
                    state.pending.remove(&track)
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
        if mutex.lock().unwrap().enqueue(track, priority) {
            ready.notify_one();
        }
    }

    pub fn enqueue_missing(&self) -> anyhow::Result<usize> {
        let missing = self.backend.tracks_missing_analysis()?;
        let (mutex, ready) = &*self.shared;
        let mut state = mutex.lock().unwrap();
        let count = missing
            .into_iter()
            .filter(|&track| state.enqueue(track, Priority::Background))
            .count();
        if count > 0 {
            ready.notify_one();
        }
        Ok(count)
    }

    pub fn cancel(&self, track: TrackId) {
        let mut state = self.shared.0.lock().unwrap();
        if state.pending.remove(&track) {
            state.foreground.retain(|&id| id != track);
            state.background.retain(|&id| id != track);
        }
    }

    pub fn pending(&self) -> usize {
        self.shared.0.lock().unwrap().pending.len()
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
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}
