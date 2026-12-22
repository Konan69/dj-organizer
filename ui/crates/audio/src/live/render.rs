use std::f32::consts::FRAC_PI_2;

use triple_buffer::{Input, Output};

use super::capture::CaptureWriter;
use super::{DeckControl, LiveControls, Progress, SAMPLE_RATE};
use crate::DEFAULT_SAMPLE_RATE;
use crate::echo::Echo;
use crate::eq::Isolator;
use crate::limiter::Limiter;
use crate::stretch::Stretch;

pub struct LiveMixer {
    controls: Output<LiveControls>,
    feedback: Input<[Progress; 2]>,
    decks: [RenderDeck; 2],
    capture: CaptureWriter,
}

impl LiveMixer {
    pub(super) fn new(
        controls: Output<LiveControls>,
        feedback: Input<[Progress; 2]>,
        capture: CaptureWriter,
    ) -> Self {
        Self {
            controls,
            feedback,
            decks: std::array::from_fn(|_| RenderDeck::new()),
            capture,
        }
    }

    pub fn render_4ch(&mut self, out_4ch: &mut [f32]) {
        self.render::<4>(out_4ch);
    }

    pub fn render_stereo(&mut self, out_2ch: &mut [f32]) {
        self.render::<2>(out_2ch);
    }

    fn render<const CHANNELS: usize>(&mut self, out: &mut [f32]) {
        let controls = self.controls.read();
        let mix = &controls.snapshot;
        let angle = mix.crossfader * FRAC_PI_2;
        let cross = [
            if mix.crossfader == 1.0 {
                0.0
            } else {
                angle.cos()
            },
            angle.sin(),
        ];
        let deck_mix: [DeckMix; 2] = std::array::from_fn(|i| {
            self.decks[i].prepare(&controls.decks[i], &mix.decks[i], cross[i])
        });
        let recording = self.capture.begin_block();
        let mut frames = out.chunks_exact_mut(CHANNELS);
        for frame in &mut frames {
            let [mut master, mut cue] = [[0.0; 2]; 2];
            for (i, render) in self.decks.iter_mut().enumerate() {
                let deck = &mix.decks[i];
                let params = &deck_mix[i];
                let dry = render.next(&controls.decks[i], params);
                let send = if mix.decks[i].echo_send {
                    1.0
                } else if mix.decks[i].echo_level > 0.005 {
                    mix.decks[i].echo_level
                } else if controls.beat_fx {
                    controls.beat_fx_level
                } else {
                    0.0
                };
                let echo = render.echo.process(dry.map(|v| v * params.fader), send);
                render.progress.peak = render.progress.peak.max(dry[0].abs().max(dry[1].abs()));
                for ch in 0..2 {
                    master[ch] += dry[ch] * params.fader + echo[ch];
                    if CHANNELS == 4 && deck.headphone_cue {
                        cue[ch] += dry[ch];
                    }
                }
            }
            master = Limiter::process(master.map(|x| x * mix.master_level));
            frame[..2].copy_from_slice(&master);
            if CHANNELS == 4 {
                let cue = Limiter::process(std::array::from_fn(|ch| {
                    let selected = cue[ch] + if mix.master_cue { master[ch] } else { 0.0 };
                    (selected * (1.0 - mix.headphone_mix) + master[ch] * mix.headphone_mix)
                        * mix.headphone_level
                }));
                frame[2..].copy_from_slice(&cue);
            }
            if recording {
                self.capture.push(master);
            }
        }
        frames.into_remainder().fill(0.0);
        if recording {
            self.capture.end_block();
        }
        self.feedback
            .write(self.decks.each_ref().map(|deck| deck.progress));
    }
}

struct DeckMix {
    eq: [f32; 3],
    stem_mix: Option<[f32; 4]>,
    key_shift_semitones: f32,
    trim: f32,
    fader: f32,
    filter: Option<(f32, bool)>,
    rate: f64,
    stretch: bool,
    loop_frames: Option<(f64, f64)>,
    held: bool,
}

struct RenderDeck {
    track_revision: u64,
    shot_revision: u64,
    progress: Progress,
    shot: Option<(f64, f64)>,
    eq: Isolator,
    echo: Echo,
    low_pass: [f32; 2],
    stretch: LiveStretch,
}

impl RenderDeck {
    fn new() -> Self {
        Self {
            track_revision: 0,
            shot_revision: 0,
            progress: Progress::default(),
            shot: None,
            eq: Isolator::new(DEFAULT_SAMPLE_RATE),
            echo: Echo::new(DEFAULT_SAMPLE_RATE),
            low_pass: [0.0; 2],
            stretch: LiveStretch::new(),
        }
    }

