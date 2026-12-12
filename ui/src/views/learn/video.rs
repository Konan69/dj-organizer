use std::io::{Read, Seek, SeekFrom};
use std::time::Duration;

use audio::{ClipPlan, MixPlan, StudioEngine};
use backend::{lessons::VideoClip, loudness_gain::AutoGain};
use rune::{Color, El, Image, Pixels, SurfaceFit, TextStyle, Tx, el, row, text};

use super::{SelectedItem, clock, practise};
use crate::{INK, State, Tab, clickable, kit};

#[derive(Default)]
pub(super) struct Player {
    request: u64,
    loading: bool,
    pub(super) clip: Option<VideoClip>,
    frame: Option<(u64, Pixels)>,
}

impl Player {
    pub(super) fn clear(&mut self) {
        *self = Self { request: self.request + 1, ..Self::default() };
    }
}

pub(super) fn poster(s: &State, id: &str, width: f32, height: f32) -> El {
    let id = id.to_owned();
    let mut tile = el().size(width, height).clip_rounded(6.0).fill(crate::CONTROL);
    match s.learn.images.get(&id) {
        Some(Some(image)) => tile = tile.pixels_fit(image.pixels(), SurfaceFit::Fill),
        Some(None) => {}
        None => {
            tile = tile.on_layout(move |s: &mut State, _| {
                if s.learn.images.contains_key(&id) {
                    return;
                }
                let Some(cache) = s.covers.cache.clone() else { return };
                let key = id.clone();
                s.learn.images.insert(key.clone(), None);
                let request = id.clone();
                s.request(
                    move |backend| {
                        let image = cache.load(backend.learn_thumbnail(&request)?);
                        image.wait().map_err(|e| anyhow::anyhow!("{e}"))?;
                        Ok(image)
                    },
                    move |s, result: Result<Image, String>| {
                        s.learn.images.insert(key, result.ok());
                    },
                );
            });
        }
    }
    tile
}

pub(super) fn cancel(s: &mut State) {
    s.learn.playback = None;
    s.learn.video.clear();
}

pub(super) fn play(s: &mut State, id: &str, seconds: u64) {
    if s.learn.video.loading {
        cancel(s);
        return;
    }
    if let Some(engine) = &mut s.learn.playback
        && engine.playing()
    {
        engine.pause();
        return;
    }
    if practise::recording_secs(s).is_some() || practise::decks_context(s).iter().flatten().any(|d| d.playing) {
        s.notice = Some("Pause the decks before watching a clip.".into());
        return;
    }
    if let Some(clip) = &s.learn.video.clip
        && let Some(engine) = &mut s.learn.playback
    {
        let pos = engine.position();
        engine.play(if pos >= clip.count as f64 / VideoClip::FPS as f64 - 0.05 { 0.0 } else { pos });
        return;
    }
    cancel(s);
    let key = s.learn.video.request;
    let vid = id.to_owned();
    s.learn.video.loading = true;
    s.request(
        move |_| VideoClip::fetch(&vid, seconds),
        move |s, result| {
            if s.learn.video.request != key {
                return;
            }
            s.learn.video.loading = false;
            if s.tab != Tab::Learn || !s.learn.game.study || s.learn.takes {
                return;
            }
            match result {
                Err(e) => s.notice = Some(e),
                Ok(clip) => {
                    if practise::recording_secs(s).is_some()
                        || practise::decks_context(s).iter().flatten().any(|d| d.playing)
                    {
                        return;
                    }
                    s.player.pause();
                    let mut engine = StudioEngine::new();
                    engine.load(MixPlan {
                        clips: vec![ClipPlan {
                            track: 0,
                            path: clip.audio(),
                            start: 0.0,
                            end: clip.count as f64 / VideoClip::FPS as f64,
                            source_start: 0.0,
                            rate: 1.0,
                            bpm: None,
                            gain: AutoGain::UNITY,
                        }],
                        ..MixPlan::default()
                    });
                    engine.play(0.0);
                    s.learn.video.clip = Some(clip);
                    s.learn.playback = Some(engine);
                }
            }
        },
    );
}

pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let v = &mut s.learn.video;
    if s.tab != Tab::Learn {
        if v.loading || v.clip.is_some() {
            v.clear();
        }
        return false;
    }
    let (Some(clip), Some(player)) = (&mut v.clip, &s.learn.playback) else { return false };
    if let Some(issue) = player.issue() {
        s.notice = Some(issue);
        cancel(s);
        return true;
    }
    let sec = player.position();
    if player.playing() {
        tx.wake_after(Duration::from_millis(40));
    }
    let index = ((sec * VideoClip::FPS as f64) as u64).min(clip.count - 1);
    if v.frame.as_ref().is_some_and(|(i, _)| *i == index) {
        return false;
    }
    let mut data = vec![0; VideoClip::BYTES as usize];
    if clip
        .frames
        .seek(SeekFrom::Start(index * VideoClip::BYTES))
        .and_then(|_| clip.frames.read_exact(&mut data))
        .is_err()
    {
        s.notice = Some("Could not read this clip. Try reopening it.".into());
        cancel(s);
    } else {
        v.frame = Some((index, Pixels::from_rgba(VideoClip::WIDTH, VideoClip::HEIGHT, data)));
        s.learn.video_position = rune::TextEdit::new(clock(clip.start + sec as u64));
    }
    true
}

pub(super) fn watch(s: &State, id: &str, at: u64, width:f32) -> El {
    let height = width * 9.0 / 16.0;
    let vid = id.to_owned();
    let player = &s.learn.video;
    let playing = s.learn.playback.as_ref().is_some_and(StudioEngine::playing);
    let label = if player.loading {
        "Cancel loading"
    } else if playing {
        "Pause"
    } else if player.clip.is_some() {
        "Play"
    } else {
        "Watch clip"
    };
    let mut screen = el().size(width, height).clip_rounded(8.0).fill(Color::BLACK);
    if let Some((_, pixels)) = &player.frame {
        screen = screen.pixels_fit(pixels, SurfaceFit::Fit);
    } else {
        screen = screen.child(poster(s, id, width, height));
    }
    let button = row()
        .h(34.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(5.0)
        .fill(Color::BLACK.alpha(0.84))
        .child(kit::icon(
            if player.loading {
                "x"
            } else if playing {
                "pause"
            } else {
                "play"
            },
            16.0,
            INK,
        ))
        .child(
            text(if player.loading { "Loading clip…".to_string() } else { format!("{label}   {}", clock(at)) })
                .font(TextStyle::new(13.0, 650.0).features("'tnum' 1"))
                .color(INK),
        );
    clickable(screen.child(button.pin(Some(12.0), None, None, Some(12.0))), label, "watch-clip", move |s| {
        play(s, &vid, at)
    })
}

pub(super) fn select_moment(s: &mut State, second: u64) {
    if let Some(clip) = s.learn.video.clip.as_ref()
        && let Some(engine) = &mut s.learn.playback
        && second >= clip.start
        && second < clip.start + clip.count / VideoClip::FPS
    {
        engine.seek((second - clip.start) as f64);
    } else if matches!(s.learn.selected, Some(SelectedItem::Video(_))) {
        cancel(s);
    }
    s.learn.video_position = rune::TextEdit::new(clock(second));
}
