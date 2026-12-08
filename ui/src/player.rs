use std::time::Duration;

use rune::{Color, El, TextStyle, Tx, Waker, col, el, row, text};
use rune_kit::{Button, ControlSize, Kit, Slider};
use rune_media::{Player, PlayerState};

use dj_backend::{Backend, Id, loudness_gain::AutoGain};

use crate::{
    ACCENT, CONTROL, HIGHLIGHT, INK, LINE, MUTED, PANEL_BOT, PANEL_TOP, RAISED, SECONDARY,
    SURFACE, State, clickable, keys, kit,
};

pub struct Preview {
    pub waker: Option<Waker>,
    pub id: Option<Id>,
    clip: Option<Player>,
    volume: f32,
    auto_gain: bool,
    track_gain: AutoGain,
    status: Option<PlayerState>,
    position: f64,
    duration: f64,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            waker: None,
            id: None,
            clip: None,
            volume: 0.8,
            auto_gain: true,
            track_gain: AutoGain::UNITY,
            status: None,
            position: 0.0,
            duration: 0.0,
        }
    }
}

impl Preview {
    fn effective_volume(&self) -> f32 {
        self.track_gain.for_unit_fader(self.volume, self.auto_gain)
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
        if let Some(clip) = &self.clip {
            clip.set_volume(self.effective_volume());
        }
    }

    pub fn toggle_auto_gain(&mut self) {
        self.auto_gain = !self.auto_gain;
        if let Some(clip) = &self.clip {
            clip.set_volume(self.effective_volume());
        }
    }

    pub fn pause(&mut self) {
        if let Some(clip) = &self.clip {
            clip.pause();
        }
    }

    pub fn play(&mut self, id: Id, backend: Option<&Backend>) {
        let Some(path) = backend.and_then(|backend| backend.audio_path(id)) else {
            self.id = None;
            self.clip = None;
            self.position = 0.0;
            self.duration = 0.0;
            self.track_gain = AutoGain::UNITY;
            self.status = Some(PlayerState::Failed("Audio file unavailable".into()));
            return;
        };
        let loudness = backend.and_then(|b| b.track_loudness(id).ok().flatten());
        self.track_gain = AutoGain::compute(loudness);
        let clip = Player::audio(path);
        if let Some(waker) = &self.waker {
            clip.set_waker(waker.clone());
        }
        clip.set_volume(self.effective_volume());
        clip.play();
        self.id = Some(id);
        self.position = 0.0;
        self.duration = 0.0;
        self.status = Some(PlayerState::Loading);
        self.clip = Some(clip);
    }

    pub fn is_playing(&self, id: Id) -> bool {
        self.id == Some(id) && self.clip.as_ref().is_some_and(Player::is_playing)
    }

