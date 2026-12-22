use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{
    Color, El, Image, ImageCache, LineCap, Pixels, Shape, SurfaceFit, TextStyle, Waker,
    canvas_with, el, oklch, row, text,
};

use crate::{ACCENT, CONTROL, INK, MUTED, SECONDARY, SURFACE, State, WARN, keys};
use backend::Id;

#[derive(Default)]
pub(crate) struct Covers {
    pub(crate) cache: Option<Arc<ImageCache>>,
    wake: Option<Waker>,
    queued: RefCell<HashSet<Id>>,
    loaded: HashMap<Id, (bool, Option<Image>)>,
    accents: HashMap<Id, Color>,
}

impl Covers {
    pub(crate) fn setup(&mut self, wake: Waker) {
        self.cache = Some(Arc::new(ImageCache::new(wake.clone())));
        self.wake = Some(wake);
    }

    pub(crate) fn idle(&self) -> bool {
        self.queued.borrow().is_empty()
    }

    pub(crate) fn accent(&self, track: Id) -> Option<Color> {
        self.accents.get(&track).copied()
    }

    pub(crate) fn poll(s: &mut State) {
        let Some(cache) = s.covers.cache.clone() else {
            return;
        };
        for id in std::mem::take(s.covers.queued.get_mut()) {
            let full = s.covers.loaded.contains_key(&id);
            s.covers.loaded.entry(id).or_default().0 = full;
            let cache = cache.clone();
            s.request(
                move |backend| {
                    let image = if full {
                        cache.load(backend.art(id)?)
                    } else {
                        cache.load_scaled(backend.cover_thumbnail(id)?, 240.0, 2.0)
                    };
                    image.wait().map_err(|error| anyhow::anyhow!("{error}"))?;
                    let color = extract_dominant_color(&image);
                    Ok((image, color))
                },
                move |s, result| {
                    if let Ok((image, color)) = result {
                        if let Some(color) = color {
                            s.covers.accents.insert(id, color);
                        }
                        s.covers.loaded.insert(id, (full, Some(image)));
                    }
                },
            );
        }
    }
}

fn extract_dominant_color(image: &Image) -> Option<Color> {
    image.to_rgba().and_then(|(w, h, rgba)| {
        if w == 0 || h == 0 || rgba.len() < 4 {
            return None;
        }
        let step = ((w * h) as usize / 256).max(1);
        let mut r_sum = 0.0_f64;
        let mut g_sum = 0.0_f64;
        let mut b_sum = 0.0_f64;
        let mut weight_sum = 0.0_f64;
        for px in rgba.chunks_exact(4).step_by(step) {
            if px[3] < 128 {
                continue;
            }
            let r = f64::from(px[0]) / 255.0;
            let g = f64::from(px[1]) / 255.0;
            let b = f64::from(px[2]) / 255.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let sat = if max > 1e-4 { (max - min) / max } else { 0.0 };
            let lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mid_lum = 1.0 - (lum - 0.5).abs() * 1.6;
            let w = (0.05 + sat * sat * 3.5) * mid_lum.max(0.15);
            r_sum += r * w;
            g_sum += g * w;
            b_sum += b * w;
            weight_sum += w;
        }
        if weight_sum <= 1e-6 {
            return None;
        }
        let mut r = (r_sum / weight_sum) as f32;
        let mut g = (g_sum / weight_sum) as f32;
        let mut b = (b_sum / weight_sum) as f32;
        let peak = r.max(g).max(b).max(0.01);
        if peak < 0.45 {
            let boost = 0.45 / peak;
            r = (r * boost).min(1.0);
            g = (g * boost).min(1.0);
            b = (b * boost).min(1.0);
        }
        Some(Color {
            r: srgb_to_linear(r),
            g: srgb_to_linear(g),
            b: srgb_to_linear(b),
            a: 1.0,
        })
    })
}

