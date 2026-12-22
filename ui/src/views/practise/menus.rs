use std::collections::HashSet;

use audio::live::{LiveEngineSnapshot, TEMPO_RANGES};
use backend::Id;
use midi::Deck;
use rune::{Color, El, TextStyle, col, el, row, text};
use rune_kit::{Kit, Placement, Slider, TextInput, popover};

use crate::{State, clickable};

use super::engine::{self, close_popover, current_snapshot, effective_bpm, save_prefs};
use super::layout::{
    BarNums, ChipMode, DecksPrefs, FxMode, JUMP_SIZES, JogStyle, LibMode, MixerMode, PopoverKind,
    VIBE_OPTIONS, WaveColor, WaveOrient, WavePos,
};
use super::theme::{
    btn, ctl, ctl_h, display_section_name, format_mmss, icon_btn, ink, line, line2, mut_fg, pop_bg,
    sec, seg_btn, seg_icon_btn, seg_track, well,
};

const SETTINGS_WIDTH: f32 = 352.0;

pub(super) fn push_popovers(s: &State, snap: &LiveEngineSnapshot, k: &Kit, layer: &mut Vec<El>) {
    let Some(kind) = &s.practise.popover else {
        return;
    };
    let (content, anchor, placement) = match kind {
        PopoverKind::Layout => (
            layout_menu(s),
            "open-layout-menu".into(),
            Placement::BottomEnd,
        ),
        PopoverKind::WaveOptions => {
            let lay = &s.practise.prefs.layout;
            let placement = if !lay.is_vertical() && lay.effective_pos() == WavePos::Bottom {
                Placement::TopEnd
            } else {
                Placement::BottomEnd
            };
            (wave_menu(s, k), "open-wave-options".into(), placement)
        }
        PopoverKind::Tempo(deck) => {
            let n = deck.number();
            let expanded = s.practise.prefs.layout.lib == LibMode::Expanded;
            let anchor = if expanded {
                format!("deck-{n}-tempo-mini")
            } else {
                format!("deck-{n}-tempo")
            };
            let placement = match (expanded, deck) {
                (true, Deck::One) => Placement::BottomStart,
                (true, Deck::Two) => Placement::BottomEnd,
                (false, Deck::One) => Placement::RightStart,
                (false, Deck::Two) => Placement::LeftStart,
            };
            (tempo_menu(s, snap, k, *deck), anchor, placement)
        }
        PopoverKind::CueMenu(deck) => (
            cue_menu(s, snap, *deck),
            format!("deck-{}-cuemenu", deck.number()),
            Placement::TopStart,
        ),
        PopoverKind::JumpMenu(deck) => (
            jump_menu(s, *deck),
            format!("deck-{}-jumpmenu", deck.number()),
            Placement::TopStart,
        ),
        PopoverKind::FxMenu(deck) => (
            fx_menu(s, *deck),
            format!("deck-{}-fxmenu", deck.number()),
            Placement::TopStart,
        ),
        PopoverKind::VibesFilter => (
            vibes_menu(&s.practise.browser.filter_vibes),
            "browser-filter-vibes".into(),
            Placement::TopStart,
        ),
        PopoverKind::RowContext {
            track_id,
            anchor_key,
        } => (
            row_menu(s, *track_id),
            anchor_key.clone(),
            Placement::BottomStart,
        ),
    };
    layer.push(
        el().key("decks-popover-scrim")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .fill(well().alpha(0.4))
            .on_press(|s: &mut State| close_popover(s)),
    );
    layer.push(popover::anchored(
        k,
        popover::raised(k, content.key("decks-popover"), 10.0)
            .fill(pop_bg())
            .border(1.0, line2()),
        &anchor,
        placement,
        6.0,
    ));
}

