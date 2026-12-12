use std::f32::consts::FRAC_PI_2;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant, SystemTime};

use analyze::visual::Score;
use anyhow::{Context, Result};
use audio::live::{LiveDeckEngine, LiveTrackLoad};
use backend::{Backend, Id};
use midi::Deck;
use serde::Deserialize;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Fullscreen, Window, WindowId};

use crate::{Frame, gpu::Renderer, place};

#[derive(Clone, Copy, Deserialize)]
struct Channel {
    track_id: Option<Id>,
    playing: bool,
    position_sec: f64,
    rate: f64,
    fader: f32,
    eq: [f32; 3],
    cfx: f32,
}

#[derive(Deserialize)]
struct Mix {
    captured_at: Option<SystemTime>,
    decks: [Channel; 2],
    crossfader: f32,
}

struct Track {
    id: Id,
    score: Score,
}

pub(crate) struct Feed {
    mix: Mix,
    clocks: [Instant; 2],
    tracks: [Option<Arc<Track>>; 2],
}

#[derive(Default)]
pub(crate) struct Travel {
    distance: Option<f32>,
    positions: [Option<(Id, f32)>; 2],
}

impl Feed {
    fn sample(&self, frame: &mut Frame, travel: &mut Travel) {
        let (right, left) = (self.mix.crossfader * FRAC_PI_2).sin_cos();
        let mut movement = 0.;
        let mut total = 0.;
        let mut start = 0.;
        for (i, channel) in self.mix.decks.iter().enumerate() {
            let prior = travel.positions[i].take();
            let Some(track) = self.tracks[i]
                .as_ref()
                .filter(|t| Some(t.id) == channel.track_id)
            else {
                continue;
            };
            if !channel.playing {
                continue;
            }
            let position = channel.position_sec
                + self.clocks[i].elapsed().as_secs_f64().min(0.16) * channel.rate;
            let gain = channel.fader * [left.max(0.), right][i];
            let moment = track.score.at(position);
            let distance = moment.clock[3];
            travel.positions[i] = Some((track.id, distance));
            if let Some((id, previous)) = prior {
                let delta = distance - previous;
                if id == track.id && (0.0..0.5).contains(&delta) {
                    movement += gain * delta;
                }
            }
            total += gain;
            start += gain * distance;
            place(
                frame,
                i,
                &track.score,
                moment,
                gain,
                channel.eq.map(|v| v * 2.),
                channel.cfx * 2. - 1.,
            );
        }
        if total > 0. {
            let distance = travel.distance.get_or_insert(start / total);
            *distance += movement / total;
            frame[0][3] = *distance;
        }
    }
}

type Live = Arc<Mutex<Option<Feed>>>;

fn follow(backend: Backend, shared: Live) {
    let (ui, _) = mcp::connect_gui_bridge(backend.data_dir());
    let (request, jobs) = mpsc::channel::<Id>();
    let (results, ready) = mpsc::channel();
    std::thread::spawn(move || {
        for id in jobs {
            let load = || -> Result<Track> {
                let path = backend.audio_path(id).context("track is missing")?;
                let grid = backend.analysis(id)?.beats;
                Ok(Track {
                    id,
                    score: Score::read(&path, &backend.models_dir(), &grid)?,
                })
            };
            match load() {
                Ok(track) => {
                    if results.send(Arc::new(track)).is_err() {
                        break;
                    }
                }
                Err(error) => eprintln!("AV track {id}: {error:#}"),
            }
        }
    });
    let mut requested = [None; 2];
    let mut tracks: [Option<Arc<Track>>; 2] = [None, None];
    while Arc::strong_count(&shared) > 1 {
        let mix = ui
            .live_state()
            .and_then(|v| serde_json::from_value::<Mix>(v).ok());
        if let Some(mix) = mix {
            for (i, ch) in mix.decks.iter().enumerate() {
                if ch.track_id != requested[i] {
                    tracks[i] = None;
                    requested[i] = ch.track_id;
                    if let Some(id) = ch.track_id {
                        let _ = request.send(id);
                    }
                }
            }
            while let Ok(track) = ready.try_recv() {
                for i in 0..2 {
                    if requested[i] == Some(track.id) {
                        tracks[i] = Some(track.clone());
                    }
                }
            }
            let mut previous = shared.lock().unwrap();
            // Start interpolation at capture. Resetting it at receipt makes
            // the picture step backwards when the next poll takes longer.
            let age = mix
                .captured_at
                .and_then(|stamp| stamp.elapsed().ok())
                .unwrap_or_default();
            let now = Instant::now() - age.min(Duration::from_millis(160));
            let clocks = std::array::from_fn(|i| {
                let ch = mix.decks[i];
                if let Some(old) = previous.as_ref() {
                    let last = old.mix.decks[i];
                    if last.track_id == ch.track_id
                        && ch.playing
                        && last.playing
                        && ch.position_sec == last.position_sec
                    {
                        return old.clocks[i];
                    }
                }
                now
            });
            *previous = Some(Feed {
                mix,
                clocks,
                tracks: tracks.clone(),
            });
        } else {
            *shared.lock().unwrap() = None;
        }
        std::thread::sleep(Duration::from_millis(33));
    }
}

