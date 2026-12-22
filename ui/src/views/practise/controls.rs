use audio::live::LiveDeckSnapshot;
use midi::Deck;
use rune::{El, el};

use crate::State;

pub(super) fn rotary_knob(
    _label: &str,
    _key: String,
    _value: f32,
    _reset: f32,
    _small: bool,
    _on_change: impl Fn(&mut State, f32) + Clone + 'static,
) -> El {
    el().size(34.0, 34.0)
}

pub(super) fn vertical_fader(
    _label: &str,
    _key: String,
    _value: f32,
    _reset: f32,
    _narrow: bool,
    _on_change: impl Fn(&mut State, f32) + Clone + 'static,
) -> El {
    el().w(44.0)
}

pub(super) fn crossfader(_value: f32) -> El {
    el().size(150.0, 32.0)
}

pub(super) fn level_meter(_level: f32) -> El {
    el().w(10.0)
}

pub(super) fn channel_mixer(_s: &State, _deck: Deck, _snap: &LiveDeckSnapshot) -> El {
    el()
}
