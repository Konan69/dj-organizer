use std::f32::consts::TAU;

use audio::live::{LiveDeckSnapshot, LiveEngineSnapshot};
use backend::Id;
use midi::Deck;
use rune::{
    Anim, Color, Cursor, El, LineCap, Phase, Shape, Span, TextStyle, canvas_with, col, el, memo,
    row, spacer, text,
};

use crate::kit::{self, icon};
use crate::{MUTED, State};

use super::controls::{self, mirrored, press};
use super::engine::{self, ensure_engine, publish_live_state};
use super::layout::{DeckDragTrack, JogStyle, KeyFmt, LibMode, PadMode, PopoverKind, WavePos};
use super::theme::{
    SectionTone, ctl, ctl_h, display_section_name, format_loop_beats, format_mmss,
    format_time_parts, ink, inv_ink, line, line2, mut_fg, play_green, sec, section_tone, seg_btn,
    seg_track, srgb_color, surface, well,
};

const TABULAR: &str = "'tnum' 1";
const TURNS_PER_SEC: f64 = 33.33 / 60.0;
const JOG_SEEK_PER_PX: f32 = 0.004;
const HOT_CUES: [&str; 8] = ["A", "B", "C", "D", "E", "F", "G", "H"];
const LOOP_PADS: [f32; 6] = [0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
const JUMP_PADS: [i32; 8] = [-1, 1, -2, 2, -4, 4, -8, 8];
const STEM_PADS: [(&str, &str, usize, &str); 4] = [
    ("Vocals", "Voc", 3, "chorus"),
    ("Drums", "Drm", 1, "build"),
    ("Bass", "Bas", 0, "verse"),
    ("Melody", "Mld", 2, "bridge"),
];

struct Section {
    name: String,
    tone: SectionTone,
    bars_left: Option<String>,
}

fn loaded_track(s: &State, deck: Deck, d: &LiveDeckSnapshot) -> Option<Id> {
    d.track_id.or(s.practise.deck_tracks[deck.index()])
}

fn current_section(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> Option<Section> {
    let d = &snap.decks[deck.index()];
    let analysis = s.practise.deck_analyses.get(&loaded_track(s, deck, d)?)?;
    let (_, phrase) = engine::section_at(analysis, d.position_sec)?;
    let bpm = engine::base_bpm(s, snap, deck.index());
    let bars_left = (bpm > 0.0).then(|| {
        let bars = (phrase.end - d.position_sec) * bpm / 240.0;
        format!("-{}", (bars - 0.02).ceil().max(1.0))
    });
    Some(Section {
        name: display_section_name(&phrase.label),
        tone: section_tone(&phrase.label),
        bars_left,
    })
}

fn accepts_track(base: El, s: &State, deck: Deck) -> El {
    let hovered = s.practise.deck_ui[deck.index()].drop_hover;
    let base = if hovered {
        base.fill(ink().alpha(0.045)).border(2.0, ink())
    } else {
        base
    };
    base.on_payload_hover(move |s: &mut State, hover, _| {
        s.practise.deck_ui[deck.index()].drop_hover = hover.over();
    })
    .on_payload_drop_as(move |s: &mut State, dragged: &DeckDragTrack, _, _| {
        s.practise.deck_ui[deck.index()].drop_hover = false;
        engine::load_deck(s, deck, dragged.0, None);
    })
}

fn sync_button(deck: Deck, d: &LiveDeckSnapshot, empty: bool, key: String) -> El {
    let n = deck.number();
    let on = d.sync_enabled;
    let base = row()
        .size(60.0, 32.0)
        .center()
        .radius(6.0)
        .fill(if on { ink() } else { ctl() })
        .hover_fill(if on { sec() } else { ctl_h() })
        .child(
            text("SYNC")
                .font(TextStyle::new(11.5, 750.0).tracking(0.7))
                .color(if on { inv_ink() } else { sec() }),
        );
    let shortcut = if deck == Deck::One { 2 } else { 9 };
    press(base, format!("Sync deck {n} ({shortcut})"), key, empty, move |s| {
        engine::toggle_sync(s, deck);
    })
}

fn tempo_readout(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let bpm = engine::effective_bpm(s, snap, deck.index());
    text(if bpm > 0.0 { format!("{bpm:.2}") } else { "--".into() })
        .font(TextStyle::new(16.0, 650.0).features(TABULAR))
        .color(ink())
}

fn tempo_menu_button(s: &State, deck: Deck, d: &LiveDeckSnapshot, key: String) -> El {
    let n = deck.number();
    let open = s.practise.popover == Some(PopoverKind::Tempo(deck));
    let fg = if open { ink() } else { mut_fg() };
    let base = row()
        .h(24.0)
        .pl(6.0)
        .pr(3.0)
        .gap(1.0)
        .center()
        .radius(6.0)
        .fill(if open { ctl() } else { Color::TRANSPARENT })
        .hover_fill(ctl())
        .child(
            text(engine::deck_pitch_text(d))
                .font(TextStyle::new(11.0, 600.0).features(TABULAR))
                .color(fg),
        )
        .child(icon("chevronDown", 12.0, fg));
    press(base, format!("Tempo deck {n}"), key, false, move |s| {
        engine::toggle_popover(s, PopoverKind::Tempo(deck));
    })
}

fn inner_edge(deck: Deck) -> [f32; 4] {
    match deck {
        Deck::One => [0.0, 1.0, 0.0, 0.0],
        Deck::Two => [0.0, 0.0, 0.0, 1.0],
    }
}

fn mini_strip(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let n = deck.number();
    let d = &snap.decks[deck.index()];
    let empty = loaded_track(s, deck, d).is_none();
    col()
        .w(84.0)
        .center()
        .border_sides(inner_edge(deck), line())
        .child(sync_button(deck, d, empty, format!("deck-{n}-sync-mini")))
        .child(tempo_readout(s, deck, snap).mt(8.0))
        .child(tempo_menu_button(s, deck, d, format!("deck-{n}-tempo-mini")).mt(1.0))
}

fn title_block(s: &State, deck: Deck, snap: &LiveEngineSnapshot, id: Id) -> El {
    let (title, artist, ..) = engine::track_meta(s, Some(id));
    let bpm = engine::base_bpm(s, snap, deck.index());
    let energy = s
        .practise
        .deck_analyses
        .get(&id)
        .and_then(|a| a.track_brain.as_ref())
        .map(|m| m.energy_1_10)
        .or_else(|| s.facts.get(&id)?.energy_1_10)
        .filter(|v| *v > 0.0);
    let mut tip = title.clone();
    if !artist.is_empty() {
        tip = format!("{tip}\n{artist}");
    }
    if let Some(energy) = energy {
        tip = format!("{tip}\nEnergy {energy:.1} / 10");
    }
    let meta = |value: String| {
        text(value)
            .font(TextStyle::new(12.0, 500.0))
            .color(mut_fg())
    };
    let mut sub = row().h(15.0).center_y().gap(8.0).min_w(0.0);
    if !artist.is_empty() {
        sub = sub.child(meta(artist).shrink().truncate());
        if bpm > 0.0 {
            sub = sub.child(el().w(1.0).h(12.0).fill(line2()));
        }
    }
    if bpm > 0.0 {
        sub = sub.child(meta(format!("{bpm:.0} BPM")));
    }
    col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .help(tip)
        .child(
            text(title)
                .font(TextStyle::new(15.0, 650.0))
                .color(ink())
                .truncate(),
        )
        .child(sub)
}

fn time_button(s: &State, deck: Deck, d: &LiveDeckSnapshot, id: Id) -> El {
    let n = deck.number();
    let remain = s.practise.deck_ui[deck.index()].remain;
    let duration = if d.duration_sec > 0.0 {
        d.duration_sec
    } else {
        engine::track_meta(s, Some(id)).4
    };
    let (clock, hundredths) = if remain {
        format_time_parts(duration - d.position_sec, true)
    } else {
        format_time_parts(d.position_sec, false)
    };
    let (split, end) = (clock.len(), clock.len() + hundredths.len());
    let base = row()
        .h(32.0)
        .mx(4.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .hover_fill(ctl())
        .child(
            text(format!("{clock}{hundredths}"))
                .font(TextStyle::new(17.0, 600.0).features(TABULAR))
                .color(ink())
                .spans(vec![Span::new(split, end).size(12.0).color(mut_fg())]),
        );
    press(
        base,
        if remain { "Time left" } else { "Time played" },
        format!("deck-{n}-time"),
        false,
        move |s| {
            let ui = &mut s.practise.deck_ui[deck.index()];
            ui.remain = !ui.remain;
        },
    )
}

fn section_block(section: Option<&Section>) -> El {
    let block = col()
        .w(104.0)
        .h(40.0)
        .px(14.0)
        .justify_center()
        .items_end()
        .gap(4.0)
        .border_sides([0.0, 0.0, 0.0, 1.0], line());
    let Some(section) = section else {
        return block;
    };
    block
        .children(section.bars_left.clone().map(|bars| {
            text(bars)
                .font(TextStyle::new(14.0, 600.0).features(TABULAR))
                .color(ink())
        }))
        .child(
            text(section.name.clone())
                .font(TextStyle::new(12.5, 650.0))
                .color(section.tone.text)
                .max_w(75.0)
                .truncate(),
        )
}

fn key_block(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let n = deck.number();
    let d = &snap.decks[deck.index()];
    let camelot = engine::deck_current_key(s, snap, deck.index());
    let format = s.practise.prefs.key_fmt;
    let shift = d.key_shift_semitones.round() as i32;
    let mut value = row()
        .h(20.0)
        .min_w(36.0)
        .px(6.0)
        .gap(3.0)
        .center()
        .radius(6.0)
        .hover_fill(ctl())
        .child(
            text(camelot.map_or_else(|| "--".into(), |key| engine::format_key(key, format)))
                .font(TextStyle::new(15.0, 750.0))
                .color(camelot.map_or_else(mut_fg, |key| key.color())),
        );
    if shift != 0 {
        value = value.child(
            text(format!("{shift:+}"))
                .font(TextStyle::new(11.0, 650.0))
                .color(mut_fg()),
        );
    }
    let value = press(
        value,
        match format {
            KeyFmt::Camelot => "Show the key as letters",
            KeyFmt::Musical => "Show the key as numbers",
        },
        format!("deck-{n}-key"),
        false,
        |s| {
            s.practise.prefs.key_fmt = match s.practise.prefs.key_fmt {
                KeyFmt::Camelot => KeyFmt::Musical,
                KeyFmt::Musical => KeyFmt::Camelot,
            };
            engine::save_prefs(s);
        },
    )
    .on_double_press(move |s: &mut State| engine::set_key_shift(s, deck, 0.0));
    let arrow = |glyph: &str, label: &str, key: &str, delta: i32| {
        press(
            el().size(20.0, 20.0)
                .center()
                .radius(6.0)
                .hover_fill(ctl())
                .child(icon(glyph, 12.0, mut_fg())),
            format!("{label} deck {n}"),
            format!("deck-{n}-{key}"),
            false,
            move |s| engine::shift_key(s, deck, delta),
        )
    };
    let locked = d.key_lock;
    let lock = press(
        row()
            .size(36.0, 20.0)
            .center()
            .radius(6.0)
            .border(1.0, if locked { ink() } else { line2() })
            .hover_fill(ctl())
            .child(
                text("KEY")
                    .font(TextStyle::new(10.0, 700.0).tracking(0.8))
                    .color(if locked { ink() } else { mut_fg() }),
            ),
        if locked { "Key lock on" } else { "Key lock off" },
        format!("deck-{n}-keylock"),
        false,
        move |s| engine::toggle_key_lock(s, deck),
    );
    col()
        .w(82.0)
        .h(40.0)
        .pl(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 0.0, 1.0], line())
        .child(value)
        .child(
            row()
                .gap(1.0)
                .child(arrow("chevronLeft", "Key down", "keydown", -1))
                .child(lock)
                .child(arrow("chevronRight", "Key up", "keyup", 1)),
        )
}

pub(super) fn deck_head(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let d = &snap.decks[deck.index()];
    let lay = &s.practise.prefs.layout;
    let expanded = lay.expand_visible();
    let content = col().grow(1.0).min_w(0.0).px(12.0).py(8.0);
    let content = if let Some(id) = loaded_track(s, deck, d) {
        let mut header = row()
            .h(40.0)
            .center_y()
            .child(kit::cover(s, id, 36.0).mr(10.0))
            .child(title_block(s, deck, snap, id))
            .child(time_button(s, deck, d, id));
        if !expanded {
            header = header.child(section_block(current_section(s, deck, snap).as_ref()));
        }
        content
            .child(header.child(key_block(s, deck, snap)))
            .child(super::waveforms::deck_overview(s, deck, snap).mt(6.0))
            .child(super::waveforms::section_chips(s, deck, snap).mt(3.0))
    } else {
        content
            .child(
                row().h(40.0).center_y().child(
                    el().size(36.0, 36.0)
                        .radius(4.0)
                        .fill(ctl())
                        .center()
                        .child(icon("logo", 16.0, MUTED)),
                ),
            )
            .child(el().h(55.0))
    };
    let mut parts = vec![content];
    if lay.lib == LibMode::Expanded {
        parts.insert(0, mini_strip(s, deck, snap));
    }
    let base = if lay.is_vertical() {
        row().w_full()
    } else {
        row().grow(1.0).min_w(0.0)
    };
    let base = if deck == Deck::One && !expanded {
        base.border_sides([0.0, 1.0, 0.0, 0.0], line())
    } else {
        base
    };
    accepts_track(mirrored(base, deck, parts), s, deck)
}

fn tempo_strip(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let n = deck.number();
    let d = &snap.decks[deck.index()];
    let empty = loaded_track(s, deck, d).is_none();
    let position = 0.5 - (d.pitch_percent / d.tempo_range.max(1.0)).clamp(-1.0, 1.0) * 0.5;
    let fader = controls::vertical_fader(
        &format!("Tempo deck {n}"),
        format!("deck-{n}-tempo-fader"),
        position,
        0.5,
        true,
        move |s, value| {
            let pitch = (0.5 - value) * 2.0;
            let pitch = if pitch.abs() < 0.025 { 0.0 } else { pitch };
            ensure_engine(s).set_pitch(deck, pitch);
            publish_live_state(s);
        },
    );
    let lock = col()
        .w(14.0)
        .justify_center()
        .child(icon("note", 14.0, if d.key_lock { ink() } else { line2() }));
    let lock = match deck {
        Deck::One => lock.pin(None, Some(0.0), Some(3.0), Some(0.0)),
        Deck::Two => lock.pin(Some(3.0), Some(0.0), None, Some(0.0)),
    };
    let nudge = |glyph: &str, label: &str, key: &str, delta: f32| {
        press(
            el().size(32.0, 32.0)
                .center()
                .radius(6.0)
                .hover_fill(ctl())
                .child(icon(glyph, 16.0, mut_fg())),
            format!("{label} deck {n}"),
            format!("deck-{n}-{key}"),
            empty,
            move |s| engine::nudge_tempo(s, deck, delta),
        )
    };
    col()
        .w(84.0)
        .pt(10.0)
        .pb(6.0)
        .items_center()
        .border_sides(inner_edge(deck), line())
        .child(sync_button(deck, d, empty, format!("deck-{n}-sync")))
        .child(tempo_readout(s, deck, snap).mt(8.0))
        .child(tempo_menu_button(s, deck, d, format!("deck-{n}-tempo")).mt(1.0))
        .child(
            row()
                .w(84.0)
                .grow(1.0)
                .min_h(0.0)
                .mt(6.0)
                .justify_center()
                .child(col().w(44.0).child(fader))
                .child(lock),
        )
        .child(
            row()
                .gap(2.0)
                .child(nudge("minus", "Slower", "tempo-down", -0.1))
                .child(nudge("plus", "Faster", "tempo-up", 0.1)),
        )
}

fn disc(shape: Shape, center: f32, radius: f32, color: Color) -> Shape {
    let corner = center - radius;
    shape.rounded_rect([corner, corner, radius * 2.0, radius * 2.0], radius, color)
}

fn arc(center: f32, radius: f32, start: f32, sweep: f32) -> Vec<[f32; 2]> {
    (0..=64)
        .map(|i| {
            let angle = start + sweep * i as f32 / 64.0;
            [center + radius * angle.cos(), center + radius * angle.sin()]
        })
        .collect()
}

fn vinyl_record(size: f32) -> El {
    canvas_with(move |_, _| {
        let r = size * 0.5;
        let vinyl = srgb_color(0x0a, 0x0a, 0x0c);
        let mut shape = disc(Shape::new(), r, r - 0.75, srgb_color(0x3b, 0x3b, 0x3d));
        shape = disc(shape, r, r - 2.25, vinyl);
        let grooves = (r * 0.51 / 2.6) as usize;
        for i in (0..grooves).rev() {
            let radius = r * 0.44 + i as f32 * 2.6;
            let shade = 16 + (i * 7 % 5) as u8 * 2;
            shape = disc(shape, r, radius + 0.5, srgb_color(shade, shade, shade + 2));
            shape = disc(shape, r, radius - 0.5, vinyl);
        }
        disc(shape, r, r * 0.37 + 1.0, Color::BLACK)
    })
    .size(size, size)
}

fn vinyl_marker(size: f32, angle: f32) -> El {
    canvas_with(move |_, _| {
        let r = size * 0.5;
        let (sin, cos) = angle.sin_cos();
        let bar = |from: f32, to: f32, half: f32| {
            [[from, -half], [to, -half], [to, half], [from, half]]
                .map(|[x, y]| [r + x * cos - y * sin, r + x * sin + y * cos])
        };
        Shape::new()
            .fill(bar(r * 0.41 - 1.0, r * 0.93 + 1.0, r * 0.045 + 1.0), Color::BLACK.alpha(0.5))
            .fill(bar(r * 0.41, r * 0.93, r * 0.045), ink())
            .rounded_rect([r - 2.2, r - 2.2, 4.4, 4.4], 2.2, srgb_color(0xe9, 0xea, 0xee))
    })
    .absolute(0.0, 0.0)
    .size(size, size)
}

fn vinyl_jog(s: &State, deck: Deck, track: Option<Id>, size: f32, angle: f32) -> El {
    let label = size * 0.37;
    let art = match track {
        Some(id) => kit::cover(s, id, label),
        None => el().size(label, label).fill(ctl()),
    };
    let inset = (size - label) * 0.5;
    el().size(size, size)
        .child(memo(
            format!("deck-{}-record", deck.number()),
            size.to_bits(),
            move || vinyl_record(size),
        ))
        .child(
            art.radius(label * 0.5)
                .clip_rounded(label * 0.5)
                .absolute(inset, inset)
                .rotate(angle)
                .rotate_motion(Anim::INSTANT),
        )
        .child(vinyl_marker(size, angle))
}

fn platter_ring(size: f32) -> El {
    canvas_with(move |_, _| {
        let r = size * 0.5;
        let plate = srgb_color(0x10, 0x11, 0x14);
        let mut shape = disc(Shape::new(), r, r - 0.75, srgb_color(0x40, 0x41, 0x43));
        shape = disc(shape, r, r - 2.25, plate);
        for i in 0..72 {
            let (sin, cos) = (i as f32 / 72.0 * TAU).sin_cos();
            let from = r * if i % 6 == 0 { 0.905 } else { 0.935 };
            let to = r * 0.97;
            shape = shape.line(
                [r + cos * from, r + sin * from],
                [r + cos * to, r + sin * to],
                1.0,
                LineCap::Butt,
                Color::WHITE.alpha(0.14),
            );
        }
        shape = disc(shape, r, r * 0.8 + 1.75, srgb_color(0x36, 0x37, 0x3a));
        shape = disc(shape, r, r * 0.8 - 1.75, plate);
        shape = disc(shape, r, r * 0.68 + 0.5, srgb_color(0x1c, 0x1c, 0x1e));
        disc(shape, r, r * 0.68 - 0.5, well())
    })
    .size(size, size)
}

fn platter_text(size: f32, offset: f32, value: String, font: f32, weight: f32, color: Color) -> El {
    let height = font * 1.4;
    row()
        .absolute(0.0, (size - height) * 0.5 + offset)
        .size(size, height)
        .center()
        .child(
            text(value)
                .font(TextStyle::new(font, weight).features(TABULAR))
                .color(color),
        )
}

fn platter_jog(
    s: &State,
    deck: Deck,
    snap: &LiveEngineSnapshot,
    track: Option<Id>,
    size: f32,
    angle: f32,
) -> El {
    let d = &snap.decks[deck.index()];
    let large = s.practise.prefs.layout.jog == JogStyle::Cdj;
    let bpm = engine::effective_bpm(s, snap, deck.index());
    let bpm_text = if bpm > 0.0 { format!("{bpm:.2}") } else { "--".into() };
    let bpm_color = if track.is_some() { ink() } else { mut_fg() };
    let small = |scale: f32| (size * scale).max(10.0);
    let pitch = engine::deck_pitch_text(d);
    let mut platter = el()
        .size(size, size)
        .child(memo(
            format!("deck-{}-platter", deck.number()),
            size.to_bits(),
            move || platter_ring(size),
        ))
        .child(
            canvas_with(move |_, _| {
                let r = size * 0.5;
                Shape::new().stroke(arc(r, r * 0.8, angle, TAU * 0.4), 3.5, ink())
            })
            .absolute(0.0, 0.0)
            .size(size, size),
        );
    if large {
        let pitch = if size >= 170.0 {
            format!("{pitch}    ±{:.0} %", d.tempo_range)
        } else {
            pitch
        };
        platter = platter
            .child(platter_text(size, -size * 0.215, "BPM".into(), small(0.045), 750.0, mut_fg()))
            .child(platter_text(size, -size * 0.1, bpm_text, size * 0.135, 700.0, bpm_color))
            .child(platter_text(size, size * 0.015, pitch, small(0.055), 650.0, mut_fg()))
            .child(
                el().absolute(size * 0.3, size * 0.565)
                    .size(size * 0.4, 1.0)
                    .fill(Color::WHITE.alpha(0.12)),
            );
    } else {
        platter = platter
            .child(platter_text(size, -size * 0.175, pitch, small(0.06), 650.0, mut_fg()))
            .child(platter_text(size, -size * 0.05, bpm_text, size * 0.135, 700.0, bpm_color));
    }
    let Some(section) = current_section(s, deck, snap) else {
        return platter;
    };
    let y = size * if large { 0.135 } else { 0.085 };
    platter
        .child(platter_text(size, y, section.name, small(0.066), 700.0, section.tone.text))
        .children(section.bars_left.map(|bars| {
            platter_text(size, y + (size * 0.09).max(11.5), bars, small(0.06), 650.0, sec())
        }))
}

fn jog_wheel(s: &State, deck: Deck, snap: &LiveEngineSnapshot, size: f32) -> El {
    let n = deck.number();
    let d = &snap.decks[deck.index()];
    let track = loaded_track(s, deck, d);
    let angle = ((d.position_sec * TURNS_PER_SEC).fract() * f64::from(TAU)) as f32;
    let wheel = if s.practise.prefs.layout.jog == JogStyle::Vinyl {
        vinyl_jog(s, deck, track, size, angle)
    } else {
        platter_jog(s, deck, snap, track, size, angle)
    };
    let wheel = wheel
        .key(format!("deck-{n}-jog"))
        .label(format!("Jog wheel deck {n}"))
        .radius(size * 0.5);
    if track.is_none() {
        return wheel;
    }
    wheel
        .cursor(Cursor::Grab)
        .on_drag(move |s: &mut State, drag, _| {
            let travel = drag.dx - drag.dy;
            if drag.phase == Phase::Move {
                let moved = f64::from((travel - drag.data) * JOG_SEEK_PER_PX);
                let from = engine::current_snapshot(s).decks[deck.index()].position_sec;
                ensure_engine(s).seek(deck, from + moved);
                publish_live_state(s);
            }
            drag.data = travel;
        })
}

pub(super) fn deck_flank(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let d = &snap.decks[deck.index()];
    let lay = &s.practise.prefs.layout;
    let pads = lay.pads_visible(s.practise.show_controls);
    let vertical = lay.is_vertical();
    let middle = !vertical && lay.effective_pos() == WavePos::Middle;
    let mut parts = vec![tempo_strip(s, deck, snap)];
    if pads {
        parts.push(deck_pads(s, deck, d));
    }
    if lay.jog != JogStyle::None {
        let well = row().center();
        let well = if !pads {
            well.grow(1.0).min_w(0.0)
        } else if vertical || middle {
            well.px(8.0)
        } else {
            well.px(14.0)
        };
        let size = lay.jog_diameter(s.practise.show_controls);
        parts.push(well.child(jog_wheel(s, deck, snap, size)));
    }
    parts.push(controls::channel_mixer(s, deck, d));
    let base = row().grow(1.0).min_w(0.0).items_stretch();
    let base = if deck == Deck::One && !vertical && !middle {
        base.border_sides([0.0, 1.0, 0.0, 0.0], line())
    } else {
        base
    };
    accepts_track(mirrored(base, deck, parts), s, deck)
}

struct Pad {
    title: String,
    detail: Option<String>,
    help: String,
    lit: Option<Color>,
}

fn pad_face(pad: &Pad, tight: bool) -> El {
    let on = pad.lit.is_some();
    let mut face = col()
        .grow(1.0)
        .min_w(0.0)
        .center()
        .gap(3.0)
        .radius(6.0)
        .fill(if on { ctl() } else { well() })
        .border(1.0, if on { Color::TRANSPARENT } else { line() })
        .hover_border(line2())
        .child(
            text(pad.title.clone())
                .font(TextStyle::new(if tight { 12.0 } else { 13.0 }, 750.0).features(TABULAR))
                .color(if on { ink() } else { mut_fg() }),
        )
        .children(pad.detail.clone().map(|detail| {
            text(detail)
                .font(TextStyle::new(11.5, 550.0).features(TABULAR))
                .color(mut_fg())
        }));
    if let Some(color) = pad.lit {
        face = face.child(
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .clip_rounded(6.0)
                .child(el().w_full().h(3.0).fill(color)),
        );
    }
    face
}

fn cue_pads(s: &State, deck: Deck, d: &LiveDeckSnapshot, tight: bool) -> Vec<Pad> {
    let analysis = loaded_track(s, deck, d).and_then(|id| s.practise.deck_analyses.get(&id));
    HOT_CUES
        .iter()
        .zip(d.hot_cues)
        .map(|(name, time)| Pad {
            title: (*name).into(),
            detail: time.filter(|_| !tight).map(format_mmss),
            help: if let Some(time) = time {
                format!("Hot cue {name} at {}, right-click clears", format_mmss(time))
            } else {
                format!("Set hot cue {name}")
            },
            lit: time.map(|time| {
                analysis
                    .and_then(|a| engine::section_at(a, time))
                    .map_or_else(ink, |(_, p)| section_tone(&p.label).in_active)
            }),
        })
        .collect()
}

fn loop_pads(d: &LiveDeckSnapshot) -> Vec<Pad> {
    let edges = [("In", "Loop start", d.loop_pending_in.is_some()), ("Out", "Loop end", false)]
        .map(|(title, help, on)| Pad {
            title: title.into(),
            detail: None,
            help: help.into(),
            lit: on.then(ink),
        });
    let sizes = LOOP_PADS.map(|beats| Pad {
        title: format_loop_beats(beats),
        detail: None,
        help: format!("{}-beat loop", format_loop_beats(beats)),
        lit: (d.loop_active && (d.loop_beats - beats).abs() < 0.05).then(ink),
    });
    edges.into_iter().chain(sizes).collect()
}

fn jump_pads() -> Vec<Pad> {
    JUMP_PADS
        .iter()
        .map(|beats| {
            let count = beats.abs();
            let (sign, way) = if *beats < 0 { ("−", "Back") } else { ("+", "Forward") };
            let unit = if count == 1 { "beat" } else { "beats" };
            Pad {
                title: format!("{sign}{count}"),
                detail: None,
                help: format!("{way} {count} {unit}"),
                lit: None,
            }
        })
        .collect()
}

fn stem_pads(d: &LiveDeckSnapshot) -> Vec<Pad> {
    let tone = |section: &str| section_tone(section).in_active;
    let mutes = STEM_PADS.map(|(name, _, stem, section)| Pad {
        title: name.into(),
        detail: None,
        help: format!("{} {}", if d.stem_mutes[stem] { "Unmute" } else { "Mute" }, name.to_lowercase()),
        lit: (!d.stem_mutes[stem]).then(|| tone(section)),
    });
    let solos = STEM_PADS[..3].iter().map(|(name, short, stem, section)| {
        let alone = (0..4).all(|i| d.stem_mutes[i] == (i != *stem));
        Pad {
            title: "Solo".into(),
            detail: Some((*short).into()),
            help: format!("Solo {}", name.to_lowercase()),
            lit: alone.then(|| tone(section)),
        }
    });
    let all = Pad {
        title: "All on".into(),
        detail: None,
        help: "Unmute every stem".into(),
        lit: None,
    };
    mutes.into_iter().chain(solos).chain([all]).collect()
}

fn pad_pressed(s: &mut State, deck: Deck, mode: PadMode, slot: usize) {
    match (mode, slot) {
        (PadMode::Cue, _) => engine::hot_cue_press(s, deck, slot, false),
        (PadMode::Loop, 0) => engine::loop_in(s, deck),
        (PadMode::Loop, 1) => engine::loop_out(s, deck),
        (PadMode::Loop, _) => engine::loop_beats_toggle(s, deck, LOOP_PADS[slot - 2]),
        (PadMode::Jump, _) => engine::jump_beats(s, deck, f64::from(JUMP_PADS[slot])),
        (PadMode::Stems, 0..=3) => {
            ensure_engine(s).toggle_stem_mute(deck, STEM_PADS[slot].2);
            publish_live_state(s);
        }
        (PadMode::Stems, 4..=6) => engine::solo_stem(s, deck, STEM_PADS[slot - 4].2),
        (PadMode::Stems, _) => engine::all_stems_on(s, deck),
    }
}

fn separate_stems(s: &State, deck: Deck, track: Option<Id>) -> El {
    let n = deck.number();
    let loading = s.practise.stems_loading[deck.index()];
    let label = if loading { "Separating…" } else { "Separate stems" };
    let base = row()
        .h(32.0)
        .px(10.0)
        .center()
        .radius(6.0)
        .fill(ctl())
        .hover_fill(ctl_h())
        .child(text(label).font(TextStyle::new(12.5, 600.0)).color(sec()));
    row().grow(1.0).min_h(0.0).max_h(236.0).center().child(press(
        base,
        label,
        format!("deck-{n}-separate-stems"),
        loading || track.is_none(),
        move |s| {
            if let Some(id) = track {
                engine::request_deck_stems(s, deck, id);
            }
        },
    ))
}

pub(super) fn deck_pads(s: &State, deck: Deck, d: &LiveDeckSnapshot) -> El {
    let n = deck.number();
    let lay = &s.practise.prefs.layout;
    let narrow = lay.is_vertical() || lay.effective_pos() == WavePos::Middle;
    let tight = narrow || lay.jog == JogStyle::Cdj;
    let track = loaded_track(s, deck, d);
    let mode = s.practise.deck_ui[deck.index()].pad_mode;
    let mut modes = seg_track();
    for (label, value) in [
        ("Cue", PadMode::Cue),
        ("Loop", PadMode::Loop),
        ("Jump", PadMode::Jump),
        ("Stems", PadMode::Stems),
    ] {
        let button = seg_btn(
            label,
            format!("deck-{n}-pads-{}", label.to_lowercase()),
            mode == value,
            false,
            move |s| s.practise.deck_ui[deck.index()].pad_mode = value,
        );
        modes = modes.child(if tight { button.px(6.0) } else { button });
    }
    let (outer, inner) = if narrow { (8.0, 8.0) } else { (12.0, 0.0) };
    let (left, right, modes) = match deck {
        Deck::One => (outer, inner, modes.self_start()),
        Deck::Two => (inner, outer, modes.self_end()),
    };
    let panel = col()
        .grow(1.0)
        .min_w(0.0)
        .py(12.0)
        .pl(left)
        .pr(right)
        .gap(8.0)
        .child(modes);
    let pads = match mode {
        PadMode::Cue => cue_pads(s, deck, d, tight),
        PadMode::Loop => loop_pads(d),
        PadMode::Jump => jump_pads(),
        PadMode::Stems if d.stems_ready => stem_pads(d),
        PadMode::Stems => return panel.child(separate_stems(s, deck, track)),
    };
    let mut grid = col().grow(1.0).min_h(0.0).max_h(236.0).gap(6.0);
    for (line_index, faces) in pads.chunks(4).enumerate() {
        let mut line = row().grow(1.0).min_h(0.0).gap(6.0).items_stretch();
        for (column, pad) in faces.iter().enumerate() {
            let slot = line_index * 4 + column;
            let face = press(
                pad_face(pad, tight),
                format!("{} deck {n}", pad.help),
                format!("deck-{n}-pad-{slot}"),
                track.is_none(),
                move |s| pad_pressed(s, deck, mode, slot),
            );
            line = line.child(if mode == PadMode::Cue && pad.lit.is_some() {
                face.on_secondary_press(move |s: &mut State, _, _| {
                    engine::hot_cue_press(s, deck, slot, true);
                })
            } else {
                face
            });
        }
        grid = grid.child(line);
    }
    panel.child(grid)
}

fn captioned(buttons: Vec<El>, caption: String) -> El {
    col()
        .gap(2.0)
        .child(row().h(32.0).gap(2.0).children(buttons))
        .child(
            row().h(12.0).center().child(
                text(caption)
                    .font(TextStyle::new(10.0, 750.0).tracking(1.0))
                    .color(mut_fg())
                    .shrink()
                    .truncate(),
            ),
        )
}

fn transport_deck(s: &State, deck: Deck, snap: &LiveEngineSnapshot) -> El {
    let n = deck.number();
    let d = &snap.decks[deck.index()];
    let ui = &s.practise.deck_ui[deck.index()];
    let empty = loaded_track(s, deck, d).is_none();
    let keys = match deck {
        Deck::One => ["1", "Q", "A", "S", "D", "Z", "X"],
        Deck::Two => ["0", "P", "L", "J", "K", ",", "."],
    };
    let face = |width: f32| {
        row()
            .size(width, 32.0)
            .center()
            .radius(6.0)
            .fill(ctl())
            .hover_fill(ctl_h())
    };
    let word = |label: String, color: Color| {
        text(label)
            .font(TextStyle::new(12.5, 700.0).features(TABULAR))
            .color(color)
    };
    let glyph_button = |width: f32, glyph: &str, help: String, key: &str, action: fn(&mut State, Deck)| {
        press(
            face(width).child(icon(glyph, 16.0, sec())),
            help,
            format!("deck-{n}-{key}"),
            empty,
            move |s| action(s, deck),
        )
    };
    let menu_button = |help: String, key: &str, kind: PopoverKind| {
        let open = s.practise.popover.as_ref() == Some(&kind);
        let base = face(24.0).child(icon("chevronDown", 12.0, if open { ink() } else { mut_fg() }));
        let base = if open { base.fill(ctl_h()).border(1.0, line2()) } else { base };
        press(base, help, format!("deck-{n}-{key}"), empty, move |s| {
            engine::toggle_popover(s, kind.clone());
        })
    };

    let play_face = face(88.0).child(icon(
        if d.playing { "pause" } else { "play" },
        16.0,
        if d.playing { play_green() } else { ink() },
    ));
    let play = press(
        if d.playing { play_face.border(2.0, play_green()) } else { play_face },
        format!("{} deck {n} ({})", if d.playing { "Pause" } else { "Play" }, keys[0]),
        format!("deck-{n}-play"),
        empty,
        move |s| engine::toggle_play(s, deck),
    );
    let cue = captioned(
        vec![
            press(
                face(48.0).child(word("Set".into(), ink())),
                format!("Set the cue here deck {n}"),
                format!("deck-{n}-cueset"),
                empty,
                move |s| engine::set_cue_here(s, deck),
            ),
            glyph_button(
                40.0,
                "jump",
                format!("Go to the cue deck {n} ({})", keys[1]),
                "cuejump",
                engine::jump_to_cue,
            ),
            menu_button(
                format!("Cue point deck {n}"),
                "cuemenu",
                PopoverKind::CueMenu(deck),
            ),
        ],
        if ui.cue_tag.is_empty() { "CUE".into() } else { ui.cue_tag.to_uppercase() },
    )
    .w(116.0);
    let loop_value = face(48.0).child(word(
        format_loop_beats(d.loop_beats),
        if d.loop_active { inv_ink() } else { ink() },
    ));
    let loops = captioned(
        vec![
            glyph_button(
                30.0,
                "chevronLeft",
                format!("Halve loop deck {n} ({})", keys[3]),
                "loop-half",
                engine::loop_half,
            ),
            press(
                if d.loop_active {
                    loop_value.fill(ink()).hover_fill(sec())
                } else {
                    loop_value
                },
                format!("Loop on or off deck {n} ({})", keys[2]),
                format!("deck-{n}-loop"),
                empty,
                move |s| engine::toggle_loop(s, deck),
            ),
            glyph_button(
                30.0,
                "chevronRight",
                format!("Double loop deck {n} ({})", keys[4]),
                "loop-double",
                engine::loop_double,
            ),
        ],
        "LOOP".into(),
    );
    let jumps = captioned(
        vec![
            glyph_button(
                40.0,
                "rew",
                format!("Jump back deck {n} ({})", keys[5]),
                "jump-back",
                |s, deck| engine::jump_step(s, deck, false),
            ),
            glyph_button(
                40.0,
                "ff",
                format!("Jump forward deck {n} ({})", keys[6]),
                "jump-forward",
                |s, deck| engine::jump_step(s, deck, true),
            ),
            menu_button(
                format!("Jump size deck {n}"),
                "jumpmenu",
                PopoverKind::JumpMenu(deck),
            ),
        ],
        ui.jump.caption(),
    );
    let gap = || spacer().min_w(12.0);
    let base = row().grow(1.0).min_w(0.0).items_start();
    let base = match deck {
        Deck::One => base.pl(12.0),
        Deck::Two => base.pr(12.0),
    };
    mirrored(
        base,
        deck,
        vec![
            mirrored(row().gap(8.0).items_start(), deck, vec![play, cue]),
            gap(),
            loops,
            gap(),
            jumps,
            gap(),
        ],
    )
}

pub(super) fn transport_bar(s: &State, snap: &LiveEngineSnapshot) -> El {
    row()
        .w_full()
        .h(56.0)
        .pt(8.0)
        .items_start()
        .fill(surface())
        .border_sides([1.0, 0.0, 1.0, 0.0], line())
        .child(transport_deck(s, Deck::One, snap))
        .child(controls::crossfader(snap.crossfader))
        .child(transport_deck(s, Deck::Two, snap))
}