fn settings(rows: impl IntoIterator<Item = (&'static str, El)>) -> El {
    col()
        .w(SETTINGS_WIDTH)
        .px(12.0)
        .py(8.0)
        .children(rows.into_iter().enumerate().map(|(i, (label, control))| {
            row()
                .h(44.0)
                .w_full()
                .center_y()
                .justify_between()
                .gap(8.0)
                .border_sides(
                    [if i == 0 { 0.0 } else { 1.0 }, 0.0, 0.0, 0.0],
                    line(),
                )
                .child(
                    text(label)
                        .font(TextStyle::new(13.0, 550.0))
                        .color(sec()),
                )
                .child(control)
        }))
}

fn change_prefs(s: &mut State, change: impl FnOnce(&mut DecksPrefs)) {
    change(&mut s.practise.prefs);
    save_prefs(s);
}

fn choices<T: Copy + PartialEq + 'static>(
    id: &str,
    current: T,
    options: &[(T, &str)],
    set: fn(&mut DecksPrefs, T),
) -> El {
    seg_track().children(options.iter().map(|&(value, label)| {
        seg_btn(
            label,
            format!("{id}-{label}"),
            value == current,
            false,
            move |s| change_prefs(s, |p| set(p, value)),
        )
    }))
}

fn icon_choices<T: Copy + PartialEq + 'static>(
    id: &str,
    current: Option<T>,
    options: &[(T, &str, &str)],
    set: fn(&mut DecksPrefs, T),
) -> El {
    seg_track().children(options.iter().map(|&(value, glyph, tooltip)| {
        seg_icon_btn(
            glyph,
            tooltip,
            format!("{id}-{glyph}"),
            current == Some(value),
            false,
            move |s| change_prefs(s, |p| set(p, value)),
        )
    }))
}

const OFF_ON: [(bool, &str); 2] = [(false, "Off"), (true, "On")];

fn layout_menu(s: &State) -> El {
    let lay = &s.practise.prefs.layout;
    let mut rows = vec![
        (
            "Jog wheel",
            choices(
                "layout-jog",
                lay.jog,
                &[
                    (JogStyle::None, "None"),
                    (JogStyle::Compact, "Compact"),
                    (JogStyle::Cdj, "CDJ"),
                    (JogStyle::Vinyl, "Vinyl"),
                ],
                |p, v| p.layout.jog = v,
            ),
        ),
        (
            "Waveforms",
            icon_choices(
                "layout-orient",
                lay.waves.then_some(lay.orient),
                &[
                    (WaveOrient::Horizontal, "waveH", "Side to side"),
                    (WaveOrient::Vertical, "waveV", "Top to bottom"),
                ],
                |p, v| {
                    p.layout.waves = true;
                    p.layout.orient = v;
                },
            ),
        ),
    ];
    if lay.orient != WaveOrient::Vertical {
        rows.push((
            "Position",
            icon_choices(
                "layout-pos",
                lay.waves.then_some(lay.pos),
                &[
                    (WavePos::Top, "posTop", "Above the decks"),
                    (WavePos::Middle, "posMid", "Between the decks"),
                    (WavePos::Bottom, "posBot", "Below the decks"),
                ],
                |p, v| {
                    p.layout.waves = true;
                    p.layout.pos = v;
                },
            ),
        ));
    }
    rows.push((
        "Mixer",
        choices(
            "layout-mixer",
            lay.mixer,
            &[(MixerMode::Eq, "EQ"), (MixerMode::Stems, "Stems")],
            |p, v| p.layout.mixer = v,
        ),
    ));
    settings(rows)
}

