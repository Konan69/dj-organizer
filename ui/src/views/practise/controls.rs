use std::f32::consts::TAU;

use audio::live::LiveDeckSnapshot;
use midi::Deck;
use rune::{
    Color, Cursor, Drag, El, Key, LineCap, Phase, Shape, TextStyle, canvas_with, col, row, text,
};

use crate::kit::icon;
use crate::{State, clickable};

use super::engine::{self, ensure_engine, publish_live_state};
use super::layout::{FxMode, MixerMode, PopoverKind};
use super::theme::{
    ctl, ctl_h, ink, inv_ink, mut_fg, rec_red, sec, srgb_color,
};

const KNOB_SWEEP: f32 = 0.75 * TAU;
const KNOB_TRAVEL: f32 = 150.0;
const KEY_STEP: f32 = 0.02;
const CROSSFADER_TRAVEL: f32 = 118.0;
const EQ_BANDS: [(&str, usize); 3] = [("HIGH", 2), ("MID", 1), ("LOW", 0)];
const MIXER_STEMS: [(&str, &str, usize); 4] = [
    ("VOC", "Vocals", 3),
    ("DRM", "Drums", 1),
    ("BAS", "Bass", 0),
    ("MLD", "Melody", 2),
];

pub(super) fn press(
    base: El,
    label: impl Into<String>,
    key: impl Into<String>,
    disabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let label = label.into();
    let base = base.help(label.clone());
    if disabled {
        return base
            .key(key)
            .label(label)
            .role("button")
            .disabled(true)
            .opacity(0.4);
    }
    clickable(base.focus_ring(2.0, 1.0, ink()), label, key, action)
}

pub(super) fn mirrored(base: El, deck: Deck, mut parts: Vec<El>) -> El {
    if deck == Deck::Two {
        parts.reverse();
    }
    base.children(parts)
}

fn slider(
    base: El,
    label: &str,
    key: String,
    value: f32,
    reset: f32,
    dragged: impl Fn(f32, &Drag) -> f32 + 'static,
    on_change: impl Fn(&mut State, f32) + Clone + 'static,
) -> El {
    let on_reset = on_change.clone();
    let on_key = on_change.clone();
    base.key(key)
        .label(label)
        .help(label)
        .role("slider")
        .range_value(f64::from(value), 0.0, 1.0)
        .focusable(true)
        .focus_ring(2.0, 1.0, ink())
        .on_drag(move |s: &mut State, d, _| match d.phase {
            Phase::Down => d.data = value,
            Phase::Move => on_change(s, dragged(d.data, d).clamp(0.0, 1.0)),
            Phase::Up if d.cancelled() => on_change(s, d.data),
            Phase::Up => {}
        })
        .on_double_press(move |s: &mut State| on_reset(s, reset))
        .on_key(move |s: &mut State, event, _| {
            if event.mods.cmd || event.mods.ctrl || event.mods.alt {
                return false;
            }
            let next = match event.key {
                Key::Up | Key::Right => value + KEY_STEP,
                Key::Down | Key::Left => value - KEY_STEP,
                Key::Home => 0.0,
                Key::End => 1.0,
                Key::Backspace | Key::Delete => reset,
                _ => return false,
            };
            on_key(s, next.clamp(0.0, 1.0));
            true
        })
}

fn dial(value: f32, size: f32) -> El {
    let (inset, length) = if size < 30.0 { (2.0, 7.0) } else { (3.0, 10.0) };
    canvas_with(move |[w, h], _| {
        let c = [w * 0.5, h * 0.5];
        let r = w * 0.5;
        let angle = (value - 0.5) * KNOB_SWEEP;
        let at = |radius: f32| [c[0] + radius * angle.sin(), c[1] - radius * angle.cos()];
        let disc = |shape: Shape, radius: f32, color: Color| {
            shape.rounded_rect(
                [c[0] - radius, c[1] - radius, radius * 2.0, radius * 2.0],
                radius,
                color,
            )
        };
        let shape = disc(Shape::new(), r, srgb_color(0x4d, 0x50, 0x58));
        let shape = disc(shape, r - 1.0, srgb_color(0x27, 0x29, 0x30));
        let shape = disc(shape, r * 0.78, srgb_color(0x31, 0x34, 0x3c));
        shape.line(
            at(r - inset),
            at(r - inset - length),
            2.0,
            LineCap::Round,
            ink(),
        )
    })
    .size(size, size)
    .radius(size * 0.5)
    .shadow(2.0, 5.0, Color::BLACK.alpha(0.55))
}

