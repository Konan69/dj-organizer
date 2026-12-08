use dj_backend::Id;
use dj_backend::prep::{Preset, Rehearsal};
use rune::{Color, El, ScrollSpec, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Kit};

use crate::kit::{Tone, chip, cover, icon, key_badge};
use crate::views::{set, studio};
use crate::{ACCENT, CONTROL, INK, LINE, MUTED, RAISED, SECONDARY, SURFACE, State, WARN, keys};

#[derive(Default)]
pub(crate) struct PractiseState {
    show_done: bool,
}

pub(crate) fn on_open(s: &mut State) {
    set::ensure_loaded(s);
}

fn key_issue(from: Option<keys::Camelot>, to: Option<keys::Camelot>) -> (u8, &'static str, Tone) {
    let Some((a, b)) = from.zip(to).map(|(a, b)| (a.rank(), b.rank())) else {
        return (1, "Key unknown", Tone::Neutral);
    };
    match (
        a / 2 == b / 2,
        a % 2 == b % 2,
        (b / 2 - a / 2).rem_euclid(12),
    ) {
        (true, true, _) => (0, "Same key", Tone::Ok),
        (true, false, _) | (_, true, 1 | 11) => (0, "Harmonic", Tone::Ok),
        (_, true, 2 | 7) => (1, "Energy boost", Tone::Info),
        _ => (3, "Key clash", Tone::Danger),
    }
}

fn tempo_delta(from: Option<f64>, to: Option<f64>) -> (u8, String, Color) {
    let Some((a, b)) = from.zip(to).filter(|(a, b)| *a > 0.0 && *b > 0.0) else {
        return (0, "—".into(), MUTED);
    };
    let ratio = b / a;
    let shift = (b - a) / a * 100.0;
    if (ratio - 2.0).abs() < 0.12 {
        (1, "Double time".into(), SECONDARY)
    } else if (ratio - 0.5).abs() < 0.03 {
        (1, "Half time".into(), SECONDARY)
    } else if shift.abs() < 0.05 {
        (0, "Same tempo".into(), SECONDARY)
    } else {
        let sign = if shift > 0.0 { '+' } else { '−' };
        let severity = if shift.abs() > 8.0 {
            3
        } else if shift.abs() > 5.0 {
            2
        } else {
            0
        };
        let color = if shift.abs() > 6.0 { WARN } else { SECONDARY };
        (severity, format!("{sign}{:.1}%", shift.abs()), color)
    }
}

fn preset_label(preset: Option<Preset>) -> &'static str {
    preset.unwrap_or_default().label()
}

fn track_name(s: &State, id: Id) -> String {
    s.data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == id))
        .map_or_else(|| format!("Track {id}"), |t| t.name().to_owned())
}

fn track_artist(s: &State, id: Id) -> String {
    s.data
        .as_ref()
        .and_then(|d| d.tracks.iter().find(|t| t.id == id))
        .and_then(|t| t.artist.clone())
        .unwrap_or_default()
}

