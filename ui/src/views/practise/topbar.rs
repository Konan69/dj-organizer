use rune::{El, row};
use rune_kit::Kit;

use crate::State;

/// Consolidated 56px Decks top bar (replaces stacked 60px+50px bars on Tab::Practise | Tab::Perform).
pub(super) fn view(_s: &State, _k: &Kit, _layer: &mut Vec<El>) -> El {
    row().h(56.0)
}