fn wave_menu(s: &State, k: &Kit) -> El {
    let wave = &s.practise.prefs.wave;
    let mut style = k.clone();
    style.c.knob = ink();
    style.c.bg_accent = ink();
    style.c.layer_03 = well();
    let zoom = Slider::new("wave-zoom", (6.0 - wave.bars.log2()) as f32)
        .label("Zoom")
        .hide_label()
        .range(0.0..=6.0)
        .step(0.05)
        .width(168.0)
        .value_text(format!("{:.0} bars", wave.bars))
        .on_change(|s: &mut State, v, done| {
            s.practise.prefs.wave.bars = 2f64.powf(6.0 - f64::from(v)).clamp(1.0, 64.0);
            if done {
                save_prefs(s);
            }
        })
        .build(&style);
    let playhead = Slider::new("wave-playhead", wave.head)
        .label("Playhead")
        .hide_label()
        .range(0.15..=0.85)
        .step(0.01)
        .width(168.0)
        .value_text(format!("{:.0} %", wave.head * 100.0))
        .on_change(|s: &mut State, v, done| {
            s.practise.prefs.wave.head = v.clamp(0.15, 0.85);
            if done {
                save_prefs(s);
            }
        })
        .build(&style);
    settings([
        ("Zoom", zoom),
        ("Playhead", playhead),
        (
            "Colour",
            choices(
                "wave-color",
                wave.color,
                &[
                    (WaveColor::Sections, "Sections"),
                    (WaveColor::Bands, "3-band"),
                    (WaveColor::Spectrum, "Spectrum"),
                ],
                |p, v| p.wave.color = v,
            ),
        ),
        (
            "Section tags",
            choices("wave-tags", wave.tags, &OFF_ON, |p, v| p.wave.tags = v),
        ),
        (
            "Bar numbers",
            choices(
                "wave-nums",
                wave.nums,
                &[
                    (BarNums::Section, "By section"),
                    (BarNums::All, "Whole track"),
                ],
                |p, v| p.wave.nums = v,
            ),
        ),
        (
            "Section strip",
            choices(
                "wave-chips",
                wave.chips,
                &[
                    (ChipMode::Name, "Name"),
                    (ChipMode::Bars, "Bars"),
                    (ChipMode::Both, "Both"),
                ],
                |p, v| p.wave.chips = v,
            ),
        ),
        (
            "Vocals",
            choices("wave-vocals", wave.vocals, &OFF_ON, |p, v| {
                p.wave.vocals = v;
            }),
        ),
    ])
}

fn change_tempo(s: &mut State, deck: Deck, change: impl FnOnce(&mut State, Deck)) {
    change(s, deck);
    let bpm = effective_bpm(s, &current_snapshot(s), deck.index());
    if bpm > 0.0 {
        s.practise.deck_ui[deck.index()].bpm_input = rune::TextEdit::new(&format!("{bpm:.2}"));
    }
}

fn tempo_menu(s: &State, snap: &LiveEngineSnapshot, k: &Kit, deck: Deck) -> El {
    let i = deck.index();
    let n = deck.number();
    let d = &snap.decks[i];
    let empty = d.track_id.or(s.practise.deck_tracks[i]).is_none();
    let key = |id: &str| format!("deck-{n}-tempo-{id}");
    let controls = || row().center_y().gap(4.0);

    let input = TextInput::new(&s.practise.deck_ui[i].bpm_input)
        .label("BPM")
        .width(Some(72.0))
        .height(32.0)
        .text_style(TextStyle::new(13.0, 650.0).features("'tnum' 1"))
        .read_only(empty)
        .on_edit(move |s: &mut State| &mut s.practise.deck_ui[i].bpm_input)
        .on_submit(move |s: &mut State, _| {
            let typed = s.practise.deck_ui[i].bpm_input.text.trim().replace(',', ".");
            change_tempo(s, deck, |s, deck| {
                if let Ok(target) = typed.parse::<f64>() {
                    engine::set_target_bpm(s, deck, target);
                }
            });
        })
        .build(k)
        .key(key("bpm"));
    let bpm = controls()
        .child(input)
        .child(icon_btn("minus", "Slower", key("slower"), false, empty, move |s| {
            change_tempo(s, deck, |s, deck| engine::nudge_tempo(s, deck, -0.1));
        }))
        .child(icon_btn("plus", "Faster", key("faster"), false, empty, move |s| {
            change_tempo(s, deck, |s, deck| engine::nudge_tempo(s, deck, 0.1));
        }))
        .child(btn("Reset", key("reset"), false, empty, move |s| {
            change_tempo(s, deck, engine::reset_tempo);
        }));

    let range = seg_track().children(TEMPO_RANGES.into_iter().map(|range| {
        seg_btn(
            format!("{range:.0}"),
            key(&format!("range-{range:.0}")),
            (d.tempo_range - range).abs() < 0.01,
            false,
            move |s| change_tempo(s, deck, |s, deck| engine::set_tempo_range(s, deck, range)),
        )
        .min_w(0.0)
        .px(0.0)
        .w(28.0)
    }));

    let key_lock = seg_track().children(OFF_ON.into_iter().map(|(on, label)| {
        seg_btn(
            label,
            key(&format!("lock-{label}")),
            d.key_lock == on,
            false,
            move |s| engine::set_key_lock(s, deck, on),
        )
    }));

    let shift = d.key_shift_semitones;
    let matching = if shift.abs() >= 0.05 {
        btn(format!("Reset ({shift:+.0} st)"), key("key-reset"), false, false, move |s| {
            engine::set_key_shift(s, deck, 0.0);
        })
    } else {
        match engine::suggested_key_shift(s, deck) {
            Some(0) => btn("In key", key("key-match"), false, true, |_| {}),
            Some(sh) => btn(
                format!("Match Deck {} ({sh:+} st)", 3 - n),
                key("key-match"),
                false,
                false,
                move |s| engine::set_key_shift(s, deck, f32::from(sh)),
            ),
            None => btn("No match", key("key-match"), false, true, |_| {}),
        }
    };
    let key_match = controls()
        .child(
            btn("−1 st", key("key-down"), false, empty, move |s| {
                engine::shift_key(s, deck, -1);
            })
            .px(8.0),
        )
        .child(
            btn("+1 st", key("key-up"), false, empty, move |s| {
                engine::shift_key(s, deck, 1);
            })
            .px(8.0),
        )
        .child(matching);

    let track_bpm = controls()
        .child(btn("÷2", key("half"), false, empty, move |s| {
            change_tempo(s, deck, |s, deck| engine::scale_track_bpm(s, deck, 0.5));
        }))
        .child(btn("×2", key("double"), false, empty, move |s| {
            change_tempo(s, deck, |s, deck| engine::scale_track_bpm(s, deck, 2.0));
        }))
        .child(btn("Tap", key("tap"), false, empty, move |s| {
            change_tempo(s, deck, engine::tap_track_bpm);
        }));

    settings([
        ("BPM", bpm),
        ("Range ±%", range),
        ("Key lock", key_lock),
        ("Key match", key_match),
        ("Track BPM", track_bpm),
    ])
}

