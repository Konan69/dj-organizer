use audio::live::LiveEngineSnapshot;
use backend::Id;
use rune::{El, el};
use rune_kit::Kit;

use crate::State;

pub(super) fn visible_track_ids(s: &State) -> Vec<Id> {
    s.data
        .as_ref()
        .map_or_else(Vec::new, |d| d.tracks.iter().map(|t| t.id).collect())
}

pub(super) fn view(_s: &State, _snap: &LiveEngineSnapshot, _k: &Kit) -> El {
    el().grow(1.0).min_h(0.0)
}
