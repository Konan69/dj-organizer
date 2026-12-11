use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{
    Color, El, Image, ImageCache, LineCap, Pixels, Shape, SurfaceFit, TextStyle, Waker,
    canvas_with, el, oklch, row, text,
};

use crate::{ACCENT, CONTROL, MUTED, SECONDARY, SURFACE, State, WARN, keys};
use backend::Id;

#[derive(Default)]
pub(crate) struct Covers {
    cache: Option<Arc<ImageCache>>,
    wake: Option<Waker>,
    queued: RefCell<HashSet<Id>>,
    loaded: HashMap<Id, Option<Image>>,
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
            s.covers.loaded.insert(id, None);
            let cache = cache.clone();
            s.request(
                move |backend| {
                    let image = cache.load(backend.art(id)?);
                    image.wait().map_err(|error| anyhow::anyhow!("{error}"))?;
                    Ok(image)
                },
                move |s, result| {
                    let image = result.ok();
                    if let Some(ref img) = image
                        && let Some(color) = extract_dominant_color(img.pixels())
                    {
                        s.covers.accents.insert(id, color);
                    }
                    s.covers.loaded.insert(id, image);
                },
            );
        }
    }
}

fn extract_dominant_color(pixels: &Pixels) -> Option<Color> {
    pixels.with_rgba(|w, h, rgba| {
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
    })?
}

pub(crate) fn track_accent(s: &State, track: Id) -> Color {
    if let Some(color) = s.covers.accent(track) {
        return color;
    }
    if let Some(key) = s
        .facts
        .get(&track)
        .and_then(|f| keys::parse(f.key.as_deref()))
    {
        return key.color();
    }
    ACCENT
}

pub(crate) fn cover(s: &State, track: Id, size: f32) -> El {
    let radius = (size * 0.12).clamp(6.0, 14.0);
    let tile = el().size(size, size).radius(radius).fill(CONTROL);
    match s.covers.loaded.get(&track) {
        Some(Some(image)) => return tile.pixels_fit(image.pixels(), SurfaceFit::Fill),
        Some(None) => {}
        None => {
            if s.covers.queued.borrow_mut().insert(track) {
                if let Some(wake) = &s.covers.wake {
                    wake();
                }
            }
        }
    }
    let tint = track_accent(s, track);
    let letter = s
        .data
        .as_ref()
        .and_then(|data| data.tracks.iter().find(|t| t.id == track))
        .and_then(|t| t.name().trim().chars().next())
        .unwrap_or('♪')
        .to_uppercase()
        .to_string();
    let font_size = (size * 0.34).clamp(13.0, 72.0);
    tile.gradient(tint.alpha(0.32), SURFACE)
        .border(1.0, tint.alpha(0.28))
        .center()
        .child(
            text(letter)
                .font(TextStyle::new(font_size, 700.0))
                .color(tint.alpha(0.88)),
        )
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

thread_local! {
    static ICONS: RefCell<HashMap<&'static str, Pixels>> = RefCell::default();
    static GRAIN: Pixels = build_grain();
}

fn build_grain() -> Pixels {
    let size = 128usize;
    let mut rgba = vec![0u8; size * size * 4];
    let mut state: u32 = 0x9E37_79B9;
    for px in rgba.chunks_exact_mut(4) {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        let v = (state >> 24) as u8;
        let bright = if v > 127 { 255 } else { 0 };
        let alpha = ((v & 7) + 2) as u8;
        px[0] = bright;
        px[1] = bright;
        px[2] = bright;
        px[3] = alpha;
    }
    Pixels::from_rgba(size as u32, size as u32, rgba)
}

pub(crate) fn grain() -> Pixels {
    GRAIN.with(Pixels::clone)
}

fn srgb_to_linear(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn rgb_wave_color(lo: f32, md: f32, hi: f32, alpha: f32) -> Color {
    let sum = (lo + md + hi).max(1e-4);
    let nl = lo / sum;
    let nm = md / sum;
    let nh = hi / sum;
    let (r, g, b) = if nl >= nm && nl >= nh {
        let warm = (nm * 1.4).clamp(0.0, 1.0);
        let mag = (nh * 1.6).clamp(0.0, 1.0);
        (
            1.0,
            (52.0 + warm * 92.0) / 255.0,
            (56.0 + mag * 140.0) / 255.0,
        )
    } else if nh >= nm {
        (
            ((48.0 + nl * 140.0).min(255.0)) / 255.0,
            (158.0 + nm * 72.0) / 255.0,
            1.0,
        )
    } else {
        (
            (62.0 + nl * 175.0) / 255.0,
            (196.0 + nm * 55.0) / 255.0,
            (142.0 + nh * 105.0) / 255.0,
        )
    };
    Color {
        r: srgb_to_linear(r),
        g: srgb_to_linear(g),
        b: srgb_to_linear(b),
        a: alpha,
    }
}

pub(crate) fn rgb_wave_core(lo: f32, md: f32, hi: f32, alpha: f32) -> Color {
    let base = rgb_wave_color(lo, md, hi, alpha);
    Color {
        r: (base.r + 0.22).min(1.0),
        g: (base.g + 0.22).min(1.0),
        b: (base.b + 0.22).min(1.0),
        a: alpha,
    }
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
        let step: f32 = if big { 1.5 } else { 1.25 };
        let bar_w = if big { 1.35 } else { 1.15 };
        let mut x = 0.0_f32;
        while x < w {
            let idx = (((x / w) * n as f32).floor() as usize).min(n - 1);
            let [r, g, b] = rgb[idx];
            let lo = f32::from(r) / 255.0;
            let md = f32::from(g) / 255.0;
            let hi = f32::from(b) / 255.0;
            let amp = lo.max(md).max(hi);
            let bar_h = (amp * mid * 0.94).max(if amp > 0.02 { 1.0 } else { 0.0 });
            if bar_h > 0.4 {
                let frac = x / w;
                let dim = match played {
                    Some(p) if frac > p => 0.36,
                    _ => 0.98,
                };
                let color = rgb_wave_color(lo, md, hi, dim);
                shape = shape.rect([x, mid - bar_h, bar_w, bar_h * 2.0], color);
                if bar_h > 3.5 {
                    let core_h = bar_h * if big { 0.42 } else { 0.34 };
                    let core = rgb_wave_core(lo, md, hi, dim * 0.85);
                    shape = shape.rect([x, mid - core_h, bar_w, core_h * 2.0], core);
                }
            }
            x += step;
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
            r#"<path d="M7 4.5v15l12-7.5z" fill="white" stroke="none" />"#,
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
            r#"<path d="M3 12h2M6.5 8v8M10 5v14M13.5 9v6M17 6.5v11M20.5 10.5v3" />"#,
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
