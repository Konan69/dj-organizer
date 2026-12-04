use std::time::Duration;

use rune::{El, Tx, Waker, col, el, row, text};
use rune_kit::{Button, Kit, Slider};
use rune_media::{Player, PlayerState};

use crate::{CONTROL, INK, MUTED, SURFACE, State, api, keys};

pub struct Preview {
    pub waker: Option<Waker>,
    pub id: Option<api::Id>,
    clip: Option<Player>,
    volume: f32,
    status: Option<PlayerState>,
    position: f64,
    duration: f64,
    seek_width: f32,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            waker: None,
            id: None,
            clip: None,
            volume: 0.8,
            status: None,
            position: 0.0,
            duration: 0.0,
            seek_width: 180.0,
        }
    }
}

impl Preview {
    pub fn play(&mut self, id: api::Id) {
        let clip = Player::audio(format!("{}/audio/{id}", api::ROOT));
        if let Some(waker) = &self.waker {
            clip.set_waker(waker.clone());
        }
        clip.set_volume(self.volume);
        clip.play();
        self.id = Some(id);
        self.position = 0.0;
        self.duration = 0.0;
        self.status = Some(PlayerState::Loading);
        self.clip = Some(clip);
    }

    pub fn is_playing(&self, id: api::Id) -> bool {
        self.id == Some(id) && self.clip.as_ref().is_some_and(Player::is_playing)
    }

    pub fn play_or_toggle(&mut self, id: api::Id) {
        if self.id == Some(id) {
            self.toggle();
        } else {
            self.play(id);
        }
    }

    fn toggle(&mut self) {
        if let Some(clip) = &self.clip {
            if clip.is_playing() {
                clip.pause();
            } else {
                clip.play();
            }
        }
    }

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let Some(clip) = &self.clip else { return false };
        if clip.is_playing() || clip.is_seeking() {
            tx.wake_after(Duration::from_millis(100));
        }
        let status = Some(clip.state());
        let duration = clip.duration().unwrap_or(0.0);
        let position = clip.time();
        let changed = self.status != status
            || self.duration != duration
            || (self.position - position).abs() > 0.05;
        if changed {
            self.status = status;
            self.duration = duration;
            self.position = position;
        }
        changed
    }
}

pub fn time(seconds: f64) -> String {
    if seconds > 0.0 {
        let seconds = seconds as u64;
        format!("{}:{:02}", seconds / 60, seconds % 60)
    } else {
        "—".into()
    }
}

pub fn view(s: &State, k: &Kit) -> El {
    let p = &s.player;
    let track = s
        .data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| Some(t.id) == p.id));
    let label = track.map_or("Nothing playing", |t| t.name());
    let playing = p.id.is_some_and(|id| p.is_playing(id));
    let mut now = col()
        .grow(1.0)
        .min_w(0.0)
        .child(text(label).color(INK).truncate());
    if let Some(track) = track {
        now = now.child(
            text(track.artist.as_deref().unwrap_or("Unknown artist"))
                .font(k.ty.text_small)
                .color(MUTED)
                .truncate(),
        );
    }
    let facts = p.id.and_then(|id| s.facts.get(&id));
    let mut playing_info = row()
        .center_y()
        .gap(10.0)
        .w(280.0)
        .min_w(0.0)
        .child(el().size(44.0, 44.0).radius(6.0).fill(CONTROL))
        .child(now);
    if let Some(facts) = facts {
        if let Some(key) = keys::parse(facts.key.as_deref()) {
            playing_info = playing_info.child(text(key.label()).color(key.color()));
        }
        if let Some(bpm) = facts.bpm {
            playing_info = playing_info.child(text(format!("{bpm} BPM")).color(MUTED));
        }
    }

    let duration = p.duration;
    let seek = Slider::new("preview-position", p.position as f32)
        .label("Preview position")
        .hide_label()
        .range(0.0..=duration.max(1.0) as f32)
        .width(p.seek_width)
        .disabled(duration <= 0.0)
        .step(5.0)
        .on_change(|s: &mut State, value, commit| {
            if commit && s.player.duration > 0.0 {
                if let Some(clip) = &s.player.clip {
                    clip.seek(value as f64);
                }
            }
        })
        .build(k);
    let volume = Slider::new("preview-volume", p.volume)
        .label("Preview volume")
        .hide_label()
        .range(0.0..=1.0)
        .step(0.01)
        .width(86.0)
        .on_change(|s: &mut State, volume, _| {
            s.player.volume = volume;
            if let Some(clip) = &s.player.clip {
                clip.set_volume(volume);
            }
        })
        .build(k);
    let toggle_label = if playing {
        "Pause preview"
    } else {
        "Play preview"
    };
    let play_icon = if playing { "Ⅱ" } else { "▶" };
    let idle = p.id.is_none();
    let toggle = Button::new(toggle_label)
        .label_with(move |font, _| {
            text(play_icon)
                .font(font)
                .color(if idle { MUTED } else { SURFACE })
        })
        .disabled(idle)
        .on_press(|s: &mut State| s.player.toggle())
        .build(k)
        .key("preview-toggle")
        .size(44.0, 44.0)
        .radius(22.0)
        .fill(if idle { CONTROL } else { INK });
    let mut player = row()
        .key("player")
        .h(72.0)
        .fill(SURFACE)
        .px(16.0)
        .gap(14.0)
        .center_y()
        .child(playing_info)
        .child(toggle)
        .child(text(time(p.position)).font(k.ty.mono).color(MUTED))
        .child(
            row()
                .key("seek-slot")
                .grow(1.0)
                .min_w(0.0)
                .clip_soft(0.0)
                .on_layout(|s: &mut State, [_, _, width, _]| s.player.seek_width = width)
                .child(seek),
        )
        .child(text(time(duration)).font(k.ty.mono).color(MUTED))
        .child(text("Volume").font(k.ty.text_small).color(MUTED))
        .child(volume);
    if let Some(PlayerState::Failed(error)) = &p.status {
        player = player.child(
            text(error)
                .font(k.ty.text_small)
                .color(k.c.danger.fg)
                .w(150.0)
                .truncate(),
        );
    }
    player
}
