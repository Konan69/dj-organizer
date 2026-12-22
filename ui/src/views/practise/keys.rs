use backend::Id;
use midi::Deck;
use rune::{Key, KeyEvent, Tx};

use crate::views::learn;
use crate::State;

use super::engine;
use super::layout::BrowserList;

const PAGE_STEP: usize = 8;

/// Full Decks keyboard shortcut handler wired from `main.rs::on_key_capture`.
pub(crate) fn on_key(s: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    if event.key == Key::Escape {
        let mut handled = false;
        if s.practise.popover.take().is_some() {
            handled = true;
        }
        if tx.text_focused() {
            tx.blur();
            handled = true;
        }
        return handled;
    }
    let typing = tx.text_focused();
    let focused = tx.focused();
    let guided = learn::challenge::guided(s);
    let plain = !event.mods.cmd && !event.mods.ctrl && !event.mods.alt && !event.mods.logo;
    let ctrl = (event.mods.ctrl || event.mods.cmd) && !event.mods.alt;
    let key_text = match &event.key {
        Key::Text(text) => Some(text.to_lowercase()),
        _ => None,
    };
    let guided_blocked = matches!(
        event.key,
        Key::Up | Key::Down | Key::PageUp | Key::PageDown | Key::Home | Key::End
    ) || (plain
        && key_text
            .as_deref()
            .is_some_and(|key| key == "/" || key == " "))
        || (ctrl && matches!(event.key, Key::Left | Key::Right | Key::Enter));
    if guided && guided_blocked {
        return !typing;
    }
    if typing {
        if focused == Some("crate-search") {
            match event.key {
                Key::Up | Key::Down | Key::PageUp | Key::PageDown => {
                    navigate(s, tx, &event.key);
                    return true;
                }
                Key::Enter => {
                    tx.blur();
                    return true;
                }
                _ => {}
            }
        }
        return false;
    }
    if ctrl {
        match event.key {
            Key::Left => {
                if let Some(id) = selected_track(s) {
                    engine::load_deck(s, Deck::One, id, None);
                }
                return true;
            }
            Key::Right => {
                if let Some(id) = selected_track(s) {
                    engine::load_deck(s, Deck::Two, id, None);
                }
                return true;
            }
            Key::Enter => {
                if let Some(id) = selected_track(s) {
                    engine::toggle_queue(s, id);
                }
                return true;
            }
            _ => return false,
        }
    }
    if !plain {
        return false;
    }
    if matches!(
        event.key,
        Key::Down | Key::Up | Key::PageDown | Key::PageUp | Key::Home | Key::End
    ) {
        if focused.is_some_and(is_slider_key) {
            return false;
        }
        navigate(s, tx, &event.key);
        return true;
    }
    if matches!(event.key, Key::Left | Key::Right) {
        if focused.is_some_and(is_slider_key) {
            return false;
        }
        let snap = engine::current_snapshot(s);
        let step = (snap.crossfader * 2.0).round()
            + if event.key == Key::Left { -1.0 } else { 1.0 };
        let next = (step.clamp(0.0, 2.0) / 2.0) as f32;
        engine::ensure_engine(s).set_crossfader(next);
        engine::record_crossfader_event(s, f64::from(next));
        engine::publish_live_state(s);
        return true;
    }
    let Some(key) = key_text.as_deref() else {
        return false;
    };
    if key == "/" {
        if s.practise.browser.list == BrowserList::YourTakes {
            s.practise.browser.list = BrowserList::Collection;
            s.practise.browser.selected_row = 0;
            s.practise.browser.selected_id = None;
        }
        s.practise.popover = None;
        tx.focus("crate-search", true);
        return true;
    }
    if key == " " {
        if focused.is_some() {
            return false;
        }
        if let Some(id) = selected_track(s) {
            s.player.play_or_toggle(id, s.backend.as_deref());
        }
        return true;
    }
    if tx.key_repeat() {
        return false;
    }
    match key {
        "1" => deck_action(s, Deck::One, engine::toggle_play),
        "0" => deck_action(s, Deck::Two, engine::toggle_play),
        "2" => deck_action(s, Deck::One, engine::toggle_sync),
        "9" => deck_action(s, Deck::Two, engine::toggle_sync),
        "q" => deck_action(s, Deck::One, engine::cdj_cue),
        "p" => deck_action(s, Deck::Two, engine::cdj_cue),
        "w" => deck_action(s, Deck::One, |s, deck| engine::hot_cue_press(s, deck, 0, false)),
        "e" => deck_action(s, Deck::One, |s, deck| engine::hot_cue_press(s, deck, 1, false)),
        "r" => deck_action(s, Deck::One, |s, deck| engine::hot_cue_press(s, deck, 2, false)),
        "t" => deck_action(s, Deck::One, |s, deck| engine::hot_cue_press(s, deck, 3, false)),
        "o" => deck_action(s, Deck::Two, |s, deck| engine::hot_cue_press(s, deck, 0, false)),
        "i" => deck_action(s, Deck::Two, |s, deck| engine::hot_cue_press(s, deck, 1, false)),
        "u" => deck_action(s, Deck::Two, |s, deck| engine::hot_cue_press(s, deck, 2, false)),
        "y" => deck_action(s, Deck::Two, |s, deck| engine::hot_cue_press(s, deck, 3, false)),
        "a" => deck_action(s, Deck::One, engine::toggle_loop),
        "l" => deck_action(s, Deck::Two, engine::toggle_loop),
        "s" => deck_action(s, Deck::One, engine::loop_half),
        "j" => deck_action(s, Deck::Two, engine::loop_half),
        "d" => deck_action(s, Deck::One, engine::loop_double),
        "k" => deck_action(s, Deck::Two, engine::loop_double),
        "3" => deck_action(s, Deck::One, |s, deck| engine::jump_beats(s, deck, -8.0)),
        "4" => deck_action(s, Deck::One, |s, deck| engine::jump_beats(s, deck, 8.0)),
        "7" => deck_action(s, Deck::Two, |s, deck| engine::jump_beats(s, deck, -8.0)),
        "8" => deck_action(s, Deck::Two, |s, deck| engine::jump_beats(s, deck, 8.0)),
        "z" => deck_action(s, Deck::One, |s, deck| engine::jump_step(s, deck, false)),
        "x" => deck_action(s, Deck::One, |s, deck| engine::jump_step(s, deck, true)),
        "," => deck_action(s, Deck::Two, |s, deck| engine::jump_step(s, deck, false)),
        "." => deck_action(s, Deck::Two, |s, deck| engine::jump_step(s, deck, true)),
        _ => return false,
    }
    true
}

