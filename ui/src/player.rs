use std::sync::Arc;
use std::time::Duration;

use midi::Deck;
use backend::analysis::{Analysis, AnalysisBands, Cue, CueKind};
use backend::{Backend, Id, loudness_gain::AutoGain};
use rune::{Color, El, ScrollSpec, TextStyle, Tx, Waker, col, el, row, text};
use rune_kit::{Button, ControlSize, Kit, Slider};
use rune_media::{Player, PlayerState};

use crate::views::{practise, set};
use crate::{
    ACCENT, BG, CONTROL, HIGHLIGHT, INK, LINE, MUTED, RAISED, SECONDARY,
    SURFACE, State, button, clickable, keys, kit,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RepeatMode {
    #[default]
    Off,
    All,
    One,
}

impl RepeatMode {
    fn next(self) -> Self {
        match self {
            Self::Off => Self::All,
            Self::All => Self::One,
            Self::One => Self::Off,
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::One => "repeatOne",
            Self::Off | Self::All => "repeat",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Off => "Repeat off",
            Self::All => "Repeat all",
            Self::One => "Repeat one",
        }
    }
}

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
    pub expanded: bool,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub queue: Vec<Id>,
    history: Vec<Id>,
    shuffle_step: u64,
    ended_handled: bool,
    analysis: Option<(Id, Arc<Analysis>)>,
    analysis_loading: Option<Id>,
    smoke: [rune::Live<[f32; 4]>; 9],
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
            expanded: false,
            shuffle: false,
            repeat: RepeatMode::Off,
            queue: Vec::new(),
            history: Vec::new(),
            shuffle_step: 1,
            ended_handled: false,
            analysis: None,
            analysis_loading: None,
            smoke: std::array::from_fn(|_| rune::Live::new([0.0; 4])),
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

    pub fn toggle_shuffle(&mut self) {
        self.shuffle = !self.shuffle;
    }

    pub fn cycle_repeat(&mut self) {
        self.repeat = self.repeat.next();
    }

    pub fn toggle_expanded(&mut self) {
        self.expanded = !self.expanded;
    }

    pub fn close_expanded(&mut self) -> bool {
        std::mem::take(&mut self.expanded)
    }

    pub fn enqueue(&mut self, ids: &[Id]) {
        for &id in ids {
            self.queue.push(id);
        }
    }

    pub fn remove_queued(&mut self, index: usize) {
        if index < self.queue.len() {
            self.queue.remove(index);
        }
    }

    pub fn clear_queue(&mut self) {
        self.queue.clear();
    }

    pub fn invalidate_analysis(&mut self, tracks: &[Id]) {
        if tracks.is_empty()
            || self
                .analysis
                .as_ref()
                .is_some_and(|(id, _)| tracks.contains(id))
        {
            self.analysis = None;
            self.analysis_loading = None;
        }
    }

    pub fn pause(&mut self) {
        if let Some(clip) = &self.clip {
            clip.pause();
        }
    }

    pub fn play(&mut self, id: Id, backend: Option<&Backend>) {
        if let Some(prev) = self.id
            && prev != id
            && self.history.last() != Some(&prev)
        {
            self.history.push(prev);
            if self.history.len() > 64 {
                self.history.remove(0);
            }
        }
        self.start_track(id, backend);
    }

    fn start_track(&mut self, id: Id, backend: Option<&Backend>) {
        self.ended_handled = false;
        if self.analysis.as_ref().is_some_and(|(cached, _)| *cached != id) {
            self.analysis = None;
            self.analysis_loading = None;
        }
        let Some(path) = backend.and_then(|backend| backend.audio_path(id)) else {
            self.id = Some(id);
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

    pub fn toggle(&mut self) {
        if let Some(clip) = &self.clip {
            if clip.is_playing() {
                clip.pause();
            } else {
                if self.status == Some(PlayerState::Ended) {
                    clip.seek(0.0);
                    self.position = 0.0;
                    self.ended_handled = false;
                }
                clip.play();
            }
        }
    }

    pub fn seek_seconds(&mut self, seconds: f64) {
        let clamped = if self.duration > 0.0 {
            seconds.clamp(0.0, self.duration)
        } else {
            seconds.max(0.0)
        };
        self.position = clamped;
        self.ended_handled = false;
        if let Some(clip) = &self.clip {
            clip.seek(clamped);
            if !clip.is_playing() {
                clip.play();
            }
        }
    }

    fn seek_fraction(&mut self, fraction: f64) {
        if self.duration > 0.0 {
            let target = fraction.clamp(0.0, 1.0) * self.duration;
            self.position = target;
            self.ended_handled = false;
            if let Some(clip) = &self.clip {
                clip.seek(target);
            }
        }
    }

    fn poll_clip(&mut self, tx: &mut Tx) -> (bool, bool) {
        let Some(clip) = &self.clip else {
            return (false, false);
        };
        if clip.is_playing() || clip.is_seeking() {
            tx.wake_after(Duration::from_millis(80));
        }
        let status = Some(clip.state());
        let duration = clip.duration().unwrap_or(0.0);
        let position = clip.time();
        if clip.is_playing() && let Some((id, analysis)) = &self.analysis
            && self.id == Some(*id) && let Some(bands) = &analysis.bands
        {
            for (i, sample) in self.smoke.iter().enumerate() {
                sample.set(smoke_sample(bands, position - 0.065 * i as f64));
            }
        }
        let changed = self.status != status
            || self.duration != duration
            || (self.position - position).abs() > 0.04;
        if changed {
            self.status = status.clone();
            self.duration = duration;
            self.position = position;
        }
        let just_ended = status == Some(PlayerState::Ended) && !self.ended_handled;
        if just_ended {
            self.ended_handled = true;
        }
        (changed, just_ended)
    }

    fn next_queued(&mut self) -> Option<Id> {
        if self.queue.is_empty() {
            None
        } else {
            Some(self.queue.remove(0))
        }
    }
}

pub fn poll_state(s: &mut State, tx: &mut Tx) -> bool {
    let (mut changed, just_ended) = s.player.poll_clip(tx);
    if just_ended {
        match s.player.repeat {
            RepeatMode::One => {
                if let Some(id) = s.player.id {
                    s.player.start_track(id, s.backend.as_deref());
                    changed = true;
                }
            }
            RepeatMode::All | RepeatMode::Off => {
                if advance_auto(s) {
                    changed = true;
                }
            }
        }
    }
    ensure_analysis_loaded(s);
    changed
}

fn ensure_analysis_loaded(s: &mut State) {
    let Some(id) = s.player.id else {
        return;
    };
    if s.player.analysis.as_ref().is_some_and(|(cached, _)| *cached == id)
        || s.player.analysis_loading == Some(id)
    {
        return;
    }
    s.player.analysis_loading = Some(id);
    s.request(
        move |backend| backend.analysis(id),
        move |s, result| {
            if s.player.analysis_loading == Some(id) {
                s.player.analysis_loading = None;
            }
            if s.player.id == Some(id)
                && let Ok(analysis) = result
            {
                s.player.analysis = Some((id, Arc::new(analysis)));
            }
        },
    );
}

fn pick_next_from_library(s: &mut State, wrap: bool) -> Option<Id> {
    let data = s.data.as_ref()?;
    if s.player.shuffle {
        s.player.shuffle_step = s.player.shuffle_step.wrapping_add(1);
        return s
            .library
            .shuffled_track(s.player.id, s.player.shuffle_step, data);
    }
    if wrap {
        return s.library.step_track(s.player.id, 1, data);
    }
    s.library
        .upcoming_tracks(s.player.id, 1, data)
        .into_iter()
        .next()
}

fn advance_auto(s: &mut State) -> bool {
    if let Some(next) = s.player.next_queued() {
        s.player.play(next, s.backend.as_deref());
        return true;
    }
    let wrap = s.player.repeat == RepeatMode::All;
    if let Some(next) = pick_next_from_library(s, wrap) {
        s.player.play(next, s.backend.as_deref());
        return true;
    }
    false
}

pub fn next_track(s: &mut State) {
    if let Some(next) = s.player.next_queued() {
        s.player.play(next, s.backend.as_deref());
        return;
    }
    if let Some(next) = pick_next_from_library(s, true) {
        s.player.play(next, s.backend.as_deref());
    }
}

pub fn prev_track(s: &mut State) {
    if s.player.position > 3.0 {
        s.player.seek_seconds(0.0);
        return;
    }
    if let Some(prev) = s.player.history.pop() {
        s.player.start_track(prev, s.backend.as_deref());
        return;
    }
    let prev = s
        .data
        .as_ref()
        .and_then(|data| s.library.step_track(s.player.id, -1, data));
    if let Some(id) = prev {
        s.player.start_track(id, s.backend.as_deref());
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

fn icon_toggle_btn(
    icon_name: &'static str,
    name: &'static str,
    key: &'static str,
    active: bool,
    tint: Color,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    clickable(
        el().size(30.0, 30.0)
            .radius(8.0)
            .center()
            .fill(if active {
                tint.alpha(0.18)
            } else {
                Color::TRANSPARENT
            })
            .hover_fill(CONTROL)
            .press_scale(0.95)
            .child(kit::icon(
                icon_name,
                15.0,
                if active { tint } else { MUTED },
            )),
        name,
        key,
        on_press,
    )
}

fn high_res_wave(analysis: &Analysis, bins: usize) -> Option<Arc<Vec<[u8; 3]>>> {
    let bands = analysis.bands.as_ref()?;
    let len = bands.low.len().min(bands.mid.len()).min(bands.high.len());
    if len == 0 || bins == 0 {
        return None;
    }
    let scale = |v: f32| ((v * 2.55).round().clamp(0.0, 255.0)) as u8;
    let rgb: Vec<[u8; 3]> = (0..bins)
        .map(|i| {
            let start = i * len / bins;
            let end = ((i + 1) * len / bins).max(start + 1).min(len);
            [&bands.low, &bands.mid, &bands.high].map(|band| {
                let sum = band[start..end].iter().map(|v| v * v).sum::<f32>();
                scale((sum / (end - start) as f32).sqrt())
            })
        })
        .collect();
    Some(Arc::new(rgb))
}

fn cue_slot_label(cue: &Cue, fallback_idx: usize) -> String {
    let prefix = match (cue.kind, cue.index) {
        (CueKind::Hot, Some(slot)) if slot < 8 => {
            char::from(b'A' + slot).to_string()
        }
        (CueKind::Memory, _) => format!("M{}", fallback_idx + 1),
        _ => format!("{}", fallback_idx + 1),
    };
    let name = cue.label.trim();
    if name.is_empty() || name == "CUE(Auto)" {
        format!("{prefix} · {}", time(cue.time))
    } else {
        format!("{prefix} · {name} · {}", time(cue.time))
    }
}

fn smoke_sample(bands: &AnalysisBands, time: f64) -> [f32; 4] {
    if time < 0.0 || bands.rate <= 0.0 { return [0.0; 4]; }
    let frame = time * bands.rate;
    let i = frame as usize;
    let attack = |band: &[f32], release: f32| {
        let at = |end: usize| {
            let mut peak = 0.0_f32;
            for j in end.saturating_sub((release * bands.rate as f32) as usize)..=end {
                let Some(&level) = band.get(j) else { continue };
                let prev = j.checked_sub(1).map_or(0.0, |n| band[n]);
                let age = (end - j) as f32 / bands.rate as f32;
                peak = peak.max((level - prev) * (1.0 - age / release).max(0.0).powi(2));
            }
            (peak / 46.0).clamp(0.0, 1.0)
        };
        let a = at(i);
        a + (at(i + 1) - a) * frame.fract() as f32
    };
    let bass = bands.low.get(i.saturating_sub((bands.rate * 0.22) as usize)..=i)
        .map_or(0.0, |w| w.iter().sum::<f32>() / (w.len() as f32 * 100.0));
    [attack(&bands.low, 0.36), attack(&bands.mid, 0.24), attack(&bands.high, 0.18), bass]
}

pub(crate) fn backdrop(s: &State, motion: bool, artwork: Option<El>) -> El {
    static SMOKE: std::sync::LazyLock<rune::ShaderSpec> =
        std::sync::LazyLock::new(|| rune::ShaderSpec::new(include_str!("smoke.wgsl")));
    let p = &s.player;
    let tint = p.id.and_then(|id| s.covers.accent(id)).unwrap_or(ACCENT);
    let mut shader = rune::ElementShader::new(&*SMOKE).clock(motion)
        .uniform_color(tint).uniform_vec4([if artwork.is_some() { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0]);
    if motion && let Some((id, analysis)) = &p.analysis
        && p.is_playing(*id) && analysis.bands.is_some()
    {
        for sample in &p.smoke { shader = shader.live_vec4(sample); }
    }
    el().key("music-background").absolute(0.0, 0.0).w_full().h_full()
        .hover_passes_below().a11y_hidden().fill(BG)
        .gradient(tint.alpha(0.12), Color::TRANSPARENT)
        .children(artwork).shader(shader)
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
        let subtitle = track
            .artist
            .as_deref()
            .filter(|a| !a.trim().is_empty())
            .or_else(|| (!track.folder.is_empty()).then_some(track.folder.as_str()));
        if let Some(sub) = subtitle {
            now = now.child(
                text(sub)
                    .font(TextStyle::new(12.0, 500.0))
                    .color(SECONDARY)
                    .truncate(),
            );
        }
    }
    let playing_info = clickable(
        row()
            .center_y()
            .gap(12.0)
            .w(248.0).shrink()
            .min_w(0.0)
            .py(4.0)
            .px(4.0)
            .radius(8.0)
            .hover_fill(CONTROL.alpha(0.75))
            .child(track.map_or_else(
                || {
                    el().size(48.0, 48.0)
                        .radius(7.0)
                        .fill(CONTROL)
                        .center().child(kit::icon("logo", 20.0, MUTED))
                },
                |t| {
                    el().size(48.0, 48.0)
                        .radius(7.0)
                        .shadow(3.0, 10.0, Color::BLACK.alpha(0.5))
                        .child(kit::cover(s, t.id, 48.0))
                },
            ))
            .child(now),
        "Open expanded player",
        "player-open-expanded",
        |s| s.player.toggle_expanded(),
    );

    let toggle_label = if playing {
        "Pause preview"
    } else {
        "Play preview"
    };
    let play_icon = if playing { "pause" } else { "play" };
    let toggle = if idle && p.queue.is_empty() {
        el().role("button")
            .label(toggle_label)
            .disabled(true)
            .key("preview-toggle")
            .size(44.0, 44.0)
            .radius(22.0)
            .fill(CONTROL)
            .border_gradient(1.0, HIGHLIGHT, LINE)
            .center()
            .child(kit::icon(play_icon, 17.0, MUTED))
    } else {
        Button::new(toggle_label)
            .label_with(move |_, _| kit::icon(play_icon, 19.0, BG))
            .on_press(|s: &mut State| {
                if s.player.id.is_some() { s.player.toggle(); } else { next_track(s); }
            })
            .build(k)
            .key("preview-toggle")
            .size(44.0, 44.0)
            .radius(22.0)
            .fill(INK)
            .press_scale(0.95)
    };

    let skip_btn =
        |icon_name: &'static str, name: &'static str, key: &'static str, next: bool| {
            clickable(
                el().size(30.0, 30.0)
                    .radius(8.0)
                    .center()
                    .hover_fill(CONTROL)
                    .press_scale(0.95)
                    .child(kit::icon(icon_name, 15.0, SECONDARY)),
                name,
                key,
                move |s| {
                    if next {
                        next_track(s);
                    } else {
                        prev_track(s);
                    }
                },
            )
        };

    let bpm_text = keys::bpm(facts.and_then(|f| f.bpm));
    let readout = row()
        .center_y()
        .gap(12.0)
        .child(
            col()
                .items_center()
                .gap(1.0)
                .child(
                    text(bpm_text)
                        .font(TextStyle::new(17.0, 650.0).features("'tnum' 1"))
                        .color(if idle { MUTED } else { INK }),
                )
                .child(text("BPM").font(TextStyle::new(10.0, 600.0)).color(MUTED)),
        )
        .child(
            col()
                .items_center()
                .gap(2.0)
                .child(kit::key_badge(facts.and_then(|f| f.key.as_deref()), true))
                .child(text("KEY").font(TextStyle::new(10.0, 600.0)).color(MUTED)),
        );

    let bar_rgb = p
        .id
        .and_then(|id| p.analysis.as_ref().filter(|(aid, _)| *aid == id))
        .and_then(|(_, a)| high_res_wave(a, 320))
        .or_else(|| p.id.and_then(|id| s.overviews.get(&id).cloned()));
    let wave_view = match bar_rgb {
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
        .h(50.0)
        .radius(8.0)
        .fill(if idle { SURFACE } else { Color::BLACK })
        .border(1.0, if idle { Color::TRANSPARENT } else { LINE })
        .clip_rounded(8.0)
        .px(4.0)
        .py(3.0)
        .child(wave_view)
        .on_drag(|s: &mut State, drag, _| {
            if !drag.cancelled() && drag.w > 0.0 {
                s.player.seek_fraction(f64::from(drag.x / drag.w));
            }
        });

    let mut volume_style = k.clone();
    volume_style.c.knob = INK;
    volume_style.c.layer_03 = CONTROL;
    let volume = Slider::new("preview-volume", p.volume)
        .label("Preview volume")
        .hide_label()
        .range(0.0..=1.0)
        .step(0.01)
        .width(104.0)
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

    let expand_btn = clickable(
        row()
            .h(30.0)
            .px(8.0)
            .gap(5.0)
            .center_y()
            .radius(8.0)
            .fill(RAISED)
            .border(1.0, LINE)
            .hover_fill(CONTROL)
            .children((!p.queue.is_empty()).then(|| {
                text(p.queue.len().to_string())
                    .font(TextStyle::new(11.0, 700.0).features("'tnum' 1"))
                    .color(INK)
            }))
            .child(kit::icon(
                if p.expanded { "collapse" } else { "expand" },
                15.0,
                if p.expanded { INK } else { SECONDARY },
            )),
        if p.expanded {
            "Close expanded player"
        } else {
            "Expand player & queue"
        },
        "preview-expand",
        |s| s.player.toggle_expanded(),
    );

    let mut player = row()
        .key("player")
        .h(82.0)
        .fill(SURFACE.alpha(0.64))
        .radial_gradient([0.03, 0.5], [460.0, 190.0], [
            (0.0, p.id.and_then(|id| s.covers.accent(id)).unwrap_or(ACCENT).alpha(0.16)),
            (1.0, Color::TRANSPARENT),
        ])
        .border_sides([1.0, 0.0, 0.0, 0.0], LINE)
        .pl(14.0)
        .pr(18.0)
        .gap(14.0)
        .center_y()
        .child(playing_info)
        .child(
            row()
                .center_y()
                .gap(4.0)
                .child(icon_toggle_btn(
                    "shuffle",
                    "Toggle shuffle",
                    "preview-shuffle",
                    p.shuffle,
                    ACCENT,
                    |s| s.player.toggle_shuffle(),
                ))
                .child(skip_btn("skipBack", "Previous track", "preview-prev", false))
                .child(toggle)
                .child(skip_btn("skipFwd", "Next track", "preview-next", true))
                .child(icon_toggle_btn(
                    p.repeat.icon(),
                    p.repeat.label(),
                    "preview-repeat",
                    p.repeat != RepeatMode::Off,
                    ACCENT,
                    |s| s.player.cycle_repeat(),
                )),
        )
        .children((!idle).then_some(readout))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(if !idle && p.position == 0.0 { "0:00".into() } else { time(p.position) })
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
                .child(kit::icon("volume", 15.0, MUTED))
                .child(volume)
                .child(expand_btn),
        );

    if let Some(PlayerState::Failed(error)) = &p.status {
        player = player.child(
            text(error)
                .font(k.ty.text_small)
                .color(k.c.danger.fg)
                .w(144.0)
                .max_lines(3),
        );
    }
    player
}

pub fn expanded_view(s: &State, k: &Kit, (width, height): (f32, f32), motion: bool) -> Option<El> {
    if !s.player.expanded {
        return None;
    }
    let p = &s.player;
    let data = s.data.as_ref()?;
    let current_id = p.id;
    let track = current_id.and_then(|id| data.tracks.iter().find(|t| t.id == id));
    let facts = current_id.and_then(|id| s.facts.get(&id));
    let analysis = current_id
        .and_then(|id| p.analysis.as_ref().filter(|(aid, _)| *aid == id))
        .map(|(_, a)| a.clone());
    let playing = current_id.is_some_and(|id| p.is_playing(id));
    let idle = current_id.is_none();
    let duration = if p.duration > 0.0 {
        p.duration
    } else {
        track
            .and_then(|t| t.duration)
            .or_else(|| analysis.as_ref().map(|a| a.duration))
            .unwrap_or(0.0)
    };
    let progress = if duration > 0.0 {
        (p.position / duration).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let queue_width = (width * 0.27).clamp(280.0, 400.0);
    let stage_width = width - queue_width;
    let inset = (stage_width * 0.04).clamp(24.0, 48.0);
    let mut header_actions = row().center_y().gap(8.0).flex_wrap();
    if let Some(id) = current_id {
        let in_set = set::contains_track(s, id);
        header_actions = header_actions
            .child(button("Deck 1", "now-load-deck-1", k, move |s| {
                s.player.pause();
                s.player.expanded = false;
                practise::load_and_open(s, Deck::One, id, None);
            }).h(32.0))
            .child(button("Deck 2", "now-load-deck-2", k, move |s| {
                s.player.pause();
                s.player.expanded = false;
                practise::load_and_open(s, Deck::Two, id, None);
            }).h(32.0))
            .child(button(
                if in_set { "In set" } else { "Add to set" },
                "now-add-to-set",
                k,
                move |s| {
                    if !set::contains_track(s, id) {
                        set::add_track(s, id);
                    }
                },
            ).h(32.0));
        if facts.is_none_or(|f| f.beat_source.is_none()) {
            header_actions = header_actions.child(button("Analyze", "now-analyze", k, move |s| {
                s.enqueue_analysis(&[id]);
            }).h(32.0));
        }
    }

    let mut top_bar = row()
        .h(64.0)
        .px(inset)
        .center_y()
        .gap(12.0)
        .child(clickable(
            el().size(32.0, 32.0)
                .radius(16.0)
                .fill(Color::BLACK.alpha(0.52))
                .hover_fill(RAISED)
                .center()
                .child(kit::icon("collapse", 20.0, INK)),
            "Collapse now playing",
            "now-collapse",
            |s| s.player.expanded = false,
        ))
        .child(text("Now playing").font(TextStyle::new(16.0, 650.0)).color(INK));

    let meta_row = row()
        .center_y()
        .gap(10.0)
        .children(
            facts
                .and_then(|f| f.energy_1_10)
                .map(|e| kit::energy_meter(Some(e), false)),
        )
        .child(
            text(format!("{} BPM", keys::bpm(facts.and_then(|f| f.bpm))))
                .font(TextStyle::new(14.0, 650.0).features("'tnum' 1"))
                .color(INK),
        )
        .child(kit::key_badge(facts.and_then(|f| f.key.as_deref()), false))
        .children(
            facts
                .and_then(|f| f.second_camelot.as_deref())
                .map(|alt| {
                    text(format!("/ {alt}"))
                        .font(TextStyle::new(12.0, 600.0))
                        .color(SECONDARY)
                }),
        )
        .children(
            facts
                .and_then(|f| f.a4_cents)
                .filter(|&c| c.abs() >= 10)
                .map(|c| {
                    text(format!("{c:+}¢"))
                        .font(TextStyle::new(11.5, 600.0).features("'tnum' 1"))
                        .color(crate::WARN)
                }),
        );

    if !idle {
        top_bar = top_bar.child(el().grow(1.0)).child(meta_row);
    }
    let title = track.map_or("Choose a track", |t| t.name());
    let mut title_font = TextStyle::new((stage_width * 0.066).clamp(32.0, 76.0), 760.0).tracking(-1.4);
    if rune::text::measure(title, &[], title_font, None).0 > stage_width - 2.0 * inset {
        title_font = TextStyle::new((stage_width * 0.034).clamp(24.0, 42.0), 700.0).tracking(-0.6);
    }
    let vibe_strip = facts.and_then(|f| f.vibes).and_then(|v| {
        let chips = v.chips();
        if chips.is_empty() {
            return None;
        }
        let mut r = row().center_y().gap(6.0).flex_wrap().mt(2.0);
        for label in chips {
            r = r.child(
                el().h(22.0)
                    .px(8.0)
                    .center()
                    .radius(100.0)
                    .fill(Color::WHITE.alpha(0.08))
                    .border(1.0, Color::WHITE.alpha(0.14))
                    .child(
                        text(label)
                            .font(TextStyle::new(11.5, 550.0))
                            .color(SECONDARY),
                    ),
            );
        }
        Some(r)
    });
    let hero = col().w_full().gap(6.0)
        .child(text(title).font(title_font).color(INK).w_full().wrap_anywhere().max_lines(4))
        .child(row().center_y().gap(16.0)
            .child(text(track.map_or("Play a song from Up next", |t| {
                t.artist.as_deref().filter(|a| !a.is_empty()).unwrap_or(&t.folder)
            })).font(TextStyle::new(17.0, 550.0)).color(INK.alpha(0.85))
                .grow(1.0).min_w(0.0).wrap_anywhere().max_lines(2))
            .children(current_id.map(|_| header_actions)))
        .children(vibe_strip);

    let wave_width = (stage_width - 2.0 * inset).max(0.0);
    let big_rgb = analysis
        .as_deref()
        .and_then(|a| high_res_wave(a, (wave_width / 1.5).ceil() as usize))
        .or_else(|| current_id.and_then(|id| s.overviews.get(&id).cloned()));
    let big_wave = match big_rgb {
        Some(rgb) => kit::waveform_canvas(rgb, Some(progress), true)
            .w_full()
            .h_full(),
        None => el().w_full().h_full().fill(Color::BLACK),
    };
    let mut wave_box = col()
        .w_full()
        .radius(10.0)
        .fill(Color::BLACK)
        .clip_rounded(10.0)
        .child(
            el().key("now-seek-wave")
                .w_full()
                .h((height * 0.10).clamp(52.0, 100.0))
                .child(big_wave)
                .on_drag(|s: &mut State, drag, _| {
                    if !drag.cancelled() && drag.w > 0.0 {
                        s.player.seek_fraction(f64::from(drag.x / drag.w));
                    }
                }),
        );

    if let Some(a) = analysis.as_ref().filter(|a| !a.phrases.is_empty()) {
        let x = |time: f64| (time / duration.max(1.0)).clamp(0.0, 1.0) as f32 * wave_width;
        let font = TextStyle::new(11.0, 600.0);
        let mut strip = row().w_full().h(22.0).fill(BG);
        for (idx, phrase) in a.phrases.iter().enumerate() {
            let left = x(phrase.start);
            let span = (x(phrase.end) - left).max(0.0);
            let (bg, _) = practise::phrase_palette(&phrase.label);
            let target = phrase.start;
            let position = if target > 0.0 { time(target) } else { "0:00".into() };
            let hint = format!("Jump to {} at {position}", phrase.label);
            let repeated = idx > 0 && a.phrases[idx - 1].label == phrase.label;
            strip = strip.child(clickable(
                row()
                    .absolute(left, 0.0)
                    .help(hint.clone())
                    .size(span, 22.0)
                    .center()
                    .fill(bg.alpha(0.18))
                    .hover_fill(bg.alpha(0.35))
                    .border_sides([2.0, 0.0, 0.0, 0.0], bg.alpha(0.75))
                    .children(repeated.then(|| el().absolute(0.0, 0.0).size(1.0, 6.0).fill(bg))),
                hint,
                format!("now-phrase-{idx}"),
                move |s| s.player.seek_seconds(target),
            ));
        }
        for run in a.phrases.chunk_by(|a, b| a.label == b.label) {
            let left = x(run[0].start);
            let span = x(run[run.len() - 1].end) - left;
            let label = &run[0].label;
            if span >= rune::text::measure(label, &[], font, None).0 + 8.0 {
                strip = strip.child(el().absolute(left, 0.0).size(span, 22.0).center()
                    .hover_passes_below().a11y_hidden().child(text(label).font(font).color(INK)));
            }
        }
        wave_box = wave_box.child(strip);
    }

    let time_row = row()
        .w_full()
        .justify_between()
        .child(
            text(if !idle && p.position == 0.0 { "0:00".into() } else { time(p.position) })
                .font(TextStyle::new(12.5, 600.0).features("'tnum' 1"))
                .color(SECONDARY),
        )
        .child(
            text(time(duration))
                .font(TextStyle::new(12.5, 600.0).features("'tnum' 1"))
                .color(MUTED),
        );

    let cues_row = analysis.as_ref().and_then(|a| {
        if a.cues.is_empty() {
            return None;
        }
        let cues = &a.cues[..a.cues.len().min(8)];
        let position = |cue: &Cue| (cue.time / duration.max(1.0)) as f32 * wave_width;
        let spaced = cues.windows(2).all(|pair| position(&pair[1]) - position(&pair[0]) >= 80.0)
            && position(cues.last()?) + 76.0 <= wave_width;
        let mut r = if spaced { row().w_full().h(24.0) } else { row().flex_wrap().gap(8.0) };
        for (idx, cue) in cues.iter().enumerate() {
            let target = cue.time;
            let label = cue_slot_label(cue, idx);
            let is_hot = cue.kind == CueKind::Hot;
            let marker = if spaced { row().absolute(position(cue), 0.0).w(76.0) } else { row().max_w(144.0) };
            r = r.child(clickable(
                marker.h(24.0)
                    .help(label.clone())
                    .px(7.0)
                    .center_y()
                    .border_sides([0.0, 0.0, 0.0, 2.0], if is_hot { ACCENT } else { SECONDARY })
                    .hover_fill(CONTROL)
                    .child(
                        text(label).truncate()
                            .font(TextStyle::new(11.5, 600.0).features("'tnum' 1"))
                            .color(if is_hot { INK } else { SECONDARY }),
                    ),
                format!("Jump to cue at {}", time(target)),
                format!("now-cue-{idx}"),
                move |s| s.player.seek_seconds(target),
            ));
        }
        Some(r)
    });

    let big_play = Button::new(if playing { "Pause" } else { "Play" })
        .label_with(move |_, _| kit::icon(if playing { "pause" } else { "play" }, 24.0, BG))
        .on_press(|s: &mut State| {
            if s.player.id.is_some() {
                s.player.toggle();
            } else {
                next_track(s);
            }
        })
        .build(k)
        .key("now-play-toggle")
        .size(56.0, 56.0)
        .radius(28.0)
        .fill(INK)
        .press_scale(0.95);

    let mut vol_style = k.clone();
    vol_style.c.knob = INK;
    vol_style.c.layer_03 = CONTROL;
    let big_volume = Slider::new("now-volume", p.volume)
        .label("Volume")
        .hide_label()
        .range(0.0..=1.0)
        .step(0.01)
        .width(104.0)
        .control_size(ControlSize::Small)
        .on_change(|s: &mut State, volume, _| s.player.set_volume(volume))
        .build(&vol_style);

    let gain_label = if !p.auto_gain {
        "Auto-gain off".to_owned()
    } else if idle {
        "Auto-gain".to_owned()
    } else {
        format!("Auto-gain {}", p.track_gain.format_db())
    };
    let transport_bar = row()
        .w_full()
        .center_y()
        .child(
            row().grow(1.0).min_w(0.0)
                .child(clickable(
                    row()
                        .h(28.0)
                        .px(10.0)
                        .center_y()
                        .radius(6.0)
                        .fill(if p.auto_gain { CONTROL } else { SURFACE })
                        .border(1.0, if p.auto_gain { HIGHLIGHT } else { LINE })
                        .child(
                            text(gain_label)
                                .font(TextStyle::new(12.0, 600.0).features("'tnum' 1"))
                                .color(if p.auto_gain { INK } else { MUTED }),
                        ),
                    "Toggle auto-gain",
                    "now-auto-gain",
                    |s| s.player.toggle_auto_gain(),
                )),
        )
        .child(
            row()
                .center_y()
                .gap(12.0)
                .child(icon_toggle_btn(
                    "shuffle",
                    "Toggle shuffle",
                    "now-shuffle",
                    p.shuffle,
                    ACCENT,
                    |s| s.player.toggle_shuffle(),
                ))
                .child(clickable(
                    el().size(38.0, 38.0)
                        .radius(10.0)
                        .center()
                        .hover_fill(CONTROL)
                        .child(kit::icon("skipBack", 20.0, INK)),
                    "Previous track",
                    "now-prev",
                    prev_track,
                ))
                .child(big_play)
                .child(clickable(
                    el().size(38.0, 38.0)
                        .radius(10.0)
                        .center()
                        .hover_fill(CONTROL)
                        .child(kit::icon("skipFwd", 20.0, INK)),
                    "Next track",
                    "now-next",
                    next_track,
                ))
                .child(icon_toggle_btn(
                    p.repeat.icon(),
                    p.repeat.label(),
                    "now-repeat",
                    p.repeat != RepeatMode::Off,
                    ACCENT,
                    |s| s.player.cycle_repeat(),
                )),
        )
        .child(
            row()
                .center_y()
                .gap(10.0)
                .grow(1.0).min_w(0.0).justify_end()
                .child(kit::icon("volume", 16.0, SECONDARY))
                .child(big_volume),
        );

    let artwork = current_id.map(|id| {
        let art_height = (height * 0.76).max(220.0);
        let side = stage_width.max(art_height);
        el().absolute(0.0, 0.0).w(stage_width).h(art_height)
                .clip_soft(0.0).hover_passes_below().a11y_hidden()
                .child(kit::cover(s, id, side).absolute((stage_width-side)*0.5, (art_height-side)*0.38).radius(0.0))
                .child(el().absolute(0.0, 0.0).w_full().h_full()
                    .linear_gradient(std::f32::consts::PI, [
                        (0.0, Color::BLACK.alpha(0.78)),
                        (0.18, Color::BLACK.alpha(if height < 650.0 { 0.65 } else { 0.12 })),
                        (0.46, Color::BLACK.alpha(if height < 650.0 { 0.75 } else { 0.10 })),
                        (0.72, Color::BLACK.alpha(0.80)),
                        (1.0, BG),
                    ]))
    });
    let left_stage = col().grow(1.0).min_w(0.0)
        .child(top_bar)
        .child(col()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .px(inset)
            .pb(14.0)
            .gap(if height < 560.0 { 8.0 } else { 12.0 })
            .child(col().grow(1.0).justify_end().pb(12.0).child(hero))
            .children(cues_row)
            .child(col().w_full().gap(6.0).child(wave_box).child(time_row))
            .child(transport_bar));

    let queue_row = |id: Id, key: String, removable: Option<usize>| {
        let tr = data.tracks.iter().find(|t| t.id == id);
        let title = tr.map_or("Unknown track", |t| t.name());
        let subtitle = tr.and_then(|t| {
            t.artist
                .as_deref()
                .filter(|a| !a.trim().is_empty())
                .or_else(|| (!t.folder.is_empty()).then_some(t.folder.as_str()))
        });
        let f = s.facts.get(&id);
        let bpm = keys::bpm(f.and_then(|f| f.bpm));
        let mut r = row()
            .w_full()
            .h(60.0)
            .px(10.0)
            .gap(10.0)
            .center_y()
            .radius(8.0)
            .hover_fill(CONTROL.alpha(0.75))
            .child(kit::cover(s, id, 44.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(title)
                            .font(TextStyle::new(13.0, 600.0))
                            .color(INK)
                            .truncate(),
                    )
                    .children(subtitle.map(|sub| {
                        text(sub)
                            .font(TextStyle::new(11.5, 500.0))
                            .color(MUTED)
                            .truncate()
                    })),
            )
            .child(
                text(bpm)
                    .font(TextStyle::new(12.0, 600.0).features("'tnum' 1"))
                    .color(SECONDARY),
            );
        if let Some(q_idx) = removable {
            r = r.child(clickable(
                el().size(24.0, 24.0)
                    .radius(6.0)
                    .center()
                    .hover_fill(RAISED)
                    .child(kit::icon("x", 13.0, MUTED)),
                "Remove from queue",
                format!("queue-remove-{q_idx}"),
                move |s| s.player.remove_queued(q_idx),
            ));
        }
        clickable(r, format!("Play {title}"), key, move |s| {
            if let Some(q_idx) = removable {
                s.player.remove_queued(q_idx);
            }
            s.player.play(id, s.backend.as_deref());
        })
    };

    let mut queue_list = col().w_full().gap(4.0);
    if !p.queue.is_empty() {
        queue_list = queue_list.child(
            row()
                .w_full()
                .px(10.0)
                .py(4.0)
                .center_y()
                .justify_between()
                .child(
                    text(format!("Queued ({})", p.queue.len()))
                        .font(TextStyle::new(12.0, 650.0))
                        .color(SECONDARY),
                )
                .child(clickable(
                    text("Clear")
                        .font(TextStyle::new(12.0, 600.0))
                        .color(MUTED),
                    "Clear queue",
                    "now-clear-queue",
                    |s| s.player.clear_queue(),
                )),
        );
        for (idx, &id) in p.queue.iter().enumerate() {
            queue_list = queue_list.child(queue_row(id, format!("now-queued-{idx}"), Some(idx)));
        }
        queue_list = queue_list.child(
            text("Next from library").px(10.0).pt(14.0).pb(4.0)
                .font(TextStyle::new(12.0, 650.0)).color(MUTED),
        );
    }
    let upcoming = s.library.upcoming_tracks(current_id, 14, data);
    if upcoming.is_empty() {
        queue_list = queue_list.child(
            text("End of list")
                .font(TextStyle::new(12.5, 500.0))
                .color(MUTED)
                .px(10.0)
                .py(8.0),
        );
    } else {
        for (idx, id) in upcoming.into_iter().enumerate() {
            queue_list = queue_list.child(queue_row(id, format!("now-upnext-{idx}"), None));
        }
    }

    let right_queue = col()
        .w(queue_width)
        .min_h(0.0)
        .fill(SURFACE.alpha(0.64))
        .border_sides([0.0, 0.0, 0.0, 1.0], LINE)
        .child(
            row()
                .h(64.0)
                .px(20.0)
                .center_y()
                .gap(8.0)
                .border_sides([0.0, 0.0, 1.0, 0.0], LINE)
                .child(text("Up next").font(TextStyle::new(16.0, 650.0)).color(INK))
                .child(el().grow(1.0))
                .child(text("BPM").font(TextStyle::new(11.0, 600.0)).color(MUTED)),
        )
        .child(
            k.scroll_bar(
                col()
                    .key("now-queue-scroll")
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .padding(10.0)
                    .child(queue_list),
            ),
        );

    Some(
        row()
            .key("expanded-player")
            .modal(false, |s: &mut State| s.player.expanded = false)
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(BG)
            .child(backdrop(s, motion, artwork))
            .child(left_stage)
            .child(right_queue),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smoke_responds_to_attacks_in_the_band_that_changed() {
        let mut music = AnalysisBands {
            rate: 25.0,
            low: vec![20.0; 50],
            mid: vec![20.0; 50],
            high: vec![20.0; 50],
        };
        music.low[25] = 80.0;
        music.high[35] = 80.0;
        assert_eq!(smoke_sample(&music, 0.8)[..3], [0.0; 3]);
        assert_eq!(smoke_sample(&music, 1.0)[..3], [1.0, 0.0, 0.0]);
        assert!((0.0..1.0).contains(&smoke_sample(&music, 1.16)[0]));
        assert_eq!(smoke_sample(&music, 1.4)[..3], [0.0, 0.0, 1.0]);
    }

    #[test]
    fn repeat_mode_cycles_through_off_all_one() {
        assert_eq!(RepeatMode::Off.next(), RepeatMode::All);
        assert_eq!(RepeatMode::All.next(), RepeatMode::One);
        assert_eq!(RepeatMode::One.next(), RepeatMode::Off);
    }

    #[test]
    fn queue_enqueues_pops_in_order_and_removes_entries() {
        let mut p = Preview::default();
        p.enqueue(&[10, 20, 30]);
        assert_eq!(p.queue, vec![10, 20, 30]);
        p.remove_queued(1);
        assert_eq!(p.queue, vec![10, 30]);
        assert_eq!(p.next_queued(), Some(10));
        assert_eq!(p.next_queued(), Some(30));
        assert_eq!(p.next_queued(), None);
    }

    #[test]
    fn expanded_player_toggles_and_closes_cleanly() {
        let mut p = Preview::default();
        assert!(!p.expanded);
        p.toggle_expanded();
        assert!(p.expanded);
        assert!(p.close_expanded());
        assert!(!p.expanded);
        assert!(!p.close_expanded());
    }
}