    pub fn play_or_toggle(&mut self, id: Id, backend: Option<&Backend>) {
        if self.id == Some(id) {
            self.toggle();
        } else {
            self.play(id, backend);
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

    fn seek_fraction(&mut self, fraction: f64) {
        if self.duration > 0.0 {
            let target = fraction.clamp(0.0, 1.0) * self.duration;
            self.position = target;
            if let Some(clip) = &self.clip {
                clip.seek(target);
            }
        }
    }

    pub fn poll(&mut self, tx: &mut Tx) -> bool {
        let Some(clip) = &self.clip else { return false };
        if clip.is_playing() || clip.is_seeking() {
            tx.wake_after(Duration::from_millis(80));
        }
        let status = Some(clip.state());
        let duration = clip.duration().unwrap_or(0.0);
        let position = clip.time();
        let changed = self.status != status
            || self.duration != duration
            || (self.position - position).abs() > 0.04;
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

fn step_neighbor(s: &mut State, delta: isize) {
    let next = s
        .data
        .as_ref()
        .and_then(|data| s.library.step_track(s.player.id, delta, data));
    if let Some(id) = next {
        s.player.play(id, s.backend.as_deref());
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
    let idle = p.id.is_none();
    let facts = p.id.and_then(|id| s.facts.get(&id));
    let duration = if p.duration > 0.0 {
        p.duration
    } else {
        track.and_then(|t| t.duration).unwrap_or(0.0)
    };
    let progress = if duration > 0.0 {
        (p.position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let mut now = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(label)
            .font(TextStyle::new(14.0, 650.0))
            .color(if idle { MUTED } else { INK })
            .truncate(),
    );
    if let Some(track) = track {
        now = now.child(
            text(track.artist.as_deref().unwrap_or("Unknown artist"))
                .font(TextStyle::new(12.0, 500.0))
                .color(MUTED)
                .truncate(),
        );
    }
    let playing_info = row()
        .center_y()
        .gap(12.0)
        .w(248.0)
        .min_w(0.0)
        .child(track.map_or_else(
            || {
                el().size(48.0, 48.0)
                    .radius(7.0)
                    .fill(CONTROL)
                    .border_gradient(1.0, HIGHLIGHT, LINE)
            },
            |t| {
                el().size(48.0, 48.0)
                    .radius(7.0)
                    .shadow(3.0, 10.0, Color::BLACK.alpha(0.5))
                    .child(kit::cover(s, t.id, 48.0))
            },
        ))
        .child(now);

    let toggle_label = if playing {
        "Pause preview"
    } else {
        "Play preview"
    };
    let play_icon = if playing { "pause" } else { "play" };
    let toggle = if idle {
        el().role("button")
            .label(toggle_label)
            .disabled(true)
            .key("preview-toggle")
            .size(46.0, 46.0)
            .radius(23.0)
            .fill(CONTROL)
            .border_gradient(1.0, HIGHLIGHT, LINE)
            .center()
            .child(kit::icon(play_icon, 18.0, MUTED))
    } else {
        Button::new(toggle_label)
            .label_with(move |_, _| kit::icon(play_icon, 18.0, INK))
            .on_press(|s: &mut State| s.player.toggle())
            .build(k)
            .key("preview-toggle")
            .size(46.0, 46.0)
            .radius(23.0)
            .fill(CONTROL)
            .gradient(
                Color {
                    r: 0.045,
                    g: 0.046,
                    b: 0.056,
                    a: 1.0,
                },
                RAISED,
            )
            .border_gradient(1.0, Color::WHITE.alpha(0.22), Color::BLACK.alpha(0.4))
            .shadow(4.0, 12.0, Color::BLACK.alpha(0.6))
            .press_scale(0.95)
    };

    let skip_btn = |icon_name: &'static str, name: &'static str, key: &'static str, delta: isize| {
        clickable(
            el().size(32.0, 32.0)
                .radius(8.0)
                .center()
                .hover_fill(CONTROL)
                .press_scale(0.95)
                .child(kit::icon(icon_name, 16.0, SECONDARY)),
            name,
            key,
            move |s| step_neighbor(s, delta),
        )
    };

    let bpm_text = keys::bpm(facts.and_then(|f| f.bpm));
    let readout = row()
        .center_y()
        .gap(14.0)
        .child(
            col()
                .gap(1.0)
                .child(
                    text(bpm_text)
                        .font(TextStyle::new(18.0, 650.0).features("'tnum' 1"))
                        .color(if idle { MUTED } else { ACCENT })
                        .text_shadow(0.0, 0.0, 10.0, ACCENT.alpha(0.45)),
                )
                .child(text("BPM").font(TextStyle::new(10.0, 600.0)).color(MUTED)),
        )
        .child(
            col()
                .gap(2.0)
                .child(kit::key_badge(facts.and_then(|f| f.key.as_deref()), true))
                .child(text("KEY").font(TextStyle::new(10.0, 600.0)).color(MUTED)),
        );

    let wave_view = match p.id.and_then(|id| s.overviews.get(&id)).cloned() {
        Some(rgb) => kit::waveform_canvas(rgb, Some(progress), true)
            .w_full()
            .h_full(),
        None => el()
            .w_full()
            .h_full()
            .center_y()
            .child(
                el().w_full()
                    .h(4.0)
                    .radius(4.0)
                    .fill(CONTROL)
                    .child(if !idle && progress > 0.0 {
                        el().h(4.0)
                            .w(progress * 100.0)
                            .radius(4.0)
                            .fill(ACCENT)
                    } else {
                        el()
                    }),
            ),
    };

    let waveform_slot = el()
        .key("seek-slot")
        .grow(1.0)
        .min_w(0.0)
        .h(52.0)
        .radius(8.0)
        .fill(SURFACE)
        .border(1.0, LINE)
        .px(6.0)
        .py(4.0)
        .child(wave_view)
        .on_drag(|s: &mut State, drag, _| {
            if !drag.cancelled() && drag.w > 0.0 {
                s.player.seek_fraction(f64::from(drag.x / drag.w));
            }
        });

    let mut volume_style = k.clone();
    volume_style.c.knob = ACCENT;
    volume_style.c.layer_03 = CONTROL;
    let volume = Slider::new("preview-volume", p.volume)
        .label("Preview volume")
        .hide_label()
        .range(0.0..=1.0)
        .step(0.01)
        .width(120.0)
        .control_size(ControlSize::Small)
        .on_change(|s: &mut State, volume, _| {
            s.player.set_volume(volume);
        })
        .build(&volume_style);

    let gain_label = if !p.auto_gain {
        "TRIM OFF".to_owned()
    } else if idle {
        "AUTO".to_owned()
    } else {
        p.track_gain.format_db()
    };
    let auto_gain_pill = clickable(
        el().px(7.0)
            .py(3.0)
            .radius(5.0)
            .fill(if p.auto_gain { CONTROL } else { SURFACE })
            .border(1.0, if p.auto_gain { HIGHLIGHT } else { LINE })
            .child(
                text(gain_label)
                    .font(TextStyle::new(10.5, 650.0).features("'tnum' 1"))
                    .color(if p.auto_gain { SECONDARY } else { MUTED }),
            ),
        "Toggle auto-gain leveling",
        "preview-auto-gain",
        |s| s.player.toggle_auto_gain(),
    );

    let mut player = row()
        .key("player")
        .h(80.0)
        .fill(PANEL_BOT)
        .gradient(PANEL_TOP, PANEL_BOT)
        .border_sides([1.0, 0.0, 0.0, 0.0], HIGHLIGHT)
        .pl(16.0)
        .pr(20.0)
        .gap(18.0)
        .center_y()
        .child(playing_info)
        .child(
            row()
                .center_y()
                .gap(6.0)
                .child(skip_btn("skipBack", "Previous track", "preview-prev", -1))
                .child(toggle)
                .child(skip_btn("skipFwd", "Next track", "preview-next", 1)),
        )
        .child(readout)
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(10.0)
                .center_y()
                .child(
                    text(time(p.position))
                        .font(TextStyle::new(12.0, 550.0).features("'tnum' 1"))
                        .color(SECONDARY)
                        .w(36.0),
                )
                .child(waveform_slot)
                .child(
                    text(time(duration))
                        .font(TextStyle::new(12.0, 550.0).features("'tnum' 1"))
                        .color(MUTED)
                        .w(36.0),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(auto_gain_pill)
                .child(kit::icon("volume", 16.0, MUTED))
                .child(volume),
        );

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