fn selected_track(s: &State) -> Option<Id> {
    let ids = super::browser::visible_track_ids(s);
    let index = current_index(s, &ids)?;
    ids.get(index).copied()
}

fn current_index(s: &State, ids: &[Id]) -> Option<usize> {
    if ids.is_empty() {
        return None;
    }
    let browser = &s.practise.browser;
    Some(
        browser
            .selected_id
            .and_then(|id| ids.iter().position(|&track| track == id))
            .unwrap_or_else(|| browser.selected_row.min(ids.len() - 1)),
    )
}

fn navigate(s: &mut State, tx: &mut Tx, key: &Key) {
    if s.practise.popover.is_some() {
        s.practise.popover = None;
    }
    let ids = super::browser::visible_track_ids(s);
    let Some(current) = current_index(s, &ids) else {
        return;
    };
    let last = ids.len() - 1;
    let next = match key {
        Key::Home => 0,
        Key::End => last,
        Key::Up => current.saturating_sub(1),
        Key::Down => (current + 1).min(last),
        Key::PageUp => current.saturating_sub(PAGE_STEP),
        Key::PageDown => (current + PAGE_STEP).min(last),
        _ => return,
    };
    s.practise.browser.selected_row = next;
    s.practise.browser.selected_id = Some(ids[next]);
    tx.scroll_into_view(format!("crate-row-{next}"));
}

fn deck_loaded(s: &State, deck: Deck) -> bool {
    let snap = engine::current_snapshot(s);
    snap.decks[deck.index()]
        .track_id
        .or(s.practise.deck_tracks[deck.index()])
        .is_some()
}

fn deck_action(s: &mut State, deck: Deck, action: impl FnOnce(&mut State, Deck)) {
    if deck_loaded(s, deck) {
        action(s, deck);
    }
}

fn is_slider_key(key: &str) -> bool {
    key == "decks-crossfader"
        || key == "wave-zoom"
        || key == "wave-playhead"
        || key.ends_with("-volume")
        || key.ends_with("-trim")
        || key.ends_with("-fx")
        || key.ends_with("-pitch")
        || key.contains("-eq-")
        || key.contains("-stem-")
}
