use audio::live::LiveEngineSnapshot;
use rune::{El, TextStyle, col, row, text};

use crate::views::{set, studio};
use crate::{INK, SECONDARY, State, WARN, clickable, player};

pub(crate) fn running_order(s: &State, snap: &LiveEngineSnapshot) -> El {
    let Some(draft) = set::draft(s).filter(|d| !d.track_ids.is_empty()) else {
        return text("Open format").color(INK);
    };
    let mut order = row().center_y().gap(14.0).grow(1.0).min_w(0.0).child(
        text(format!("{}  /  {} tracks", draft.name, draft.track_ids.len()))
            .font(TextStyle::new(13.0, 650.0))
            .color(INK)
            .truncate()
            .shrink(),
    );
    let current = snap
        .decks
        .iter()
        .find(|d| d.playing && d.is_master)
        .or_else(|| snap.decks.iter().find(|d| d.playing))
        .or_else(|| snap.decks.iter().find(|d| d.track_id.is_some()));
    if let Some(id) = current.and_then(|d| d.track_id)
        && let Some(i) = draft.track_ids.iter().position(|&t| t == id)
        && let Some(&next) = draft.track_ids.get(i + 1)
    {
        let key = format!("{id}:{next}");
        let title = s
            .data
            .as_ref()
            .and_then(|d| d.tracks.iter().find(|t| t.id == next))
            .map_or("Unavailable", |t| t.name());
        let mut cue = col().grow(1.0).min_w(0.0).child(
            text(format!("Next   {}", title))
                .font(TextStyle::new(13.0, 650.0))
                .color(WARN)
                .truncate(),
        );
        if let Some(t) = draft.transitions.get(&key) {
            let mut detail = Vec::new();
            if let Some(out) = &t.mix_out {
                detail.push(format!("Out {}  {}", player::time(out.time), out.label));
            }
            if let Some(entry) = &t.mix_in {
                detail.push(format!("In {}  {}", player::time(entry.time), entry.label));
            }
            if let Some(preset) = t.preset {
                detail.push(format!("{}  {} bars", preset.label(), t.bars()));
            }
            if !t.notes.is_empty() {
                detail.push(t.notes.clone());
            }
            if !detail.is_empty() {
                cue = cue.child(
                    text(detail.join("    /    "))
                        .font(TextStyle::new(12.0, 550.0))
                        .color(SECONDARY)
                        .truncate(),
                );
            }
        }
        order = order.child(clickable(
            cue,
            "Open next mix in Studio",
            "perform-open-studio",
            move |s| studio::open_transition(s, key.clone()),
        ));
    }
    order
}
