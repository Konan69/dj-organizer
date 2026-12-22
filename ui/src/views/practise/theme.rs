use rune::{Color, El, TextStyle, el, row, text};

use crate::kit::icon;
use crate::{State, clickable};

pub(crate) fn srgb_color(r: u8, g: u8, b: u8) -> Color {
    srgb_alpha(r, g, b, 1.0)
}

pub(crate) fn srgb_alpha(r: u8, g: u8, b: u8, a: f32) -> Color {
    fn lin(v: u8) -> f32 {
        let c = f32::from(v) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }
    Color {
        r: lin(r),
        g: lin(g),
        b: lin(b),
        a,
    }
}

// Authoritative Decks design tokens (from headroom-decks-design/src.html)
pub(super) fn bg() -> Color { srgb_color(0x15, 0x16, 0x19) }
pub(super) fn surface() -> Color { srgb_color(0x1b, 0x1c, 0x20) }
pub(super) fn raised() -> Color { srgb_color(0x21, 0x23, 0x29) }
pub(super) fn pop_bg() -> Color { srgb_color(0x25, 0x27, 0x2e) }
pub(super) fn ctl() -> Color { srgb_color(0x2b, 0x2d, 0x34) }
pub(super) fn ctl_h() -> Color { srgb_color(0x38, 0x3b, 0x45) }
pub(super) fn well() -> Color { srgb_color(0x08, 0x08, 0x0a) }
pub(super) fn ink() -> Color { srgb_color(0xf4, 0xf5, 0xf9) }
pub(super) fn inv_ink() -> Color { srgb_color(0x10, 0x11, 0x14) }
pub(super) fn sec() -> Color { srgb_color(0xc3, 0xc6, 0xce) }
pub(super) fn mut_fg() -> Color { srgb_color(0x9a, 0x9f, 0xab) }
pub(super) fn line() -> Color { srgb_alpha(217, 230, 255, 0.09) }
pub(super) fn line2() -> Color { srgb_alpha(217, 230, 255, 0.16) }
pub(super) fn accent() -> Color { srgb_color(0xff, 0x77, 0x5f) }
pub(super) fn play_green() -> Color { srgb_color(0x38, 0xdb, 0x7e) }
pub(super) fn cue_amber() -> Color { srgb_color(0xf2, 0xa2, 0x38) }
pub(super) fn rec_red() -> Color { srgb_color(0xff, 0x45, 0x3a) }
pub(super) fn sel_bg() -> Color { srgb_color(0x17, 0x34, 0x52) }

// Legacy color helpers used by learn.rs, learn/challenge/screen.rs, player.rs, main.rs
pub(crate) fn rb_black() -> Color { Color::BLACK }
pub(crate) fn rb_bg() -> Color { crate::BG }
pub(crate) fn rb_panel() -> Color { crate::SURFACE }
pub(crate) fn rb_hdr() -> Color { crate::RAISED }
pub(crate) fn rb_well() -> Color { well() }
pub(crate) fn rb_ctrl() -> Color { crate::CONTROL }
pub(crate) fn rb_strip() -> Color { srgb_color(0x0d, 0x0d, 0x10) }
pub(crate) fn rb_gap() -> Color { srgb_color(0x05, 0x05, 0x07) }
pub(crate) fn rb_line() -> Color { line() }
pub(crate) fn rb_hi() -> Color { line2() }
pub(crate) fn rb_ink() -> Color { ink() }
pub(crate) fn rb_sec() -> Color { sec() }
pub(crate) fn rb_dim() -> Color { mut_fg() }
pub(crate) fn rb_blue() -> Color { srgb_color(0x22, 0x94, 0xff) }
pub(crate) fn rb_amber() -> Color { cue_amber() }
pub(crate) fn rb_green() -> Color { play_green() }
pub(crate) fn rb_red() -> Color { rec_red() }
pub(crate) fn rb_sel() -> Color { sel_bg() }

#[derive(Clone, Copy)]
pub(super) struct SectionTone {
    pub(super) base: Color,
    pub(super) out_active: Color,
    pub(super) in_active: Color,
    pub(super) out_inactive: Color,
    pub(super) in_inactive: Color,
    pub(super) tag_bg: Color,
    pub(super) tag_fg: Color,
    pub(super) text: Color,
}