    fn prepare(
        &mut self,
        control: &DeckControl,
        deck: &super::LiveDeckSnapshot,
        cross: f32,
    ) -> DeckMix {
        let eq = std::array::from_fn(|i| if deck.eq_kills[i] { 0.0 } else { deck.eq[i] * 2.0 });
        if self.track_revision != control.track_revision {
            self.track_revision = control.track_revision;
            self.eq.reset_to(eq);
            self.echo.reset();
            self.low_pass = [0.0; 2];
        }
        if self.shot_revision != control.shot_revision {
            self.shot_revision = control.shot_revision;
            self.shot = control.shot;
        }
        if self.progress.play_revision != control.play_revision {
            self.progress.playing = deck.playing;
            self.progress.play_revision = control.play_revision;
        }
        self.progress.peak = 0.0;
        if deck.bpm > 0.0 {
            self.echo.set_beat(60.0 / (deck.bpm * deck.rate));
        }
        let loop_frames = deck
            .loop_range
            .filter(|_| deck.loop_active)
            .map(|(start, end)| (start * SAMPLE_RATE, end * SAMPLE_RATE));
        let sought = self.progress.position_revision != control.position_revision;
        if sought || loop_frames.is_none() {
            self.progress.loop_repeated = false;
        }
        if sought {
            self.progress.frame = deck.position_sec * SAMPLE_RATE;
            self.progress.position_revision = control.position_revision;
            if control.hard_seek {
                self.eq.reset_to(eq);
                self.low_pass = [0.0; 2];
            }
        }
        let filter = if (deck.cfx - 0.5).abs() <= 0.5 / 127.0 {
            None
        } else {
            let high_pass = deck.cfx > 0.5;
            let hz = 40.0
                * 500.0_f32.powf(if high_pass {
                    deck.cfx * 2.0 - 1.0
                } else {
                    deck.cfx * 2.0
                });
            let coeff = 1.0 - (-std::f32::consts::TAU * hz / DEFAULT_SAMPLE_RATE as f32).exp();
            Some((coeff, high_pass))
        };
        let key_shift_semitones = deck.key_shift_semitones.clamp(-12.0, 12.0);
        let stretch = (deck.key_lock
            && (0.25..=4.0).contains(&deck.rate)
            && (deck.rate - 1.0).abs() >= 1e-4)
            || key_shift_semitones.abs() >= 0.05;
        let stem_gains = std::array::from_fn(|s| {
            if deck.stem_mutes[s] {
                0.0
            } else {
                deck.stem_gains[s]
            }
        });
        let stem_mix = (control.stems.is_some()
            && stem_gains.iter().any(|&g| (g - 1.0).abs() > 1e-3))
        .then_some(stem_gains);
        let mut frame = self.progress.frame;
        if let Some(range) = loop_frames
            && self.progress.playing
        {
            frame = loop_position(frame, range);
            self.progress.frame = frame;
        }
        let stretch_settings = stretch.then_some(loop_frames);
        if self.stretch.settings != stretch_settings || (sought && control.hard_seek) || control.held {
            self.stretch.settings = stretch_settings;
            self.stretch.ready = false;
        }
        if (self.stretch.transpose - key_shift_semitones).abs() >= 1e-3 {
            self.stretch.transpose = key_shift_semitones;
            self.stretch.engine.set_transpose_semitones(key_shift_semitones);
        }
        DeckMix {
            eq,
            stem_mix,
            key_shift_semitones,
            trim: deck.trim * 2.0 * control.gain,
            fader: deck.fader * cross,
            filter,
            rate: deck.rate,
            stretch,
            loop_frames,
            held: control.held,
        }
    }

    fn next(&mut self, control: &DeckControl, params: &DeckMix) -> [f32; 2] {
        let pcm = &control.pcm;
        let mut dry = [0.0; 2];
        if self.progress.playing && !params.held {
            let frame = self.progress.frame;
            if frame < pcm.len() as f64 {
                dry = if params.stretch {
                    self.stretch.sample(control, frame, params)
                } else {
                    sample_deck(control, frame, params.loop_frames, params.stem_mix)
                };
            }
            let next = frame + params.rate;
            self.progress.frame = if let Some(range) = params.loop_frames {
                self.progress.loop_repeated |= next >= range.1;
                loop_position(next, range)
            } else {
                if next >= pcm.len() as f64 {
                    self.progress.playing = false;
                }
                next.min(pcm.len() as f64)
            };
        }
        if let Some((cursor, end)) = self.shot {
            let shot = sample_deck(control, cursor, None, params.stem_mix);
            for ch in 0..2 {
                dry[ch] += shot[ch];
            }
            self.shot = (cursor + 1.0 < end).then_some((cursor + 1.0, end));
        }
        let dry = self.eq.process(dry.map(|x| x * params.trim), params.eq);
        for (state, input) in self.low_pass.iter_mut().zip(dry) {
            if let Some((coeff, _)) = params.filter {
                *state += coeff * (input - *state);
            } else {
                *state = input;
            }
        }
        match params.filter {
            Some((_, true)) => std::array::from_fn(|ch| dry[ch] - self.low_pass[ch]),
            Some((_, false)) => self.low_pass,
            None => dry,
        }
    }
}

