use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use rune::{Tx, Waker};
use rune_media::{Player, PlayerState};

use dj_backend::{Backend, Id};

use super::model::{Clip, Timeline};

const GAIN_UPDATE: Duration = Duration::from_millis(50);

#[derive(Default)]
pub(super) struct Audition {
    pub time: f64,
    pub issue: Option<String>,
    decks: [Option<Deck>; 2],
    ticked_at: Option<f64>,
    seek_pending: bool,
    waker: Option<Waker>,
    backend: Option<Arc<Backend>>,
}

struct Deck {
    index: usize,
    id: Id,
    origin: f64,
    player: Player,
}

impl Deck {
    fn new(index: usize, clip: &Clip, path: PathBuf, waker: Option<&Waker>) -> Self {
        let player = Player::audio(path);
        if let Some(waker) = waker {
            player.set_waker(waker.clone());
        }
        player.set_volume(0.0);
        player.preload();
        Self {
            index,
            id: clip.id,
            origin: clip.source_at(0.0),
            player,
        }
    }
}

impl Audition {
    pub fn playing(&self) -> bool {
        self.ticked_at.is_some()
    }

    pub fn pause(&mut self) -> bool {
        if self.ticked_at.take().is_none() {
            return false;
        }
        for deck in self.decks.iter().flatten() {
            deck.player.pause();
        }
        true
    }

    pub fn seek(&mut self, time: f64, timeline: &Timeline) {
        self.time = time.clamp(0.0, timeline.duration);
        if self.playing() {
            for deck in self.decks.iter().flatten() {
                deck.player.pause();
            }
        }
        self.seek_pending = true;
    }

    pub fn start(
        &mut self,
        now: f64,
        timeline: &Timeline,
        loop_range: Option<(f64, f64)>,
        waker: Option<Waker>,
        backend: Option<Arc<Backend>>,
        tx: &mut Tx,
    ) {
        self.issue = None;
        if self.time >= timeline.duration {
            self.time = loop_range.map_or(0.0, |range| range.0);
        }
        self.waker = waker;
        self.backend = backend;
        self.ticked_at = Some(now);
        self.seek_pending = true;
        self.tick(now, timeline, loop_range, tx);
    }

    pub fn tick(
        &mut self,
        now: f64,
        timeline: &Timeline,
        loop_range: Option<(f64, f64)>,
        tx: &mut Tx,
    ) -> bool {
        let Some(previous) = self.ticked_at.replace(now) else {
            return false;
        };
        let old_time = self.time;
        let seeking = std::mem::take(&mut self.seek_pending);
        let waiting = self.decks.iter().flatten().any(|deck| {
            timeline.clips.get(deck.index).is_some_and(|clip| {
                clip.id == deck.id
                    && (clip.start..clip.end).contains(&old_time)
                    && (deck.player.state() == PlayerState::Loading || deck.player.is_seeking())
            })
        });
        if !seeking && !waiting {
            self.time += (now - previous).max(0.0);
        }
        let wrapping = loop_range.is_some_and(|(_, end)| self.time >= end);
        if wrapping {
            self.time = loop_range.unwrap().0;
        } else if self.time >= timeline.duration {
            self.time = timeline.duration;
            return self.pause();
        }
        let crossfade = timeline
            .transitions
            .iter()
            .enumerate()
            .find(|(_, tr)| (tr.start..tr.end).contains(&self.time));

        for lane in 0..2 {
            let active = timeline
                .clips
                .iter()
                .enumerate()
                .find(|(_, c)| c.lane == lane && (c.start..c.end).contains(&self.time));
            let next =
                timeline.clips.iter().enumerate().find(|(_, c)| {
                    c.lane == lane && c.start > self.time && c.start - self.time <= 2.0
                });
            let slot = &mut self.decks[lane];
            let Some((index, clip)) = active.or(next) else {
                *slot = None;
                continue;
            };
            let replaced = slot
                .as_ref()
                .is_none_or(|deck| deck.id != clip.id || deck.index != index);
            if replaced {
                let path = self
                    .backend
                    .as_ref()
                    .and_then(|backend| backend.audio_path(clip.id));
                *slot = path.map(|path| Deck::new(index, clip, path, self.waker.as_ref()));
            }
            let Some(deck) = slot.as_mut() else {
                if active.is_some() {
                    self.issue = Some(format!("Audio file unavailable for {}", clip.name));
                    return self.pause();
                }
                continue;
            };
            let player = &deck.player;
            let shifted = (deck.origin - clip.source_at(0.0)).abs() > 1e-6;
            deck.origin = clip.source_at(0.0);
            let sounding = active.is_some();
            let gain = if !sounding {
                0.0
            } else if let Some((out, tr)) =
                crossfade.filter(|(out, _)| index == *out || index == *out + 1)
            {
                let progress = ((self.time - tr.start) / (tr.end - tr.start)).clamp(0.0, 1.0);
                tr.prep.eq().volume.gain(progress, index != out)
            } else {
                1.0
            };
            player.set_volume(gain * 0.8);
            if replaced
                || shifted
                || seeking
                || wrapping
                || (sounding && !player.is_playing() && player.state() != PlayerState::Ended)
            {
                player.seek(
                    clip.source_at(self.time)
                        .clamp(clip.source_start, clip.duration),
                );
            }
            if sounding {
                if let PlayerState::Failed(error) = player.state() {
                    self.issue = Some(format!("Audio unavailable for {} · {error}", clip.name));
                    return self.pause();
                }
                if !player.is_playing() && player.state() != PlayerState::Ended {
                    player.play();
                }
            } else if player.is_playing() {
                player.pause();
            }
        }
        tx.wake_after(GAIN_UPDATE);
        self.time != old_time || seeking
    }
}