fn mix_rgb(a: [u8; 3], b: [u8; 3], k: f32) -> [u8; 3] {
    [
        (f32::from(a[0]) + (f32::from(b[0]) - f32::from(a[0])) * k).round() as u8,
        (f32::from(a[1]) + (f32::from(b[1]) - f32::from(a[1])) * k).round() as u8,
        (f32::from(a[2]) + (f32::from(b[2]) - f32::from(a[2])) * k).round() as u8,
    ]
}

const SEC_RGB: [[u8; 3]; 6] = [
    [0x3f, 0x8c, 0xff], // 0: Intro / Outro (blue)
    [0x22, 0xb0, 0x7d], // 1: Verse / Groove (green)
    [0xf0, 0x8c, 0x1e], // 2: Build / Up (amber)
    [0xf2, 0x48, 0x7a], // 3: Drop / Chorus (magenta-red)
    [0x8a, 0x79, 0xf5], // 4: Bridge / Breakdown (violet)
    [0x3f, 0x8c, 0xff], // 5: Outro / Ending (blue)
];

pub(super) fn section_index(label: &str) -> usize {
    let first = label
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match first.as_str() {
        "intro" | "in" => 0,
        "verse" | "verse1" | "verse2" | "v1" | "v2" | "groove" | "instrumental" | "inst" => 1,
        "up" | "build" | "buildup" | "pre-chorus" | "prechorus" => 2,
        "chorus" | "drop" | "post-chorus" | "postchorus" => 3,
        "bridge" | "breakdown" | "down" | "break" => 4,
        "outro" | "out" | "trim" => 5,
        _ => 1,
    }
}

pub(super) fn section_tone(label: &str) -> SectionTone {
    let c = SEC_RGB[section_index(label)];
    let d = mix_rgb(c, [0, 0, 0], 0.14);
    let l = mix_rgb(c, [255, 255, 255], 0.50);
    let tbg = mix_rgb(c, [8, 8, 10], 0.62);
    let tfg = mix_rgb(c, [255, 255, 255], 0.40);
    let txt = mix_rgb(c, [255, 255, 255], 0.30);
    SectionTone {
        base: srgb_color(c[0], c[1], c[2]),
        out_active: srgb_color(d[0], d[1], d[2]),
        in_active: srgb_color(l[0], l[1], l[2]),
        out_inactive: srgb_alpha(d[0], d[1], d[2], 0.60),
        in_inactive: srgb_alpha(l[0], l[1], l[2], 0.55),
        tag_bg: srgb_color(tbg[0], tbg[1], tbg[2]),
        tag_fg: srgb_color(tfg[0], tfg[1], tfg[2]),
        text: srgb_color(txt[0], txt[1], txt[2]),
    }
}

pub(super) fn display_section_name(label: &str) -> String {
    let mut s = label.trim().to_lowercase();
    if let Some(first) = s.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    if s.is_empty() { "Section".into() } else { s }
}

pub(crate) fn phrase_palette(label: &str) -> (Color, Color) {
    let tone = section_tone(label);
    let dark = srgb_color(0x0b, 0x0b, 0x0e);
    (tone.base, dark)
}

/// Legacy button helper used by learn.rs and learn/challenge/screen.rs.
pub(crate) fn control(
    label: &str,
    glyph: &str,
    active: bool,
    key: &str,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let fg = if active { inv_ink() } else { ink() };
    clickable(
        row()
            .h(32.0)
            .px(10.0)
            .center_y()
            .gap(6.0)
            .radius(6.0)
            .fill(if active { accent() } else { ctl() })
            .hover_fill(if active { srgb_color(255, 135, 98) } else { ctl_h() })
            .focus_ring(2.0, 1.0, ink())
            .child(icon(glyph, 16.0, fg))
            .child(text(label).font(TextStyle::new(12.5, 600.0)).color(fg)),
        label,
        key,
        action,
    )
}

/// Primary 32px neutral control button (`radius 6px`, white `.on` state, focus ring).
pub(super) fn btn(
    label: impl Into<String>,
    key: impl Into<String>,
    active: bool,
    disabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let label = label.into();
    let fg = if active { ink() } else { sec() };
    let mut base = row()
        .h(32.0)
        .px(10.0)
        .center_y()
        .gap(6.0)
        .radius(6.0)
        .fill(if active { ctl_h() } else { ctl() })
        .border(1.0, if active { line2() } else { Color::TRANSPARENT })
        .child(text(label.clone()).font(TextStyle::new(12.5, 600.0)).color(fg));
    if disabled {
        base = base.opacity(0.4);
        return base.key(key);
    }
    base = base.hover_fill(ctl_h()).focus_ring(2.0, 1.0, ink());
    clickable(base, label, key, action)
}

