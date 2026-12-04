use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use rune::{
    Color, El, Image, ImageCache, Pixels, SurfaceFit, TextStyle, Waker, el, oklch, row, text,
};

use crate::api::Id;
use crate::{ACCENT, CONTROL, MUTED, SECONDARY, SURFACE, State, WARN, keys};

#[derive(Default)]
pub(crate) struct Covers {
    cache: Option<Arc<ImageCache>>,
    wake: Option<Waker>,
    queued: RefCell<HashSet<Id>>,
    loaded: HashMap<Id, Option<Image>>,
}

impl Covers {
    pub(crate) fn setup(&mut self, wake: Waker) {
        self.cache = Some(Arc::new(ImageCache::new(wake.clone())));
        self.wake = Some(wake);
    }

    pub(crate) fn idle(&self) -> bool {
        self.queued.borrow().is_empty()
    }

    pub(crate) fn poll(s: &mut State) {
        let Some(cache) = s.covers.cache.clone() else {
            return;
        };
        for id in std::mem::take(s.covers.queued.get_mut()) {
            s.covers.loaded.insert(id, None);
            let cache = cache.clone();
            s.request(
                move |api| {
                    let image = cache.load(api.get_bytes(&format!("/art/{id}"))?);
                    image.wait().map_err(ToString::to_string)?;
                    Ok(image)
                },
                move |s, result| {
                    s.covers.loaded.insert(id, result.ok());
                },
            );
        }
    }
}

pub(crate) fn cover(s: &State, track: Id, size: f32) -> El {
    let tile = el().size(size, size).radius(6.0).fill(CONTROL);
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
    let letter = s
        .data
        .as_ref()
        .and_then(|data| data.tracks.iter().find(|t| t.id == track))
        .and_then(|t| t.name().trim().chars().next())
        .unwrap_or('♪')
        .to_uppercase()
        .to_string();
    tile.center()
        .child(text(letter).font(TextStyle::new(16.0, 700.0)).color(MUTED))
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