pub(crate) fn cover(s: &State, track: Id, size: f32) -> El {
    let radius = (size * 0.10).clamp(4.0, 10.0);
    let tile = el().size(size, size).radius(radius).fill(CONTROL);
    let loaded = s.covers.loaded.get(&track);
    if (loaded.is_none() || (size > 240.0 && matches!(loaded, Some((false, Some(_))))))
        && s.covers.queued.borrow_mut().insert(track)
        && let Some(wake) = &s.covers.wake
    {
        wake();
    }
    if let Some((_, Some(image))) = loaded {
        return tile.pixels_fit(image.pixels(), SurfaceFit::Fill);
    }
    tile.center().child(icon("logo", (size * 0.45).min(64.0), MUTED))
}

pub(crate) fn key_badge(key: Option<&str>, small: bool) -> El {
    let parsed = keys::parse(key);
    let (label, fg, bg) = parsed.map_or(("—".into(), MUTED, Color::TRANSPARENT), |key| {
        let fg = key.color();
        let from = SURFACE.to_oklab();
        let to = fg.to_oklab();
        let bg = Color::from_oklab(std::array::from_fn(|i| from[i] * 0.84 + to[i] * 0.16));
        (key.label(), fg, bg)
    });
    let (width, height, font) = if small {
        (36.0, 20.0, 12.0)
    } else {
        (42.0, 24.0, 13.0)
    };
    el().size(width, height)
        .radius(100.0)
        .fill(bg)
        .center()
        .child(text(label).font(TextStyle::new(font, 700.0)).color(fg))
}

/// DaJent calibrated 1-10 Energy color ramp: cool blue -> teal -> amber -> hot coral.
pub(crate) fn energy_color(level: f32) -> Color {
    let t = ((level - 1.0) / 9.0).clamp(0.0, 1.0);
    if t < 0.35 {
        oklch(0.72, 0.12, 235.0)
    } else if t < 0.62 {
        oklch(0.76, 0.14, 165.0)
    } else if t < 0.82 {
        oklch(0.79, 0.15, 78.0)
    } else {
        oklch(0.68, 0.19, 28.0)
    }
}

/// DaJent-style 10-segment Energy meter + numeric score (`1.0 .. 10.0`).
pub(crate) fn energy_meter(energy: Option<f32>, compact: bool) -> El {
    let Some(level) = energy.filter(|v| v.is_finite() && *v > 0.0) else {
        return text("—")
            .font(TextStyle::new(if compact { 12.0 } else { 13.0 }, 500.0))
            .color(MUTED);
    };
    let clamped = level.clamp(1.0, 10.0);
    let lit = clamped.round() as usize;
    let fg = energy_color(clamped);
    let bar_w = if compact { 3.0 } else { 4.0 };
    let bar_h = if compact { 10.0 } else { 12.0 };
    let mut bars = row().center_y().gap(if compact { 1.5 } else { 2.0 });
    for i in 1..=10 {
        let col = if i <= lit {
            energy_color(i as f32)
        } else {
            Color::WHITE.alpha(0.11)
        };
        let seg_h = bar_h * (0.48 + 0.52 * (i as f32 / 10.0));
        bars = bars.child(el().size(bar_w, seg_h).radius(1.0).fill(col));
    }
    row()
        .center_y()
        .gap(6.0)
        .help(format!("Dancefloor energy {clamped:.1} / 10"))
        .child(bars)
        .child(
            text(format!("{clamped:.1}"))
                .font(
                    TextStyle::new(if compact { 11.5 } else { 12.5 }, 650.0)
                        .features("'tnum' 1"),
                )
                .color(fg),
        )
}

thread_local! {
    static ICONS: RefCell<HashMap<&'static str, Pixels>> = RefCell::default();
    static APP_MARK: Pixels = {
        let (w, h, rgba) = rune::image::png_rgba_bytes(include_bytes!("../assets/icon.png"))
            .expect("the bundled app icon is a PNG");
        Pixels::from_rgba(w, h, rgba)
    };
}