/// Primary 32x32 icon button (`radius 6px`, white `.on` state, focus ring).
pub(super) fn icon_btn(
    glyph: &str,
    tooltip: impl Into<String>,
    key: impl Into<String>,
    active: bool,
    disabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let tooltip = tooltip.into();
    let fg = if active { ink() } else { sec() };
    let mut base = el()
        .size(32.0, 32.0)
        .center()
        .radius(6.0)
        .fill(if active { ctl_h() } else { ctl() })
        .border(1.0, if active { line2() } else { Color::TRANSPARENT })
        .help(tooltip.clone())
        .child(icon(glyph, 16.0, fg));
    if disabled {
        base = base.opacity(0.4);
        return base.key(key);
    }
    base = base.hover_fill(ctl_h()).focus_ring(2.0, 1.0, ink());
    clickable(base, tooltip, key, action)
}

/// 32px segmented pill track container (`well` fill, 2px padding, 6px radius).
pub(super) fn seg_track() -> El {
    row()
        .h(32.0)
        .padding(2.0)
        .gap(2.0)
        .radius(6.0)
        .fill(well())
        .border(1.0, line())
        .center_y()
}

/// 28px segment button inside `seg_track()`.
pub(super) fn seg_btn(
    label: impl Into<String>,
    key: impl Into<String>,
    active: bool,
    disabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let label = label.into();
    let fg = if active { ink() } else { mut_fg() };
    let mut base = row()
        .h(28.0)
        .min_w(42.0)
        .px(10.0)
        .center()
        .radius(4.0)
        .fill(if active { ctl_h() } else { Color::TRANSPARENT })
        .border(1.0, if active { line2() } else { Color::TRANSPARENT })
        .child(text(label.clone()).font(TextStyle::new(12.5, 650.0)).color(fg));
    if disabled {
        base = base.opacity(0.35);
        return base.key(key);
    }
    base = base.hover_fill(ctl_h()).focus_ring(2.0, 1.0, ink());
    clickable(base, label, key, action)
}

/// Icon segment button inside `seg_track()`.
pub(super) fn seg_icon_btn(
    glyph: &str,
    tooltip: impl Into<String>,
    key: impl Into<String>,
    active: bool,
    disabled: bool,
    action: impl Fn(&mut State) + 'static,
) -> El {
    let tooltip = tooltip.into();
    let fg = if active { ink() } else { mut_fg() };
    let mut base = row()
        .h(28.0)
        .min_w(42.0)
        .px(10.0)
        .center()
        .radius(4.0)
        .fill(if active { ctl_h() } else { Color::TRANSPARENT })
        .border(1.0, if active { line2() } else { Color::TRANSPARENT })
        .help(tooltip.clone())
        .child(icon(glyph, 16.0, fg));
    if disabled {
        base = base.opacity(0.35);
        return base.key(key);
    }
    base = base.hover_fill(ctl_h()).focus_ring(2.0, 1.0, ink());
    clickable(base, tooltip, key, action)
}

/// Format mm:ss and .cc separately for hundredths-of-a-second deck time display.
pub(super) fn format_time_parts(seconds: f64, negative: bool) -> (String, String) {
    let clamped = seconds.max(0.0);
    let mins = (clamped / 60.0).floor() as u64;
    let rem = clamped - (mins as f64) * 60.0;
    let secs = rem.floor() as u64;
    let hundredths = ((rem * 100.0).floor() as u64) % 100;
    let sign = if negative { "-" } else { "" };
    (format!("{sign}{mins:02}:{secs:02}"), format!(".{hundredths:02}"))
}

pub(super) fn format_mmss(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub(super) fn format_loop_beats(beats: f32) -> String {
    if beats < 0.35 {
        "1/4".into()
    } else if beats < 0.75 {
        "1/2".into()
    } else {
        format!("{}", beats.round() as u32)
    }
}

pub(super) fn format_pitch_pct(pitch_percent: f32) -> String {
    let sign = if pitch_percent >= 0.0 { "+" } else { "" };
    format!("{sign}{pitch_percent:.1} %")
}
