use dj_backend::Id;
use dj_backend::prep::Preset;
use rune::{Color, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::kit::{cover, icon, key_badge, waveform_canvas};
use crate::views::{set, studio};
use crate::{
    ACCENT, CONTROL, INK, LINE, MUTED, RAISED, SECONDARY, SURFACE, State, WARN, clickable, keys,
    player,
};

#[derive(Default)]
pub(crate) struct PerformState {
    cursor: usize,
}

pub(crate) fn on_open(s: &mut State) {
    set::ensure_loaded(s);
}

fn preset_label(preset: Option<Preset>) -> &'static str {
    preset.unwrap_or_default().label()
}

fn deck_card(s: &State, role: &str, id: Id, accent: bool) -> El {
    let track = s.data.as_ref().and_then(|d| d.tracks.iter().find(|t| t.id == id));
    let facts = s.facts.get(&id);
    let title = track.map_or("Unavailable track", |t| t.name());
    let artist = track
        .and_then(|t| t.artist.as_deref())
        .unwrap_or("Unknown artist");
    let bpm = keys::bpm(facts.and_then(|f| f.bpm));
    let key = facts.and_then(|f| f.key.as_deref());
    let duration = track.and_then(|t| t.duration).unwrap_or(0.0);
    let playing = s.player.is_playing(id);
    let wave = s.overviews.get(&id).cloned();

    let mut card = col()
        .grow(1.0)
        .min_w(0.0)
        .padding(20.0)
        .gap(16.0)
        .radius(14.0)
        .fill(RAISED)
        .border_gradient(
            1.0,
            if accent {
                ACCENT.alpha(0.42)
            } else {
                Color::WHITE.alpha(0.12)
            },
            LINE,
        )
        .child(
            row()
                .center_y()
                .justify_between()
                .child(
                    text(role)
                        .font(TextStyle::new(12.0, 700.0).tracking(0.6))
                        .color(if accent { ACCENT } else { MUTED }),
                )
                .child(
                    text(player::time(duration))
                        .font(TextStyle::new(13.0, 600.0).features("'tnum' 1"))
                        .color(MUTED),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(16.0)
                .child(clickable(
                    el().size(72.0, 72.0)
                        .radius(8.0)
                        .hover_group()
                        .child(cover(s, id, 72.0))
                        .child(
                            el().absolute(0.0, 0.0)
                                .size(72.0, 72.0)
                                .radius(8.0)
                                .center()
                                .fill(Color::BLACK.alpha(0.45))
                                .hover_passes_below()
                                .group_opacity(if playing { 1.0 } else { 0.0 }, 1.0)
                                .child(icon(if playing { "pause" } else { "play" }, 22.0, INK)),
                        ),
                    format!("{} {title}", if playing { "Pause" } else { "Play" }),
                    format!("perform-play-{role}-{id}"),
                    move |s| s.player.play_or_toggle(id, s.backend.as_deref()),
                ))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(4.0)
                        .child(
                            text(title)
                                .font(TextStyle::new(20.0, 700.0).tracking(-0.25))
                                .color(INK)
                                .truncate(),
                        )
                        .child(
                            text(artist)
                                .font(TextStyle::new(14.0, 500.0))
                                .color(SECONDARY)
                                .truncate(),
                        ),
                ),
        )
        .child(
            row()
                .center_y()
                .gap(20.0)
                .child(
                    col()
                        .gap(2.0)
                        .child(
                            text(bpm)
                                .font(TextStyle::new(28.0, 700.0).features("'tnum' 1"))
                                .color(if accent { ACCENT } else { INK }),
                        )
                        .child(text("BPM").font(TextStyle::new(11.0, 600.0)).color(MUTED)),
                )
                .child(
                    col()
                        .gap(4.0)
                        .child(key_badge(key, false))
                        .child(text("KEY").font(TextStyle::new(11.0, 600.0)).color(MUTED)),
                ),
        );

    card = card.child(
        el().h(52.0)
            .w_full()
            .radius(8.0)
            .fill(SURFACE)
            .border(1.0, LINE)
            .padding(6.0)
            .child(match wave {
                Some(rgb) => waveform_canvas(rgb, None, true).w_full().h_full(),
                None => el()
                    .w_full()
                    .h_full()
                    .center()
                    .child(text("No waveform saved").font(TextStyle::new(12.0, 500.0)).color(MUTED)),
            }),
    );
    card
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let Some(draft) = set::draft(s) else {
        return col()
            .center()
            .child(text("Opening your set…").font(TextStyle::new(18.0, 600.0)).color(INK));
    };
    let count = draft.track_ids.len();
    if count == 0 {
        return col()
            .center()
            .gap(8.0)
            .child(text("No tracks in this set").font(TextStyle::new(20.0, 650.0)).color(INK))
            .child(
                text("Build your running order in Set, then use Perform beside your decks.")
                    .font(TextStyle::new(14.0, 400.0))
                    .color(MUTED),
            );
    }

    let cursor = s.perform.cursor.min(count - 1);
    let current = draft.track_ids[cursor];
    let next = draft.track_ids.get(cursor + 1).copied();

    let header = row()
        .px(28.0)
        .pt(24.0)
        .pb(16.0)
        .center_y()
        .gap(12.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(format!("Perform · {}", draft.name))
                        .font(TextStyle::new(24.0, 650.0).tracking(-0.3))
                        .color(INK)
                        .truncate(),
                )
                .child(
                    text(format!("Track {} of {count}", cursor + 1))
                        .font(TextStyle::new(13.0, 500.0).features("'tnum' 1"))
                        .color(MUTED),
                ),
        )
        .child(
            Button::new("Previous")
                .variant(ButtonVariant::Neutral)
                .disabled(cursor == 0)
                .on_press(|s: &mut State| s.perform.cursor = s.perform.cursor.saturating_sub(1))
                .build(k)
                .key("perform-prev"),
        )
        .child(
            Button::new("Next track")
                .variant(ButtonVariant::Ghost)
                .disabled(cursor + 1 >= count)
                .label_with(|_, _| {
                    row()
                        .center_y()
                        .gap(6.0)
                        .child(text("Next track").font(TextStyle::new(14.0, 650.0)).color(SURFACE))
                        .child(icon("chevronRight", 16.0, SURFACE))
                })
                .on_press(move |s: &mut State| {
                    if cursor + 1 < count {
                        s.perform.cursor = cursor + 1;
                    }
                })
                .build(k)
                .h(36.0)
                .px(14.0)
                .radius(8.0)
                .fill(ACCENT)
                .press_scale(0.97)
                .key("perform-next"),
        )
        .child(
            Button::new("Run sheet")
                .variant(ButtonVariant::Neutral)
                .on_press(set::export_run_sheet)
                .build(k)
                .key("perform-export"),
        );

    let mut decks = row().px(28.0).gap(16.0).child(deck_card(s, "NOW PLAYING", current, true));
    if let Some(next_id) = next {
        decks = decks.child(deck_card(s, "UP NEXT", next_id, false));
    } else {
        decks = decks.child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .center()
                .padding(24.0)
                .radius(14.0)
                .fill(SURFACE)
                .border(1.0, LINE)
                .child(text("Final track").font(TextStyle::new(18.0, 600.0)).color(MUTED)),
        );
    }

    let cue_card = if let Some(next_id) = next {
        let key = format!("{current}:{next_id}");
        let tr = draft.transitions.get(&key);
        let bars = tr.map_or(16, |t| t.bars());
        let preset = preset_label(tr.and_then(|t| t.preset));
        let mix_out = tr
            .and_then(|t| t.mix_out.as_ref())
            .map(|p| format!("Out: {} ({})", p.label, player::time(p.time)));
        let mix_in = tr
            .and_then(|t| t.mix_in.as_ref())
            .map(|p| format!("In: {} ({})", p.label, player::time(p.time)));
        let notes = tr.map(|t| t.notes.trim()).unwrap_or("");
        let bpm_a = s.facts.get(&current).and_then(|f| f.bpm);
        let bpm_b = s.facts.get(&next_id).and_then(|f| f.bpm);
        let shift = bpm_a
            .zip(bpm_b)
            .filter(|(a, b)| *a > 0.0 && *b > 0.0)
            .map(|(a, b)| {
                let pct = (b - a) / a * 100.0;
                if pct.abs() < 0.05 {
                    "0.0%".into()
                } else {
                    format!("{}{:.1}%", if pct > 0.0 { '+' } else { '−' }, pct.abs())
                }
            })
            .unwrap_or_else(|| "—".into());
        let studio_key = key.clone();
        row()
            .mx(28.0)
            .mt(14.0)
            .padding(16.0)
            .gap(16.0)
            .center_y()
            .radius(12.0)
            .fill(SURFACE)
            .border_gradient(1.0, WARN.alpha(0.32), LINE)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(4.0)
                    .child(
                        text(format!("NEXT MIX · {preset} · {bars} bars · tempo {shift}"))
                            .font(TextStyle::new(13.0, 700.0).features("'tnum' 1"))
                            .color(WARN),
                    )
                    .children(mix_out.or(mix_in).map(|line| {
                        text(line)
                            .font(TextStyle::new(14.0, 600.0))
                            .color(INK)
                    }))
                    .child(
                        text(if notes.is_empty() {
                            "No transition note yet — open in Studio to dial in cues and EQ."
                        } else {
                            notes
                        })
                        .font(TextStyle::new(14.0, 400.0))
                        .color(if notes.is_empty() { MUTED } else { SECONDARY }),
                    ),
            )
            .child(
                Button::new("Open in Studio")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s: &mut State| studio::open_transition(s, studio_key.clone()))
                    .build(k)
                    .key("perform-open-studio"),
            )
    } else {
        el()
    };

    let mut queue = col().px(28.0).pt(18.0).pb(36.0).gap(4.0).child(
        text("RUNNING ORDER")
            .font(TextStyle::new(11.0, 700.0).tracking(0.6))
            .color(MUTED)
            .mb(6.0),
    );
    for (idx, &id) in draft.track_ids.iter().enumerate() {
        let track = s.data.as_ref().and_then(|d| d.tracks.iter().find(|t| t.id == id));
        let facts = s.facts.get(&id);
        let active = idx == cursor;
        queue = queue.child(clickable(
            row()
                .h(44.0)
                .px(12.0)
                .gap(12.0)
                .center_y()
                .radius(8.0)
                .fill(if active { CONTROL } else { Color::TRANSPARENT })
                .hover_fill(RAISED)
                .child(
                    text(format!("{:02}", idx + 1))
                        .font(TextStyle::new(12.0, 700.0).features("'tnum' 1"))
                        .color(if active { ACCENT } else { MUTED })
                        .w(24.0),
                )
                .child(cover(s, id, 28.0))
                .child(
                    text(track.map_or("Unavailable", |t| t.name()))
                        .font(TextStyle::new(14.0, if active { 650.0 } else { 500.0 }))
                        .color(if active { INK } else { SECONDARY })
                        .truncate()
                        .grow(1.0)
                        .min_w(0.0),
                )
                .child(key_badge(facts.and_then(|f| f.key.as_deref()), true))
                .child(
                    text(keys::bpm(facts.and_then(|f| f.bpm)))
                        .font(TextStyle::new(13.0, 600.0).features("'tnum' 1"))
                        .color(SECONDARY)
                        .w(44.0),
                ),
            format!("Jump to track {}", idx + 1),
            format!("perform-row-{idx}"),
            move |s| s.perform.cursor = idx,
        ));
    }

    col()
        .key("perform-view")
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(decks)
                .child(cue_card)
                .child(queue),
        )
}