pub(crate) fn app_mark(size: f32) -> El {
    APP_MARK.with(|pixels| el().size(size, size).pixels(pixels))
}

fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn spectrum_color([low, mid, high]: [f32; 3]) -> (Color, f32) {
    let bass = Color { r: 1.0, g: 0.07, b: 0.22, a: 1.0 };
    let body = Color { r: 0.49, g: 0.17, b: 1.0, a: 1.0 };
    let air = Color { r: 0.025, g: 0.46, b: 1.0, a: 1.0 };
    let (m, h) = (mid * 1.65, high * 3.0);
    let brightness = h / (low + m + h).max(0.00001);
    (bass.mix(body, m / (low + m).max(0.00001)).mix(air, brightness), brightness)
}

pub(crate) fn wave_column(
    shape: Shape, x: f32, width: f32, mid: f32, height: f32,
    bands: [f32; 3], alpha: f32,
) -> Shape {
    if height < 0.25 {
        return shape;
    }
    let (color, brightness) = spectrum_color(bands);
    let inner = height * (0.24 + 0.5 * brightness);
    shape.rect([x, mid - height, width, height * 2.0], color.alpha(alpha))
        .rect([x, mid - inner, width, inner * 2.0], color.mix(INK, 0.25 + 0.5 * brightness).alpha(alpha))
}

pub(crate) fn waveform_canvas(
    rgb: Arc<Vec<[u8; 3]>>,
    played: Option<f32>,
    big: bool,
) -> El {
    canvas_with(move |[w, h], _| {
        let mut shape = Shape::new().view_box(w, h);
        let n = rgb.len();
        if n == 0 || w <= 1.0 || h <= 1.0 {
            return shape;
        }
        shape = shape.rect([0.0, 0.0, w, h], Color::BLACK);
        let mid = h * 0.5;
        let room = (mid - if big { 4.0 } else { 2.0 }).max(0.0);
        for i in 0..w.floor() as usize {
            let x = i as f32;
            let idx = ((x / w * n as f32) as usize).min(n - 1);
            let bands = rgb[idx].map(|v| f32::from(v) / 255.0);
            let level = bands[0].max(bands[1]).max(bands[2]);
            let alpha = if played.is_some_and(|p| x / w < p) { 0.36 } else { 0.95 };
            shape = wave_column(shape, x, 1.0, mid, room * level, bands, alpha);
        }
        if let Some(p) = played {
            let px = (w * p.clamp(0.0, 1.0)).clamp(1.0, w - 1.0);
            shape = shape
                .rect([px - 2.5, 0.0, 5.0, h], Color::WHITE.alpha(0.18))
                .line([px, 0.0], [px, h], 2.0, LineCap::Butt, Color::WHITE);
        }
        shape
    })
}

pub(crate) fn icon(name: &str, size: f32, color: Color) -> El {
    let node = el().size(size, size);
    let Some((name, paths)) = icon_paths(name) else {
        return node;
    };
    ICONS.with_borrow_mut(|icons| {
        let pixels = icons.entry(name).or_insert_with(|| {
            let stroke = if name == "logo" || name == "plus" { 2.2 } else { 1.75 };
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="{stroke}" stroke-linecap="round" stroke-linejoin="round">{paths}</svg>"#
            );
            let (w, h, rgba) = rune::image::svg_rgba(svg.as_bytes(), 72)
                .expect("the bundled icon is valid SVG");
            Pixels::from_rgba(w, h, rgba)
        });
        node.pixels(pixels).pixels_tint(color)
    })
}