pub(crate) fn view(s: &State, k: &Kit) -> El {
    let Some(draft) = set::draft(s) else {
        return col()
            .center()
            .gap(12.0)
            .child(text("Opening your set…").font(TextStyle::new(18.0, 600.0)).color(INK));
    };
    let pairs: Vec<(usize, Id, Id)> = draft
        .track_ids
        .windows(2)
        .enumerate()
        .map(|(i, w)| (i, w[0], w[1]))
        .collect();
    let total = pairs.len();
    let done_count = pairs
        .iter()
        .filter(|(_, a, b)| {
            let key = format!("{a}:{b}");
            draft
                .transitions
                .get(&key)
                .is_some_and(|t| t.practiced || t.rehearsal == Some(Rehearsal::Works))
        })
        .count();

    let mut ranked: Vec<_> = pairs
        .into_iter()
        .map(|(index, from, to)| {
            let key = format!("{from}:{to}");
            let tr = draft.transitions.get(&key);
            let done = tr.is_some_and(|t| t.practiced || t.rehearsal == Some(Rehearsal::Works));
            let needs_work = tr.is_some_and(|t| t.rehearsal == Some(Rehearsal::NeedsWork));
            let k_from = keys::parse(s.facts.get(&from).and_then(|f| f.key.as_deref()));
            let k_to = keys::parse(s.facts.get(&to).and_then(|f| f.key.as_deref()));
            let (key_sev, key_label, key_tone) = key_issue(k_from, k_to);
            let (bpm_sev, bpm_label, bpm_color) = tempo_delta(
                s.facts.get(&from).and_then(|f| f.bpm),
                s.facts.get(&to).and_then(|f| f.bpm),
            );
            let roughness = u16::from(key_sev) * 10
                + u16::from(bpm_sev) * 6
                + if needs_work { 12 } else { 0 }
                + if !done { 4 } else { 0 };
            (
                index, from, to, key, done, needs_work, roughness, key_label, key_tone, bpm_label,
                bpm_color,
            )
        })
        .filter(|(_, _, _, _, done, _, _, _, _, _, _)| s.practise.show_done || !*done)
        .collect();
    ranked.sort_by(|a, b| b.6.cmp(&a.6).then_with(|| a.0.cmp(&b.0)));

    let progress = if total == 0 {
        0.0
    } else {
        done_count as f32 / total as f32
    };
    let toggle_label = if s.practise.show_done {
        "Hide practised"
    } else {
        "Show all"
    };
    let header = row()
        .px(28.0)
        .pt(24.0)
        .pb(16.0)
        .center_y()
        .gap(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(format!("Practise · {}", draft.name))
                        .font(TextStyle::new(24.0, 650.0).tracking(-0.3))
                        .color(INK)
                        .truncate(),
                )
                .child(
                    text(format!(
                        "{done_count} of {total} transitions landed · roughest first"
                    ))
                    .font(TextStyle::new(13.0, 500.0).features("'tnum' 1"))
                    .color(MUTED),
                ),
        )
        .child(
            el().w(140.0)
                .h(6.0)
                .radius(6.0)
                .fill(CONTROL)
                .child(
                    el().h(6.0)
                        .w((140.0 * progress).max(if done_count > 0 { 6.0 } else { 0.0 }))
                        .radius(6.0)
                        .fill(ACCENT),
                ),
        )
        .child(
            Button::new(toggle_label)
                .variant(ButtonVariant::Neutral)
                .on_press(|s: &mut State| s.practise.show_done = !s.practise.show_done)
                .build(k)
                .key("practise-toggle-done"),
        );

    let mut list = col().px(28.0).pb(36.0).gap(10.0);
    if total == 0 {
        list = list.child(
            col()
                .pt(72.0)
                .center()
                .gap(8.0)
                .child(
                    text("Add at least two tracks to your set")
                        .font(TextStyle::new(18.0, 600.0))
                        .color(INK),
                )
                .child(
                    text("Every transition in the active set shows up here for focused rehearsal.")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(MUTED),
                ),
        );
    } else if ranked.is_empty() {
        list = list.child(
            col()
                .pt(72.0)
                .center()
                .gap(8.0)
                .child(
                    text("All transitions landed")
                        .font(TextStyle::new(20.0, 650.0))
                        .color(INK),
                )
                .child(
                    text("Switch to Perform when you are ready to run the whole set on your decks.")
                        .font(TextStyle::new(13.0, 400.0))
                        .color(MUTED),
                ),
        );
    } else {
        for (
            index,
            from,
            to,
            key,
            done,
            needs_work,
            _,
            key_label,
            key_tone,
            bpm_label,
            bpm_color,
        ) in ranked
        {
            let tr = draft.transitions.get(&key);
            let bars = tr.map_or(16, |t| t.bars());
            let preset = preset_label(tr.and_then(|t| t.preset));
            let notes = tr.map(|t| t.notes.trim()).unwrap_or("");
            let from_key = s.facts.get(&from).and_then(|f| f.key.as_deref());
            let to_key = s.facts.get(&to).and_then(|f| f.key.as_deref());
            let key_for_done = key.clone();
            let key_for_studio = key.clone();
            let next_state = if done {
                Rehearsal::NeedsWork
            } else {
                Rehearsal::Works
            };

            let mut info = col()
                .grow(1.0)
                .min_w(0.0)
                .gap(6.0)
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(format!("#{}", index + 1))
                                .font(TextStyle::new(12.0, 700.0).features("'tnum' 1"))
                                .color(MUTED),
                        )
                        .child(
                            text(format!("{} → {}", track_name(s, from), track_name(s, to)))
                                .font(TextStyle::new(15.0, 650.0))
                                .color(INK)
                                .truncate()
                                .grow(1.0)
                                .min_w(0.0),
                        ),
                )
                .child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(key_badge(from_key, true))
                        .child(text("→").font(TextStyle::new(12.0, 600.0)).color(MUTED))
                        .child(key_badge(to_key, true))
                        .child(chip(key_label, key_tone))
                        .child(
                            text(bpm_label)
                                .font(TextStyle::new(13.0, 600.0).features("'tnum' 1"))
                                .color(bpm_color),
                        )
                        .child(
                            text(format!("· {preset} · {bars} bars"))
                                .font(TextStyle::new(13.0, 500.0))
                                .color(MUTED),
                        )
                        .children(needs_work.then(|| chip("Needs work", Tone::Accent))),
                );
            if !notes.is_empty() {
                info = info.child(
                    text(notes)
                        .font(TextStyle::new(13.0, 400.0))
                        .color(SECONDARY)
                        .truncate(),
                );
            } else {
                let artists = format!("{} → {}", track_artist(s, from), track_artist(s, to));
                if artists.trim() != "→" {
                    info = info.child(
                        text(artists)
                            .font(TextStyle::new(12.0, 500.0))
                            .color(MUTED)
                            .truncate(),
                    );
                }
            }

            let card = row()
                .key(format!("practise-card-{key}"))
                .padding(14.0)
                .gap(14.0)
                .center_y()
                .radius(12.0)
                .fill(RAISED)
                .border_gradient(1.0, Color::WHITE.alpha(0.11), LINE)
                .child(
                    row()
                        .gap(4.0)
                        .center_y()
                        .child(cover(s, from, 48.0))
                        .child(cover(s, to, 48.0)),
                )
                .child(info)
                .child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(
                            Button::new("Studio")
                                .variant(ButtonVariant::Neutral)
                                .label_with(|_, ink| {
                                    row()
                                        .center_y()
                                        .gap(6.0)
                                        .child(icon("studio", 15.0, ink))
                                        .child(text("Studio").font(TextStyle::new(13.0, 600.0)).color(ink))
                                })
                                .on_press(move |s: &mut State| {
                                    studio::open_transition(s, key_for_studio.clone());
                                })
                                .build(k)
                                .press_scale(0.97)
                                .key(format!("practise-open-{index}")),
                        )
                        .child(
                            Button::new(if done { "Landed" } else { "Got it" })
                                .variant(ButtonVariant::Ghost)
                                .label_with(move |_, _| {
                                    let fg = if done { INK } else { SURFACE };
                                    row()
                                        .center_y()
                                        .gap(6.0)
                                        .child(icon("check", 15.0, fg))
                                        .child(
                                            text(if done { "Landed" } else { "Got it" })
                                                .font(TextStyle::new(13.0, 650.0))
                                                .color(fg),
                                        )
                                })
                                .on_press(move |s: &mut State| {
                                    set::set_rehearsal(s, key_for_done.clone(), next_state);
                                })
                                .build(k)
                                .h(34.0)
                                .px(12.0)
                                .radius(8.0)
                                .fill(if done { CONTROL } else { ACCENT })
                                .press_scale(0.96)
                                .key(format!("practise-got-{index}")),
                        ),
                );
            list = list.child(card);
        }
    }

    col()
        .key("practise-view")
        .grow(1.0)
        .min_h(0.0)
        .child(header)
        .child(
            col()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(list),
        )
}
