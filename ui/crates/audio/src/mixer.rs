use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use dj_backend::prep::Fx;
use rtrb::Consumer;
use triple_buffer::Output;

use crate::decode::DeckFrame;
use crate::echo::Echo;
use crate::eq::Isolator;
use crate::limiter::Limiter;
use crate::{DEFAULT_SAMPLE_RATE, MixPlan, Timeline, to_seconds};

const FADE_FRAMES: u64 = (DEFAULT_SAMPLE_RATE / 200) as u64;

#[derive(Clone, Default)]
pub(crate) struct ActiveMixState {
    pub plan: Arc<MixPlan>,
    pub timeline: Timeline,
    pub playing: bool,
    pub seek_gen: u64,
    pub seek_frame: u64,
}

#[derive(Default)]
pub(crate) struct Playhead {
    pub generation: AtomicU64,
    pub position: AtomicU64,
    pub playing: AtomicBool,
}

pub struct Mixer {
    state: Output<ActiveMixState>,
    playhead: Arc<Playhead>,
    render: Render,
}

impl Mixer {
    pub(crate) fn new(
        state: Output<ActiveMixState>,
        rings: [Consumer<DeckFrame>; 2],
        playhead: Arc<Playhead>,
    ) -> Self {
        Self {
            state,
            playhead,
            render: Render {
                rings,
                decks: std::array::from_fn(|_| DeckFx::new()),
                echo: Echo::new(DEFAULT_SAMPLE_RATE),
                echo_transition: None,
                generation: 0,
                frame: 0,
                fade: 0,
                held: [0.0; 2],
                releasing: false,
            },
        }
    }

    pub fn render_block(&mut self, out: &mut [f32]) {
        let state = self.state.read();
        let render = &mut self.render;
        if render.generation != state.seek_gen {
            render.generation = state.seek_gen;
            render.frame = state.seek_frame;
            render.releasing = render.fade != 0;
            render.echo.reset();
            render.echo_transition = None;
            for deck in &mut render.decks {
                deck.clip = None;
            }
        }
        for ring in &mut render.rings {
            while ring
                .peek()
                .is_ok_and(|sample| sample.generation < render.generation)
            {
                let _ = ring.pop();
            }
        }
        let mut stereo = out.chunks_exact_mut(2);
        for frame in &mut stereo {
            frame.copy_from_slice(&render.next(state));
        }
        stereo.into_remainder().fill(0.0);
        self.playhead
            .position
            .store(to_seconds(render.frame).to_bits(), Ordering::Relaxed);
        self.playhead.playing.store(
            state.playing && render.frame < state.timeline.end,
            Ordering::Relaxed,
        );
        self.playhead
            .generation
            .store(state.seek_gen, Ordering::Release);
    }
}

struct Render {
    rings: [Consumer<DeckFrame>; 2],
    decks: [DeckFx; 2],
    echo: Echo,
    echo_transition: Option<usize>,
    generation: u64,
    frame: u64,
    fade: u64,
    held: [f32; 2],
    releasing: bool,
}

impl Render {
    fn next(&mut self, state: &ActiveMixState) -> [f32; 2] {
        let before_end = self.frame < state.timeline.end;
        let ready = !self.releasing
            && before_end
            && (state.playing || self.fade != 0)
            && self.rings.iter().all(|ring| {
                ring.peek()
                    .is_ok_and(|sample| sample.generation == self.generation)
            });
        if ready {
            let [left, right] = &mut self.rings;
            let samples = [left.pop().unwrap(), right.pop().unwrap()];
            let transition = samples[0].transition;
            let time = to_seconds(self.frame);
            let mut mix = [0.0; 2];
            let mut echo_input = [0.0; 2];
            let mut send = 0.0;
            for (deck, sample) in self.decks.iter_mut().zip(samples) {
                let clip = sample.clip.and_then(|index| state.plan.clips.get(index));
                let mut volume = 1.0;
                let mut bands = [1.0; 3];
                let mut echo_send = false;
                if let Some(item) = transition.map(|index| &state.plan.transitions[index]) {
                    let incoming = sample.clip == Some(item.incoming);
                    let outgoing = sample.clip == Some(item.outgoing);
                    if incoming || outgoing {
                        let progress =
                            ((time - item.start) / (item.end - item.start)).clamp(0.0, 1.0);
                        volume = item.eq.volume.gain(progress, incoming);
                        bands = [item.eq.bass, item.eq.mid, item.eq.high]
                            .map(|band| band.gain(progress, incoming));
                        echo_send = outgoing && matches!(item.fx, Some(Fx::Echo));
                        if echo_send && self.echo_transition != transition {
                            self.echo.set_beat(item.beat_sec);
                            self.echo_transition = transition;
                        }
                    }
                }
                if deck.clip != sample.clip {
                    deck.eq.reset_to(bands);
                    deck.clip = sample.clip;
                }
                if let Some(clip) = clip {
                    let gain = if state.plan.auto_gain {
                        clip.gain.gain_linear
                    } else {
                        1.0
                    };
                    let filtered = deck.eq.process(sample.audio.map(|x| x * gain), bands);
                    for ch in 0..2 {
                        mix[ch] += filtered[ch] * volume;
                    }
                    if echo_send {
                        echo_input = filtered;
                        send = 1.0;
                    }
                }
            }
            let wet = self.echo.process(echo_input, send);
            self.held = Limiter::process(std::array::from_fn(|ch| mix[ch] + wet[ch]));
            let remaining = if state.timeline.will_loop(self.frame) {
                FADE_FRAMES
            } else {
                (state.timeline.end - self.frame - 1).min(FADE_FRAMES)
            };
            self.fade = if state.playing {
                (self.fade + 1).min(remaining)
            } else {
                (self.fade - 1).min(remaining)
            };
            self.frame = state.timeline.advance(self.frame);
        } else if self.fade != 0 {
            self.fade -= 1;
        }
        if self.fade == 0 {
            self.releasing = false;
        }
        self.held
            .map(|x| x * (self.fade as f32 / FADE_FRAMES as f32))
    }
}

struct DeckFx {
    clip: Option<usize>,
    eq: Isolator,
}

impl DeckFx {
    fn new() -> Self {
        Self {
            clip: None,
            eq: Isolator::new(DEFAULT_SAMPLE_RATE),
        }
    }
}

#[cfg(test)]
impl Mixer {
    pub(crate) fn buffered(&self) -> usize {
        self.render
            .rings
            .iter()
            .map(|ring| {
                if ring
                    .peek()
                    .is_ok_and(|frame| frame.generation == self.render.generation)
                {
                    ring.slots()
                } else {
                    0
                }
            })
            .min()
            .unwrap()
    }
}
