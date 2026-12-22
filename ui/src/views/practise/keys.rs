use rune::{KeyEvent, Tx};

use crate::State;

/// Full Decks keyboard shortcut handler wired from `main.rs::on_key_capture`.
pub(crate) fn on_key(_s: &mut State, _event: &KeyEvent, _tx: &mut Tx) -> bool {
    false
}