pub(super) fn rotary_knob(
    label: &str,
    key: String,
    value: f32,
    reset: f32,
    small: bool,
    on_change: impl Fn(&mut State, f32) + Clone + 'static,
) -> El {
    slider(
        dial(value, if small { 22.0 } else { 34.0 }).cursor(Cursor::ResizeNs),
        label,
        key,
        value,
        reset,
        |start, d| start - d.dy / KNOB_TRAVEL,
        on_change,
    )
}

fn metal_cap(
    shape: Shape,
    [x, y, w, h]: [f32; 4],
    sideways: bool,
    tone: impl Fn(f32) -> Color,
) -> Shape {
    const EDGE: f32 = 4.0;
    let length = if sideways { w } else { h };
    let strip = |from: f32, size: f32| {
        if sideways {
            [x + from, y, size, h]
        } else {
            [x, y + from, w, size]
        }
    };
    let (first, last) = if sideways {
        ([EDGE, 0.0, 0.0, EDGE], [0.0, EDGE, EDGE, 0.0])
    } else {
        ([EDGE, EDGE, 0.0, 0.0], [0.0, 0.0, EDGE, EDGE])
    };
    let mut shape = shape
        .rounded_rect([x - 1.0, y + 1.0, w + 2.0, h + 2.0], EDGE + 1.0, Color::BLACK.alpha(0.5))
        .rounded_rect_corners(strip(0.0, EDGE), first, tone(0.0))
        .rounded_rect_corners(strip(length - EDGE, EDGE), last, tone(1.0));
    let steps = (length - 2.0 * EDGE).round() as usize;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        shape = shape.rect(strip(EDGE + i as f32, 1.0), tone(t));
    }
    let groove = if sideways {
        [x + w * 0.5 - 1.0, y + 5.0, 2.0, h - 10.0]
    } else {
        [x + 5.0, y + h * 0.5 - 1.0, w - 10.0, 2.0]
    };
    shape
        .rect([x + EDGE, y, w - 2.0 * EDGE, 1.0], Color::WHITE.alpha(0.42))
        .rounded_rect(groove, 1.0, Color::BLACK.alpha(0.55))
}

fn slot(shape: Shape, [x, y, w, h]: [f32; 4]) -> Shape {
    shape
        .rounded_rect([x - 1.0, y - 1.0, w + 2.0, h + 2.0], 3.0, Color::WHITE.alpha(0.05))
        .rounded_rect([x, y, w, h], 2.0, srgb_color(0x07, 0x07, 0x0a))
}

pub(super) fn vertical_fader(
    label: &str,
    key: String,
    value: f32,
    reset: f32,
    narrow: bool,
    on_change: impl Fn(&mut State, f32) + Clone + 'static,
) -> El {
    let (width, cap_w, cap_h) = if narrow { (44.0, 36.0, 12.0) } else { (48.0, 42.0, 14.0) };
    let unused = cap_h + 12.0;
    let track = canvas_with(move |[w, h], _| {
        let mut shape = slot(Shape::new(), [w * 0.5 - 2.0, 6.0, 4.0, h - 12.0]);
        for i in 0..=8 {
            let y = 13.0 + (h - 27.0) * i as f32 / 8.0;
            for x in [4.0, w - 14.0] {
                shape = shape.rect([x, y, 10.0, 1.0], Color::WHITE.alpha(0.14));
            }
        }
        let y = (6.0 + (h - unused) * (1.0 - value.clamp(0.0, 1.0))).round();
        let (light, dark) = (srgb_color(0xa3, 0xa6, 0xaf), srgb_color(0x6c, 0x6f, 0x78));
        metal_cap(shape, [(w - cap_w) * 0.5, y, cap_w, cap_h], false, |t| light.mix(dark, t))
    })
    .w(width)
    .grow(1.0)
    .min_h(48.0)
    .radius(6.0)
    .cursor(Cursor::ResizeNs);
    slider(
        track,
        label,
        key,
        value,
        reset,
        move |start, d| start - d.dy / (d.h - unused).max(1.0),
        on_change,
    )
}

fn set_crossfader(s: &mut State, value: f32) {
    ensure_engine(s).set_crossfader(value);
    engine::record_crossfader_event(s, f64::from(value));
    publish_live_state(s);
}