struct Item {
    label: String,
    hint: String,
    active: bool,
    disabled: bool,
}

impl Item {
    fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hint: String::new(),
            active: false,
            disabled: false,
        }
    }

    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    fn build(self, key: String, action: impl Fn(&mut State) + 'static) -> El {
        let item = row()
            .h(32.0)
            .w_full()
            .px(10.0)
            .center_y()
            .justify_between()
            .radius(6.0)
            .fill(if self.active { ctl() } else { Color::TRANSPARENT })
            .child(
                text(self.label.clone())
                    .font(TextStyle::new(13.0, if self.active { 700.0 } else { 550.0 }))
                    .color(if self.active { ink() } else { sec() }),
            )
            .child(
                text(self.hint)
                    .font(TextStyle::new(11.0, 500.0).features("'tnum' 1"))
                    .color(mut_fg()),
            );
        if self.disabled {
            return item.key(key).label(self.label).disabled(true).opacity(0.35);
        }
        clickable(
            item.hover_fill(ctl_h()).focus_ring(2.0, -2.0, ink()),
            self.label,
            key,
            move |s| {
                action(s);
                close_popover(s);
            },
        )
    }
}

fn menu(width: f32, items: Vec<El>) -> El {
    col().w(width).padding(6.0).children(items)
}

