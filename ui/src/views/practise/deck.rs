use audio::live::{LiveDeckSnapshot, LiveEngineSnapshot};
use midi::Deck;
use rune::{El, el, row};

use crate::State;

pub(super) fn deck_head(_s: &State, _deck: Deck, _snap: &LiveEngineSnapshot) -> El {
    el().grow(1.0).min_w(0.0)
}

pub(super) fn deck_flank(_s: &State, _deck: Deck, _snap: &LiveEngineSnapshot) -> El {
    el().grow(1.0).min_w(0.0)
}

pub(super) fn transport_bar(_s: &State, _snap: &LiveEngineSnapshot) -> El {
    row().h(56.0)
}

pub(super) fn deck_pads(_s: &State, _deck: Deck, _snap: &LiveDeckSnapshot) -> El {
    el().grow(1.0).min_w(0.0)
}