pub(super) fn crossfader(value: f32) -> El {
    let track = canvas_with(move |[w, h], _| {
        let mut shape = slot(Shape::new(), [8.0, h * 0.5 - 2.0, w - 16.0, 4.0]);
        for i in 0..=8 {
            let x = 16.0 + (w - 33.0) * i as f32 / 8.0;
            for y in [2.0, h - 10.0] {
                shape = shape.rect([x, y, 1.0, 8.0], Color::WHITE.alpha(0.14));
            }
        }
        let x = (8.0 + CROSSFADER_TRAVEL * value.clamp(0.0, 1.0)).round();
        let (edge, middle) = (srgb_color(0x8f, 0x92, 0x9b), srgb_color(0xb1, 0xb4, 0xbc));
        metal_cap(shape, [x, 1.0, 16.0, 30.0], true, |t| {
            middle.mix(edge, (t - 0.5).abs() * 2.0)
        })
    })
    .size(150.0, 32.0)
    .radius(6.0)
    .cursor(Cursor::ResizeEw);
    slider(
        track,
        "Crossfader",
        "decks-crossfader".into(),
        value,
        0.5,
        |start, d| {
            let next = start + d.dx / CROSSFADER_TRAVEL;
            if (next - 0.5).abs() < 0.03 { 0.5 } else { next }
        },
        set_crossfader,
    )
}

pub(super) fn level_meter(level: f32) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        let segments = ((h - 2.0) / 5.0).floor().max(0.0) as usize;
        let lit = (level.clamp(0.0, 1.0) * segments as f32).round() as usize;
        for i in 0..segments {
            let y = h - 1.0 - (i + 1) as f32 * 5.0;
            let color = if i >= lit {
                Color::WHITE.alpha(0.09)
            } else if i + 2 >= segments {
                rec_red()
            } else {
                srgb_color(0xdf, 0xe1, 0xe8)
            };
            for x in [0.0, 6.0] {
                shape = shape.rect([x, y, 4.0, 3.5], color);
            }
        }
        shape
    })
    .w(10.0)
    .grow(1.0)
    .min_h(48.0)
}

fn knob_label(
    label: &str,
    help: String,
    key: String,
    active: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let base = row()
        .h(20.0)
        .px(6.0)
        .center()
        .radius(6.0)
        .fill(if active { ink() } else { Color::TRANSPARENT })
        .hover_fill(if active { sec() } else { ctl() })
        .child(
            text(label)
                .font(TextStyle::new(10.0, 750.0).tracking(0.8))
                .color(if active { inv_ink() } else { mut_fg() }),
        );
    press(base, help, key, false, action)
}

fn eq_column(deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let n = deck.number();
    let mut column = col().w(44.0).justify_between().items_center();
    for (label, band) in EQ_BANDS {
        let killed = snap.eq_kills[band];
        let name = label.to_lowercase();
        column = column.child(
            col()
                .items_center()
                .gap(1.0)
                .child(rotary_knob(
                    &format!("EQ {name} deck {n}"),
                    format!("deck-{n}-eq-{band}"),
                    snap.eq[band],
                    0.5,
                    false,
                    move |s, value| {
                        let deck_now = engine::current_snapshot(s).decks[deck.index()];
                        let mut eq = deck_now.eq;
                        eq[band] = value;
                        ensure_engine(s).set_eq(deck, eq[0], eq[1], eq[2]);
                        if band == 0 && !deck_now.eq_kills[0] {
                            engine::record_manual_event(s, deck, "eq_low", f64::from(value));
                        }
                        publish_live_state(s);
                    },
                ))
                .child(knob_label(
                    label,
                    format!("Cut {name} deck {n}"),
                    format!("deck-{n}-cut-{band}"),
                    killed,
                    move |s| {
                        ensure_engine(s).set_eq_kill(deck, band, !killed);
                        if band == 0 {
                            let low = engine::current_snapshot(s).decks[deck.index()].eq[0];
                            let heard = if killed { f64::from(low) } else { 0.0 };
                            engine::record_manual_event(s, deck, "eq_low", heard);
                        }
                        publish_live_state(s);
                    },
                )),
        );
    }
    column
}