fn loop_position(frame: f64, (start, end): (f64, f64)) -> f64 {
    if frame < start {
        start
    } else if frame >= end {
        start + (frame - start).rem_euclid(end - start)
    } else {
        frame
    }
}

fn sample(pcm: &[[f32; 2]], frame: f64, range: Option<(f64, f64)>) -> [f32; 2] {
    let index = frame as usize;
    let Some(&first) = pcm.get(index) else {
        return [0.0; 2];
    };
    let next = (index + 1) as f64;
    let next = range.map_or(next, |range| loop_position(next, range)) as usize;
    let second = pcm.get(next).unwrap_or(&first);
    let fraction = frame.fract() as f32;
    std::array::from_fn(|ch| first[ch] + fraction * (second[ch] - first[ch]))
}

fn sample_deck(
    control: &DeckControl,
    frame: f64,
    range: Option<(f64, f64)>,
    stem_mix: Option<[f32; 4]>,
) -> [f32; 2] {
    if let (Some(gains), Some(stems)) = (stem_mix, control.stems.as_deref()) {
        let mut out = [0.0_f32; 2];
        for (s, &g) in gains.iter().enumerate() {
            if g > 1e-4 {
                let v = sample(&stems[s], frame, range);
                out[0] += v[0] * g;
                out[1] += v[1] * g;
            }
        }
        out
    } else {
        sample(&control.pcm, frame, range)
    }
}

const BLOCK: usize = 128;

struct LiveStretch {
    engine: Stretch,
    transpose: f32,
    settings: Option<Option<(f64, f64)>>,
    ready: bool,
    priming: Vec<f32>,
    input: [f32; BLOCK * 8],
    output: [f32; BLOCK * 2],
    cursor: usize,
    source: f64,
    fraction: f64,
}

impl LiveStretch {
    fn new() -> Self {
        let engine = Stretch::active(DEFAULT_SAMPLE_RATE, 1.0);
        let (input_latency, _) = engine.latency();
        Self {
            engine,
            transpose: 0.0,
            settings: None,
            ready: false,
            priming: vec![0.0; input_latency * 2],
            input: [0.0; BLOCK * 8],
            output: [0.0; BLOCK * 2],
            cursor: BLOCK,
            source: 0.0,
            fraction: 0.0,
        }
    }

    fn sample(&mut self, control: &DeckControl, frame: f64, params: &DeckMix) -> [f32; 2] {
        if !self.ready {
            self.engine.reset();
            self.engine.set_transpose_semitones(params.key_shift_semitones);
            self.cursor = BLOCK;
            self.source = frame;
            self.fraction = 0.0;
            for output in self.priming.chunks_exact_mut(2) {
                output.copy_from_slice(&sample_deck(
                    control,
                    self.source,
                    params.loop_frames,
                    params.stem_mix,
                ));
                self.source = Self::advance(self.source, params.loop_frames);
            }
            self.engine.prime_at_rate(&self.priming, params.rate);
            let (_, mut latency) = self.engine.latency();
            while latency != 0 {
                self.refill(control, params);
                self.cursor = latency.min(BLOCK);
                latency -= self.cursor;
            }
            self.ready = true;
        }
        if self.cursor == BLOCK {
            self.refill(control, params);
        }
        let offset = self.cursor * 2;
        self.cursor += 1;
        [self.output[offset], self.output[offset + 1]]
    }

    fn refill(&mut self, control: &DeckControl, params: &DeckMix) {
        let frames = BLOCK as f64 * params.rate + self.fraction;
        self.fraction = frames.fract();
        let input = &mut self.input[..frames as usize * 2];
        for output in input.chunks_exact_mut(2) {
            output.copy_from_slice(&sample_deck(
                control,
                self.source,
                params.loop_frames,
                params.stem_mix,
            ));
            self.source = Self::advance(self.source, params.loop_frames);
        }
        self.engine.process(input, &mut self.output);
        self.cursor = 0;
    }

    fn advance(frame: f64, range: Option<(f64, f64)>) -> f64 {
        range.map_or(frame + 1.0, |range| loop_position(frame + 1.0, range))
    }
}
