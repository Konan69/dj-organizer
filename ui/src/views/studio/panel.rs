use rune::{El, col, row, text};
use rune_kit::{Button, Kit, Select, SelectAppearance, Slider, TextArea};

use crate::{ACCENT, BG, CONTROL, INK, MUTED, State};

use super::edit_transition;
use super::model::{Band, Mode, Point, Preset, Rehearsal, Transition, clock, points};
use super::paint::tinted;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Side {
    Out,
    In,
}

const PRESETS: [(Preset, &str); 6] = [
    (Preset::BassSwap, "Bass swap"),
    (Preset::Crossfade, "Crossfade"),
    (Preset::HighToLow, "Highs, mids, then bass"),
    (Preset::LowToHigh, "Bass, mids, then highs"),
    (Preset::EchoOut, "Echo out"),
    (Preset::Cut, "Cut"),
];

const MODES: [(Mode, &str); 5] = [
    (Mode::None, "None"),
    (Mode::Crossfade, "Crossfade"),
    (Mode::FadeIn, "Fade in"),
    (Mode::FadeOut, "Fade out"),
    (Mode::Swap, "Swap"),
];

const REHEARSAL: [(Rehearsal, &str); 3] = [
    (Rehearsal::NotTried, "Not tried"),
    (Rehearsal::NeedsWork, "Needs work"),
    (Rehearsal::Works, "Works on decks"),
];

pub(super) fn view(s: &State, k: &Kit, index: usize, layer: &mut Vec<El>) -> El {
    let d = &s.studio;
    let tr = &d.timeline.transitions[index];
    let disabled = d.loading || d.saving;
    let preset = tr.prep.preset.unwrap_or_default();
    let mut presets = column(
        if preset == Preset::Custom {
            "Presets · Custom"
        } else {
            "Presets"
        },
        180.0,
        k,
    );
    for (i, (id, label)) in PRESETS.into_iter().enumerate() {
        presets = presets.child(choice(
            label,
            format!("studio-preset-{i}"),
            preset == id,
            disabled,
            k,
            move |s| {
                edit_transition(s, |prep| {
                    let (bars, eq, fx) = id.spec();
                    prep.preset = Some(id);
                    prep.bars = Some(bars);
                    prep.eq = Some(eq);
                    prep.fx = Some(fx);
                });
            },
        ));
    }

    let mut columns = row()
        .key("studio-transition-controls")
        .h_full()
        .padding(8.0)
        .gap(8.0)
        .child(presets);
    let bands = tr.prep.eq().bands();
    for (i, name) in ["Volume", "Bass", "Mid", "High"].into_iter().enumerate() {
        let band = bands[i];
        let mut controls = column(name, 118.0, k);
        for (j, (mode, label)) in MODES.into_iter().enumerate() {
            controls = controls.child(choice(
                label,
                format!("studio-band-{i}-{j}"),
                band.mode == mode,
                disabled,
                k,
                move |s| {
                    let at = if band.mode != mode && matches!(mode, Mode::Swap | Mode::Crossfade) {
                        0.5
                    } else {
                        band.at
                    };
                    set_band(s, i, Band::new(mode, at));
                },
            ));
        }
        if matches!(band.mode, Mode::Swap | Mode::Crossfade) {
            controls = controls
                .child(
                    text(format!("{:.0}%", 100.0 * band.at))
                        .font(k.ty.text_small)
                        .color(MUTED)
                        .px(6.0),
                )
                .child(
                    Slider::new(format!("studio-band-position-{i}"), band.at as f32)
                        .label(format!("{name} position"))
                        .hide_label()
                        .width(96.0)
                        .step(0.01)
                        .range(0.0..=1.0)
                        .disabled(disabled)
                        .on_change(move |s: &mut State, at, commit| {
                            if commit {
                                set_band(s, i, Band::new(band.mode, f64::from(at)));
                            }
                        })
                        .build(k),
                );
        }
        columns = columns.child(controls);
    }

    let offset = tr.prep.offset_beats.unwrap_or(0.0);
    let mut points = col()
        .w(260.0)
        .h_full()
        .padding(8.0)
        .gap(6.0)
        .fill(BG)
        .radius(8.0)
        .child(point_select(s, k, tr, Side::Out, index, layer))
        .child(point_select(s, k, tr, Side::In, index + 1, layer))
        .child(
            row()
                .justify_between()
                .child(label("Nudge B", k))
                .child(label(format!("{offset:+} beats"), k)),
        );
    let mut nudge = row().gap(3.0);
    for (step, caption) in [
        (-4.0, "−1 bar"),
        (-1.0, "−1 beat"),
        (1.0, "+1 beat"),
        (4.0, "+1 bar"),
    ] {
        nudge = nudge.child(choice(
            caption,
            format!("studio-nudge-{step}"),
            false,
            disabled,
            k,
            move |s| {
                edit_transition(s, |prep| {
                    prep.offset_beats = Some((offset + step).clamp(-64.0, 64.0))
                });
            },
        ));
    }
    points = points.child(nudge);
    for warning in &tr.warnings {
        points = points.child(text(*warning).font(k.ty.text_small).color(ACCENT));
    }
    let mut rehearsal = row().gap(4.0);
    for (i, (status, caption)) in REHEARSAL.into_iter().enumerate() {
        rehearsal = rehearsal.child(choice(
            caption,
            format!("studio-rehearsal-{i}"),
            tr.prep.rehearsal() == status,
            disabled,
            k,
            move |s| {
                edit_transition(s, |prep| {
                    prep.rehearsal = Some(status);
                    prep.practiced = status == Rehearsal::Works;
                });
            },
        ));
    }

    let notes = column("Rehearsal", 300.0, k)
        .gap(6.0)
        .child(rehearsal)
        .child(label("Notes", k))
        .child(
            TextArea::new(&d.notes)
                .label("Notes")
                .width(None)
                .rows(3)
                .disabled(disabled)
                .on_edit(|s: &mut State| &mut s.studio.notes)
                .on_submit(|s: &mut State, _| save_notes(s))
                .build(k)
                .key("studio-notes"),
        )
        .child(row().justify_end().child(choice(
            "Save notes",
            "studio-save-notes",
            false,
            disabled || d.notes.text == tr.prep.notes,
            k,
            save_notes,
        )));
    col()
        .key("studio-panel-scroll")
        .h_full()
        .min_w(0.0)
        .scroll_x()
        .child(columns.child(points).child(notes))
}