fn stem_column(s: &State, deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let n = deck.number();
    let column = col().w(44.0).justify_between().items_center();
    if !snap.stems_ready {
        let track = snap.track_id.or(s.practise.deck_tracks[deck.index()]);
        let loading = s.practise.stems_loading[deck.index()];
        let trigger = row()
            .size(44.0, 32.0)
            .center()
            .radius(6.0)
            .fill(ctl())
            .hover_fill(ctl_h())
            .child(text("Stems").font(TextStyle::new(12.0, 650.0)).color(sec()));
        return column
            .children(MIXER_STEMS.map(|(_, _, stem)| dial(snap.stem_gains[stem], 22.0).opacity(0.4)))
            .child(press(
                trigger,
                if loading { "Separating stems" } else { "Separate stems" },
                format!("deck-{n}-mixer-stems"),
                loading || track.is_none(),
                move |s| {
                    if let Some(id) = track {
                        engine::request_deck_stems(s, deck, id);
                    }
                },
            ));
    }
    column.children(MIXER_STEMS.map(|(label, name, stem)| {
        col()
            .items_center()
            .child(rotary_knob(
                &format!("{name} level deck {n}"),
                format!("deck-{n}-stem-{stem}"),
                snap.stem_gains[stem],
                1.0,
                true,
                move |s, value| {
                    ensure_engine(s).set_stem_gain(deck, stem, value);
                    publish_live_state(s);
                },
            ))
            .child(knob_label(
                label,
                format!("Mute {} deck {n}", name.to_lowercase()),
                format!("deck-{n}-stem-mute-{stem}"),
                snap.stem_mutes[stem],
                move |s| {
                    ensure_engine(s).toggle_stem_mute(deck, stem);
                    publish_live_state(s);
                },
            ))
    }))
}

fn fx_knob(s: &State, deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let n = deck.number();
    let fx = s.practise.deck_ui[deck.index()].fx;
    let (name, value, reset) = match fx {
        FxMode::Filter => ("Filter", snap.cfx, 0.5),
        FxMode::Echo => ("Echo", snap.echo_level, 0.0),
    };
    let open = s.practise.popover == Some(PopoverKind::FxMenu(deck));
    let fg = if open { ink() } else { mut_fg() };
    let menu = row()
        .h(20.0)
        .pl(5.0)
        .pr(1.0)
        .center()
        .radius(6.0)
        .fill(if open { ctl() } else { Color::TRANSPARENT })
        .hover_fill(ctl())
        .child(
            text(name.to_uppercase())
                .font(TextStyle::new(10.0, 750.0).tracking(0.8))
                .color(fg),
        )
        .child(icon("chevronDown", 11.0, fg));
    col()
        .items_center()
        .gap(1.0)
        .child(rotary_knob(
            &format!("{name} deck {n}"),
            format!("deck-{n}-fx"),
            value,
            reset,
            false,
            move |s, value| {
                let live = ensure_engine(s);
                match fx {
                    FxMode::Filter => live.set_cfx(deck, value),
                    FxMode::Echo => {
                        live.set_echo_level(deck, value);
                        live.set_echo(deck, value > 0.01);
                    }
                }
                publish_live_state(s);
            },
        ))
        .child(press(
            menu,
            format!("Knob effect deck {n}"),
            format!("deck-{n}-fxmenu"),
            false,
            move |s| engine::toggle_popover(s, PopoverKind::FxMenu(deck)),
        ))
}

pub(super) fn channel_mixer(s: &State, deck: Deck, snap: &LiveDeckSnapshot) -> El {
    let n = deck.number();
    let lay = &s.practise.prefs.layout;
    let compact = lay.is_compact(s.practise.show_controls);
    let (px, gap) = if compact { (10.0, 8.0) } else { (18.0, 12.0) };
    let (tone, py) = match lay.mixer {
        MixerMode::Eq => (eq_column(deck, snap), 12.0),
        MixerMode::Stems => (stem_column(s, deck, snap), 11.0),
    };
    let level = col()
        .w(24.0)
        .items_center()
        .gap(6.0)
        .child(rotary_knob(
            &format!("Trim deck {n}"),
            format!("deck-{n}-trim"),
            snap.trim,
            0.5,
            true,
            move |s, value| {
                ensure_engine(s).set_trim(deck, value);
                publish_live_state(s);
            },
        ))
        .child(level_meter(snap.peak_level));
    let volume = col()
        .w(48.0)
        .items_center()
        .gap(8.0)
        .child(fx_knob(s, deck, snap))
        .child(vertical_fader(
            &format!("Volume deck {n}"),
            format!("deck-{n}-volume"),
            snap.fader,
            1.0,
            false,
            move |s, value| {
                ensure_engine(s).set_fader(deck, value);
                engine::record_manual_event(s, deck, "fader", f64::from(value));
                publish_live_state(s);
            },
        ));
    mirrored(
        row().items_stretch().gap(gap).px(px).py(py),
        deck,
        vec![tone, level, volume],
    )
}