fn icon_paths(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match name {
        "play" => (
            "play",
            r#"<path d="M8 4.5v15l12-7.5z" fill="white" stroke="none" />"#,
        ),
        "pause" => (
            "pause",
            r#"<rect x="6" y="4.5" width="4" height="15" rx="1" fill="white" stroke="none" /><rect x="14" y="4.5" width="4" height="15" rx="1" fill="white" stroke="none" />"#,
        ),
        "plus" => ("plus", r#"<path d="M12 5v14M5 12h14" />"#),
        "check" => ("check", r#"<path d="m5 12.5 4.5 4.5L19 7.5" />"#),
        "x" => ("x", r#"<path d="M6 6l12 12M18 6 6 18" />"#),
        "search" => (
            "search",
            r#"<circle cx="11" cy="11" r="6.5" /><path d="m20 20-4.2-4.2" />"#,
        ),
        "more" => (
            "more",
            r#"<circle cx="5.5" cy="12" r="1.4" fill="white" stroke="none" /><circle cx="12" cy="12" r="1.4" fill="white" stroke="none" /><circle cx="18.5" cy="12" r="1.4" fill="white" stroke="none" />"#,
        ),
        "chevronDown" => ("chevronDown", r#"<path d="m6 9 6 6 6-6" />"#),
        "chevronRight" => ("chevronRight", r#"<path d="m9 6 6 6-6 6" />"#),
        "chevronLeft" => ("chevronLeft", r#"<path d="m15 6-6 6 6 6" />"#),
        "library" => (
            "library",
            r#"<path d="M4 4v16M8.5 4v16" /><path d="m13 4.5 5.5 15" />"#,
        ),
        "playlist" => (
            "playlist",
            r#"<path d="M4 6h11M4 11h11M4 16h7" /><path d="M18 13v7" /><circle cx="16.5" cy="20" r="1.5" />"#,
        ),
        "logo" => (
            "logo",
            r#"<path d="M15.6 4.3A8.5 8.5 0 1 1 8.4 4.3" /><circle cx="12" cy="12" r="3" /><path d="M10.4 2.2h3.2L12 4.6z" fill="white" />"#,
        ),
        "studio" => (
            "studio",
            r#"<path d="M3 12h2M6.5 8v8M10 5v14M13.5 9v6M17 6.5v11M20.5 10.5v3" />"#,
        ),
        "learn" => (
            "learn",
            r#"<rect x="3" y="5" width="18" height="13" rx="2.5" /><path d="m10.5 9 4 2.5-4 2.5z" fill="white" />"#,
        ),
        "list" => (
            "list",
            r#"<path d="M8 6h12M8 12h12M8 18h12M4 6h.01M4 12h.01M4 18h.01" />"#,
        ),
        "rows" => (
            "rows",
            r#"<rect x="3.5" y="4.5" width="17" height="6" rx="1.5" /><rect x="3.5" y="13.5" width="17" height="6" rx="1.5" />"#,
        ),
        "grid" => (
            "grid",
            r#"<rect x="4" y="4" width="7" height="7" rx="1.5" /><rect x="13" y="4" width="7" height="7" rx="1.5" /><rect x="4" y="13" width="7" height="7" rx="1.5" /><rect x="13" y="13" width="7" height="7" rx="1.5" />"#,
        ),
        "star" => (
            "star",
            r#"<path d="m12 4 2.4 5 5.3.6-4 3.6 1.1 5.3L12 15.8l-4.8 2.7 1.1-5.3-4-3.6 5.3-.6z" />"#,
        ),
        "starFill" => (
            "starFill",
            r#"<path d="m12 4 2.4 5 5.3.6-4 3.6 1.1 5.3L12 15.8l-4.8 2.7 1.1-5.3-4-3.6 5.3-.6z" fill="white" />"#,
        ),
        "trash" => (
            "trash",
            r#"<path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12" />"#,
        ),
        "undo" => (
            "undo",
            r#"<path d="M9 14 4 9l5-5" /><path d="M4 9h10.5a5.5 5.5 0 0 1 0 11H11" />"#,
        ),
        "redo" => (
            "redo",
            r#"<path d="m15 14 5-5-5-5" /><path d="M20 9H9.5a5.5 5.5 0 0 0 0 11H13" />"#,
        ),
        "drag" => (
            "drag",
            r#"<circle cx="9" cy="6" r="1.3" fill="white" stroke="none" /><circle cx="15" cy="6" r="1.3" fill="white" stroke="none" /><circle cx="9" cy="12" r="1.3" fill="white" stroke="none" /><circle cx="15" cy="12" r="1.3" fill="white" stroke="none" /><circle cx="9" cy="18" r="1.3" fill="white" stroke="none" /><circle cx="15" cy="18" r="1.3" fill="white" stroke="none" />"#,
        ),
        "sparkle" => (
            "sparkle",
            r#"<path d="M12 3.5 13.8 9l5.7 1.8-5.7 1.8L12 18.5l-1.8-5.9L4.5 10.8 10.2 9z" />"#,
        ),
        "transition" => (
            "transition",
            r#"<path d="M4 7h5l6 10h5" /><path d="M4 17h5l6-10h5" />"#,
        ),
        "export" => (
            "export",
            r#"<path d="M12 15V4M7.5 8.5 12 4l4.5 4.5" /><path d="M5 14v4.5A1.5 1.5 0 0 0 6.5 20h11a1.5 1.5 0 0 0 1.5-1.5V14" />"#,
        ),
        "sync" => (
            "sync",
            r#"<path d="M19.5 12a7.5 7.5 0 0 1-13.2 4.9M4.5 12a7.5 7.5 0 0 1 13.2-4.9" /><path d="M18 3.5v4h-4M6 20.5v-4h4" />"#,
        ),
        "folder" => (
            "folder",
            r#"<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z" />"#,
        ),
        "edit" => (
            "edit",
            r#"<path d="M4 20h4L19 9l-4-4L4 16z" /><path d="m13.5 6.5 4 4" />"#,
        ),
        "link" => (
            "link",
            r#"<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1" /><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1" />"#,
        ),
        "zoomIn" => (
            "zoomIn",
            r#"<circle cx="11" cy="11" r="6.5" /><path d="m20 20-4.2-4.2M8 11h6M11 8v6" />"#,
        ),
        "zoomOut" => (
            "zoomOut",
            r#"<circle cx="11" cy="11" r="6.5" /><path d="m20 20-4.2-4.2M8 11h6" />"#,
        ),
        "skipBack" => (
            "skipBack",
            r#"<path d="M6 5v14" /><path d="M19 5v14L8.5 12z" fill="white" />"#,
        ),
        "skipFwd" => (
            "skipFwd",
            r#"<path d="M18 5v14" /><path d="M5 5v14l10.5-7z" fill="white" />"#,
        ),
        "headphones" => (
            "headphones",
            r#"<path d="M4 15v-3a8 8 0 0 1 16 0v3" /><rect x="3.5" y="14" width="4.5" height="6" rx="1.5" /><rect x="16" y="14" width="4.5" height="6" rx="1.5" />"#,
        ),
        "volume" => (
            "volume",
            r#"<path d="M4 9.5h3.5L12 5.5v13l-4.5-4H4z" /><path d="M16 9a4 4 0 0 1 0 6M18.5 6.5a7.5 7.5 0 0 1 0 11" />"#,
        ),
        "notes" => (
            "notes",
            r#"<rect x="5" y="3.5" width="14" height="17" rx="2" /><path d="M8.5 8.5h7M8.5 12h7M8.5 15.5h4" />"#,
        ),
        "wand" => (
            "wand",
            r#"<path d="m4 20 11-11" /><path d="m14 5 1-2 1 2 2 1-2 1-1 2-1-2-2-1zM19 11l.6-1.2L21 9l-1.4-.8L19 7l-.6 1.2L17 9l1.4.8z" />"#,
        ),
        "warning" => (
            "warning",
            r#"<path d="M12 4 2.8 19.5h18.4z" /><path d="M12 10v4M12 17h.01" />"#,
        ),
        "info" => (
            "info",
            r#"<circle cx="12" cy="12" r="8.5" /><path d="M12 11v5M12 8h.01" />"#,
        ),
        "history" => (
            "history",
            r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3L4.5 9" /><path d="M4.5 4.5V9H9M12 8v4.5l3 2" />"#,
        ),
        "loop" => (
            "loop",
            r#"<path d="M17 3.5 20.5 7 17 10.5" /><path d="M3.5 12V10a3 3 0 0 1 3-3h14M7 20.5 3.5 17 7 13.5" /><path d="M20.5 12v2a3 3 0 0 1-3 3h-14" />"#,
        ),
        "visualize" => (
            "visualize",
            r#"<circle cx="12" cy="12" r="1.8" /><ellipse cx="12" cy="12" rx="9" ry="3.4" /><ellipse cx="12" cy="12" rx="9" ry="3.4" transform="rotate(60 12 12)" /><ellipse cx="12" cy="12" rx="9" ry="3.4" transform="rotate(120 12 12)" />"#,
        ),
        "menu" => ("menu", r#"<path d="M4 7h16M4 12h16M4 17h16" />"#),
        "practise" => (
            "practise",
            r#"<circle cx="12" cy="12" r="8.5" /><circle cx="12" cy="12" r="4.5" /><circle cx="12" cy="12" r="1.4" fill="white" stroke="none" />"#,
        ),
        "perform" => (
            "perform",
            r#"<circle cx="12" cy="12" r="8.5" /><path d="m10 8.5 6 3.5-6 3.5z" fill="white" stroke="none" />"#,
        ),
        "smart" => (
            "smart",
            r#"<path d="M4 6h16l-6 7v5l-4-2v-3z" />"#,
        ),
        "shuffle" => (
            "shuffle",
            r#"<path d="M16 4h4v4M4 20 20 4M20 16v4h-4M15 15l5 5M4 4l5 5" />"#,
        ),
        "repeat" => (
            "repeat",
            r#"<path d="m17 2 4 4-4 4" /><path d="M3 11v-1a4 4 0 0 1 4-4h14" /><path d="m7 22-4-4 4-4" /><path d="M21 13v1a4 4 0 0 1-4 4H3" />"#,
        ),
        "repeatOne" => (
            "repeatOne",
            r#"<path d="m17 2 4 4-4 4" /><path d="M3 11v-1a4 4 0 0 1 4-4h14" /><path d="m7 22-4-4 4-4" /><path d="M21 13v1a4 4 0 0 1-4 4H3" /><path d="M11 10h1v5" />"#,
        ),
        "expand" => (
            "expand",
            r#"<path d="m18 15-6-6-6 6" />"#,
        ),
        "collapse" => (
            "collapse",
            r#"<path d="m6 9 6 6 6-6" />"#,
        ),
        "queue" => (
            "queue",
            r#"<path d="M4 6h16M4 11h12M4 16h8M17 14v6M14 17h6" />"#,
        ),
        "rew" => (
            "rew",
            r#"<path d="M11.5 5v14L2.5 12zM21.5 5v14L12.5 12z" fill="white" stroke="none" />"#,
        ),
        "ff" => (
            "ff",
            r#"<path d="M12.5 5v14l9-7zM2.5 5v14l9-7z" fill="white" stroke="none" />"#,
        ),
        "minus" => ("minus", r#"<path d="M5 12h14" />"#),
        "note" => (
            "note",
            r#"<path d="M9 18V6l10-2.5v12" /><circle cx="6.5" cy="18" r="2.5" /><circle cx="16.5" cy="15.5" r="2.5" />"#,
        ),
        "libUp" => (
            "libUp",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><path d="M3 9h18M9 16l3-3 3 3" />"#,
        ),
        "libDown" => (
            "libDown",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><path d="M3 14.5h18M9 8l3 3 3-3" />"#,
        ),
        "waveH" => (
            "waveH",
            r#"<rect x="3" y="5" width="18" height="5.5" rx="1.5" fill="white" stroke="none" /><rect x="3" y="13.5" width="18" height="5.5" rx="1.5" fill="white" stroke="none" />"#,
        ),
        "waveV" => (
            "waveV",
            r#"<rect x="5" y="3" width="5.5" height="18" rx="1.5" fill="white" stroke="none" /><rect x="13.5" y="3" width="5.5" height="18" rx="1.5" fill="white" stroke="none" />"#,
        ),
        "posTop" => (
            "posTop",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><rect x="6" y="7" width="12" height="3.5" rx="1" fill="white" stroke="none" />"#,
        ),
        "posMid" => (
            "posMid",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><rect x="6" y="10.25" width="12" height="3.5" rx="1" fill="white" stroke="none" />"#,
        ),
        "posBot" => (
            "posBot",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><rect x="6" y="13.5" width="12" height="3.5" rx="1" fill="white" stroke="none" />"#,
        ),
        "layout" => (
            "layout",
            r#"<rect x="3" y="4" width="18" height="16" rx="3" /><path d="M3 10h18M12 10v10" />"#,
        ),
        "jump" => (
            "jump",
            r#"<path d="M4.5 16.5c1.5-5.4 5.1-8.1 9.9-8.1H19M15 4.8l3.8 3.6L15 12" /><circle cx="18.6" cy="17.4" r="2" fill="white" stroke="none" />"#,
        ),
        "waves" => (
            "waves",
            r#"<path d="M3.5 10.5v3M7.8 6.8v10.4M12 3.8v16.4M16.2 7.5v9M20.5 10.5v3" />"#,
        ),
        "expandArrows" => (
            "expandArrows",
            r#"<path d="M4 8.5V5.5h4.5M20 8.5V5.5h-4.5M4 15.5v3h4.5M20 15.5v3h-4.5M8.5 12h7" />"#,
        ),
        "flag" => (
            "flag",
            r#"<path d="M5 4v16M5 5h12l-2.5 4.5L17 14H5" />"#,
        ),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tone {
    Neutral,
    Ok,
    Info,
    Accent,
    Warn,
    Danger,
}

pub(crate) fn chip(label: &str, tone: Tone) -> El {
    let (fg, bg) = match tone {
        Tone::Neutral => (SECONDARY, CONTROL),
        Tone::Ok => (
            oklch(0.86, 0.11, 150.0),
            oklch(0.80, 0.16, 150.0).alpha(0.16),
        ),
        Tone::Info => (
            oklch(0.86, 0.08, 250.0),
            oklch(0.74, 0.12, 250.0).alpha(0.16),
        ),
        Tone::Accent => (ACCENT, ACCENT.alpha(0.16)),
        Tone::Warn => (WARN, WARN.alpha(0.16)),
        Tone::Danger => (oklch(0.86, 0.10, 10.0), oklch(0.78, 0.15, 10.0).alpha(0.16)),
    };
    let mut badge = row()
        .px(8.0)
        .h(22.0)
        .radius(100.0)
        .gap(6.0)
        .center_y()
        .fill(bg);
    if tone == Tone::Warn {
        badge = badge.h(30.0).px(12.0).child(icon("warning", 14.0, fg));
    }
    badge.child(text(label).font(TextStyle::new(12.0, 550.0)).color(fg))
}

pub(crate) fn format_badge(label: &str) -> El {
    row()
        .h(22.0)
        .px(8.0)
        .center_y()
        .radius(100.0)
        .fill(WARN.alpha(0.16))
        .child(
            text(label)
                .font(TextStyle::new(12.0, 550.0))
                .color(oklch(0.86, 0.11, 70.0)),
        )
}

#[test]
fn cached_cover_provides_the_player_tint() {
    let cache = ImageCache::new(Arc::new(|| {}));
    let cover = cache.rgba(1, 1, vec![210, 60, 20, 255]);
    cover.wait().unwrap();
    let tint = extract_dominant_color(&cover).unwrap();
    assert!(tint.r > tint.g && tint.g > tint.b);
}