fn cue_menu(s: &State, snap: &LiveEngineSnapshot, deck: Deck) -> El {
    let i = deck.index();
    let tag = &s.practise.deck_ui[i].cue_tag;
    let track = snap.decks[i].track_id.or(s.practise.deck_tracks[i]);
    let mut points = Vec::new();
    if track.is_some() {
        points.push(("Track start".to_owned(), "Start".to_owned(), 0.0));
    }
    if let Some(analysis) = track.and_then(|id| s.practise.deck_analyses.get(&id)) {
        if let Some(brain) = &analysis.track_brain {
            for (name, sec) in [
                ("Mix in", brain.automix_in_sec),
                ("Mix out", brain.automix_out_sec),
            ] {
                if sec > 0.0 {
                    points.push((name.into(), name.into(), sec));
                }
            }
        }
        let mut seen = HashSet::new();
        for phrase in &analysis.phrases {
            let name = display_section_name(&phrase.label);
            if seen.insert(name.clone()) {
                points.push((name.clone(), name, phrase.start));
            }
        }
    }
    let mut items = vec![Item::new("Manual cue").active(tag.is_empty()).build(
        format!("deck-{}-cue-manual", deck.number()),
        move |s| s.practise.deck_ui[i].cue_tag.clear(),
    )];
    items.extend(points.into_iter().map(|(label, name, sec)| {
        Item::new(label).hint(format_mmss(sec)).active(*tag == name).build(
            format!("deck-{}-cue-{name}", deck.number()),
            move |s| engine::set_cue_point(s, deck, sec, name.clone()),
        )
    }));
    menu(200.0, items)
}

fn jump_menu(s: &State, deck: Deck) -> El {
    let i = deck.index();
    let current = s.practise.deck_ui[i].jump;
    let items = JUMP_SIZES
        .into_iter()
        .map(|size| {
            let label = size.menu_label();
            let key = format!("deck-{}-jump-{label}", deck.number());
            Item::new(label)
                .active(size == current)
                .build(key, move |s| s.practise.deck_ui[i].jump = size)
        })
        .collect();
    menu(180.0, items)
}

fn fx_menu(s: &State, deck: Deck) -> El {
    let i = deck.index();
    let current = s.practise.deck_ui[i].fx;
    let items = [(FxMode::Filter, "Filter"), (FxMode::Echo, "Echo")]
        .into_iter()
        .map(|(fx, label)| {
            Item::new(label).active(fx == current).build(
                format!("deck-{}-fx-{label}", deck.number()),
                move |s| s.practise.deck_ui[i].fx = fx,
            )
        })
        .collect();
    menu(160.0, items)
}

fn vibes_menu(selected: &HashSet<&'static str>) -> El {
    let mut header = row().h(32.0).w_full().center_y().justify_between().child(
        text("Vibes")
            .font(TextStyle::new(13.0, 650.0))
            .color(ink()),
    );
    if !selected.is_empty() {
        header = header.child(btn("Clear", "vibes-clear", false, false, |s| {
            s.practise.browser.filter_vibes.clear();
            s.practise.browser.selected_row = 0;
        }));
    }
    col().w(280.0).padding(12.0).gap(8.0).child(header).child(
        row()
            .w_full()
            .flex_wrap()
            .gap(6.0)
            .children(VIBE_OPTIONS.into_iter().map(|vibe| {
                btn(
                    vibe,
                    format!("vibe-{vibe}"),
                    selected.contains(vibe),
                    false,
                    move |s| {
                        let browser = &mut s.practise.browser;
                        if !browser.filter_vibes.remove(vibe) {
                            browser.filter_vibes.insert(vibe);
                        }
                        browser.selected_row = 0;
                    },
                )
            })),
    )
}

fn row_menu(s: &State, track: Id) -> El {
    let mut items: Vec<El> = [(Deck::One, "Ctrl ←"), (Deck::Two, "Ctrl →")]
        .into_iter()
        .map(|(deck, hint)| {
            Item::new(format!("Load on deck {}", deck.number()))
                .hint(hint)
                .build(format!("row-menu-load-{}", deck.number()), move |s| {
                    engine::load_deck(s, deck, track, None);
                })
        })
        .collect();
    if s.facts.get(&track).and_then(|f| f.bpm).is_none() {
        let analyzing = s.analysis_status.active == Some(track);
        items.push(
            Item::new(if analyzing { "Analyzing…" } else { "Analyze" })
                .disabled(analyzing)
                .build("row-menu-analyze".into(), move |s| {
                    s.enqueue_analysis(&[track]);
                }),
        );
    }
    let queued = s.practise.headphone_cues.contains(&track);
    items.push(
        Item::new(if queued { "Remove from queue" } else { "Add to queue" })
            .hint("Ctrl ↵")
            .build("row-menu-queue".into(), move |s| {
                engine::toggle_queue(s, track);
            }),
    );
    menu(228.0, items)
}
