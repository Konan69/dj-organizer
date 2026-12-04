//! Shared visual pieces ported from `web/src/ui.tsx` and `theme.css`. The kit worker implements
//! these; every view calls them instead of drawing its own version.

use rune::{Color, El};

use crate::State;
use crate::api::Id;

/// Square cover art for a track from `GET /api/art/:id`, cached in memory, with the React
/// letter placeholder (`ui.tsx` cover fallback) until it loads or when the server has none.
/// Calling it from a view queues the fetch; the shell's poll starts it.
pub(crate) fn cover(_s: &State, _track: Id, _size: f32) -> El { todo!("kit worker") }

/// Camelot key pill (`ui.tsx:KeyBadge`, colour from `keys.ts:keyColor`). `None` renders nothing.
pub(crate) fn key_badge(_key: Option<&str>, _small: bool) -> El { todo!("kit worker") }

/// One of the inline SVG icons from `ui.tsx` `PATHS`, by the same name.
pub(crate) fn icon(_name: &str, _size: f32, _color: Color) -> El { todo!("kit worker") }

/// Small rounded label chip (`ui-chip` / format badge / warning chip in `theme.css`).
pub(crate) fn chip(_label: &str, _tone: Tone) -> El { todo!("kit worker") }

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tone {
    Neutral,
    Accent,
    Warn,
    Danger,
}
