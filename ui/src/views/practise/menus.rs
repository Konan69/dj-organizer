use audio::live::LiveEngineSnapshot;
use rune::El;
use rune_kit::Kit;

use crate::State;

/// Render the currently open Decks popover (if any) into `layer`.
pub(super) fn push_popovers(
    _s: &State,
    _snap: &LiveEngineSnapshot,
    _k: &Kit,
    _layer: &mut Vec<El>,
) {
}