fn point_select(
    s: &State,
    k: &Kit,
    tr: &Transition,
    side: Side,
    clip: usize,
    layer: &mut Vec<El>,
) -> El {
    let d = &s.studio;
    let (name, key, resolved, stored) = match side {
        Side::Out => (
            "Leave A at",
            "studio-mix-out",
            &tr.mix_out,
            &tr.prep.mix_out,
        ),
        Side::In => ("Start B at", "studio-mix-in", &tr.mix_in, &tr.prep.mix_in),
    };
    let auto = format!("Auto · {resolved}");
    let mut options = vec![(auto.clone(), None)];
    if let Some(a) = d.analyses.get(&d.timeline.clips[clip].id) {
        for p in points(a) {
            options.push((point_name(&p), Some(p)));
        }
    }
    let mut current = auto;
    if let Some(p) = stored {
        current = point_name(p);
        if !options.iter().any(|(label, _)| label == &current) {
            options.push((current.clone(), Some(p.clone())));
        }
    }
    let labels = options
        .iter()
        .map(|(label, _)| label.as_str())
        .collect::<Vec<_>>();
    col().gap(4.0).child(label(name, k)).child(
        Select::new(key, &labels)
            .label(name)
            .appearance(SelectAppearance::Field)
            .width(244.0)
            .current(Some(&current))
            .open(d.point_menu == Some(side) && !d.loading && !d.saving)
            .on_toggle(move |s: &mut State| {
                let d = &mut s.studio;
                if !d.loading && !d.saving {
                    d.point_menu = if d.point_menu == Some(side) {
                        None
                    } else {
                        Some(side)
                    };
                }
            })
            .on_close(|s: &mut State| s.studio.point_menu = None)
            .on_choose(move |s: &mut State, value, _| {
                s.studio.point_menu = None;
                let Some((_, point)) = options.iter().find(|(label, _)| label == value) else {
                    return;
                };
                let mut point = point.clone();
                if let Some(p) = &mut point {
                    p.label = p.label.chars().take(120).collect();
                }
                edit_transition(s, |prep| match side {
                    Side::Out => prep.mix_out = point,
                    Side::In => prep.mix_in = point,
                });
            })
            .build(k, layer),
    )
}

fn point_name(point: &Point) -> String {
    format!("{} · {}", point.label, clock(point.time))
}

fn set_band(s: &mut State, index: usize, band: Band) {
    edit_transition(s, |prep| {
        let mut eq = prep.eq();
        match index {
            0 => eq.volume = band,
            1 => eq.bass = band,
            2 => eq.mid = band,
            _ => eq.high = band,
        }
        prep.preset = Some(Preset::Custom);
        prep.eq = Some(eq);
    });
}

fn save_notes(s: &mut State) {
    if s.studio.notes.text.encode_utf16().count() > 2000 {
        s.studio.error = Some("Notes must be 2,000 characters or fewer".into());
        return;
    }
    let notes = s.studio.notes.text.clone();
    edit_transition(s, |prep| prep.notes = notes);
}

fn column(title: &str, width: f32, k: &Kit) -> El {
    col()
        .w(width)
        .h_full()
        .padding(8.0)
        .gap(3.0)
        .fill(BG)
        .radius(8.0)
        .child(label(title, k))
}

fn label(value: impl Into<String>, k: &Kit) -> El {
    text(value.into()).font(k.ty.ui_medium).color(MUTED)
}

fn choice(
    label: &str,
    key: impl Into<String>,
    active: bool,
    disabled: bool,
    k: &Kit,
    f: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(label)
        .disabled(disabled)
        .on_press(f)
        .build(k)
        .key(key)
        .h(26.0)
        .fill(if active {
            tinted(ACCENT, 0.25)
        } else {
            CONTROL
        })
        .color(INK)
}