pub enum Source {
    Live(Live, Travel),
    File(Box<LiveDeckEngine>, Score),
}

impl Source {
    pub fn live() -> Result<Self> {
        let state = Arc::new(Mutex::new(None));
        let backend = Backend::open()?;
        let updates = state.clone();
        std::thread::Builder::new()
            .name("av-decks".into())
            .spawn(move || follow(backend, updates))?;
        Ok(Self::Live(state, Travel::default()))
    }

    pub fn play(path: &Path, score: Score) -> Result<Self> {
        let mut player = Box::new(LiveDeckEngine::new());
        player.load_deck(
            Deck::One,
            LiveTrackLoad {
                track_id: 1,
                path: path.into(),
                bpm: score.bpm,
                duration_sec: score.duration,
                cue_sec: 0.,
                gain_linear: 1.,
            },
        )?;
        player.set_crossfader(0.);
        Ok(Self::File(player, score))
    }

    fn sample(&mut self, frame: &mut Frame) {
        match self {
            Self::Live(state, travel) => {
                if let Some(feed) = state.lock().unwrap().as_ref() {
                    feed.sample(frame, travel);
                }
            }
            Self::File(player, score) => {
                let deck = player.snapshot().decks[0];
                let moment = score.at(deck.position_sec);
                frame[0][3] = moment.clock[3];
                place(frame, 0, score, moment, 1., [1.; 3], 0.);
            }
        }
    }
}

struct Show {
    source: Source,
    program: String,
    display: Option<(Arc<Window>, Renderer)>,
    error: Option<anyhow::Error>,
    last_frame: Option<Frame>,
}

impl ApplicationHandler for Show {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.display.is_some() {
            return;
        }
        let open = || -> Result<_> {
            let attrs = Window::default_attributes()
                .with_title("Headroom AV")
                .with_inner_size(winit::dpi::PhysicalSize::new(1280, 720));
            let window = Arc::new(event_loop.create_window(attrs)?);
            let render = Renderer::new(Some(window.clone()), &self.program)?;
            let size = window.inner_size();
            render.resize(size.width, size.height);
            Ok((window, render))
        };
        match open() {
            Ok(display) => {
                self.display = Some(display);
                if let Source::File(player, _) = &mut self.source {
                    player.set_playing(Deck::One, true);
                }
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some((window, render)) = &mut self.display else {
            return;
        };
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::KeyboardInput { event, .. }
                if event.state == ElementState::Pressed && !event.repeat =>
            {
                match event.logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    Key::Named(NamedKey::Space) => {
                        if let Source::File(player, _) = &mut self.source {
                            player.toggle_play(Deck::One);
                        }
                    }
                    Key::Named(NamedKey::F11) => window.set_fullscreen(
                        window
                            .fullscreen()
                            .is_none()
                            .then_some(Fullscreen::Borderless(None)),
                    ),
                    _ => {}
                }
            }
            WindowEvent::Resized(size) => {
                render.resize(size.width, size.height);
                self.last_frame = None;
                window.request_redraw();
            }
            WindowEvent::RedrawRequested => {
                let size = window.inner_size();
                if size.width == 0 || size.height == 0 {
                    return;
                }
                let mut frame = crate::EMPTY;
                frame[0] = [size.width as f32, size.height as f32, 0., 0.];
                self.source.sample(&mut frame);
                let presented = self.last_frame != Some(frame)
                    && match render.present(&frame) {
                        Ok(presented) => presented,
                        Err(error) => {
                            self.error = Some(error);
                            event_loop.exit();
                            return;
                        }
                    };
                if !presented {
                    event_loop.set_control_flow(winit::event_loop::ControlFlow::wait_duration(
                        Duration::from_millis(33),
                    ));
                    return;
                }
                self.last_frame = Some(frame);
                window.request_redraw();
            }
            _ => {}
        }
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: winit::event::StartCause) {
        if matches!(cause, winit::event::StartCause::ResumeTimeReached { .. })
            && let Some((window, _)) = &self.display
        {
            event_loop.set_control_flow(winit::event_loop::ControlFlow::Wait);
            window.request_redraw();
        }
    }
}

pub fn run(source: Source, program: String) -> Result<()> {
    let mut app = Show {
        source,
        program,
        display: None,
        error: None,
        last_frame: None,
    };
    EventLoop::new()?.run_app(&mut app)?;
    if let Some(e) = app.error {
        return Err(e);
    }
    Ok(())
}
