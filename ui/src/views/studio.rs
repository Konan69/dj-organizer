use rune::{El, col, text};
use rune_kit::Kit;

use crate::{INK, State};

pub(crate) fn view(_s: &State, _k: &Kit) -> El {
    col().center().child(
        text("Studio")
            .font(rune::TextStyle::new(24.0, 650.0))
            .color(INK),
    )
}

/// This view's own state. The view's owner adds fields here; `State.studio` holds it.
#[derive(Default)]
pub(crate) struct StudioState {}

/// Called when the tab opens. Start loads here with `s.request(...)`.
pub(crate) fn on_open(_s: &mut State) {}
