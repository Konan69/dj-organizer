use std::path::PathBuf;

use rune::{Align, Color, El, Key, LineCap, ScrollSpec, TextStyle, col, el, oklch, row, text};
use rune_kit::{Select, SelectAppearance, Button, ButtonVariant, Kit, ScrollBar, ScrollBarStyle, TextArea, TextInput};

use crate::kit::{Tone, chip, cover, energy_color, energy_meter, icon, key_badge};
use crate::{
    ACCENT, BG, CONTROL, INK, MUTED, RAISED, SECONDARY, SURFACE, State, WARN, keys, player,
};

use crate::views::studio::{self, model::{Timeline, clock}};
use super::*;

const LINE: Color = Color {
    a: 0.08,
    ..Color::WHITE
};
const LINE_STRONG: Color = Color {
    a: 0.15,
    ..Color::WHITE
};

fn action(
    k: &Kit,
    label: impl Into<String>,
    key: impl Into<String>,
    enabled: bool,
    on_press: impl Fn(&mut State) + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::Neutral)
        .disabled(!enabled)
        .on_press(on_press)
        .build(k)
        .key(key)
}

fn small(k: &Kit, value: impl Into<String>) -> El {
    text(value).font(k.ty.text_small).color(MUTED)
}

fn heading(value: &'static str) -> El {
    text(value)
        .font(TextStyle::new(13.0, 600.0).lh(16.9))
        .color(SECONDARY)
}

fn title(track: Option<&Track>) -> &str {
    track.map_or("Unavailable track", Track::name)
}

fn key(s: &State, id: Id) -> Option<keys::Camelot> {
    keys::parse(s.facts.get(&id).and_then(|f| f.key.as_deref()))
}

fn bpm(s: &State, id: Id) -> Option<f64> {
    s.facts.get(&id).and_then(|f| f.bpm)
}

fn compat(from: Option<keys::Camelot>, to: Option<keys::Camelot>) -> (&'static str, Tone) {
    let Some((a, b)) = from.zip(to).map(|(a, b)| (a.rank(), b.rank())) else {
        return ("Key unknown", Tone::Neutral);
    };
    match (
        a / 2 == b / 2,
        a % 2 == b % 2,
        (b / 2 - a / 2).rem_euclid(12),
    ) {
        (true, true, _) => ("Same key", Tone::Ok),
        (true, false, _) | (_, true, 1 | 11) => ("Harmonic", Tone::Ok),
        (_, true, 2 | 7) => ("Energy boost", Tone::Info),
        _ => ("Key clash", Tone::Danger),
    }
}

fn tempo(from: Option<f64>, to: Option<f64>) -> Option<El> {
    let (from, to) = from.zip(to).filter(|(from, to)| *from > 0.0 && *to > 0.0)?;
    let ratio = to / from;
    let shift = (to - from) / from * 100.0;
    let (label, ink) = if (ratio - 2.0).abs() < 0.12 {
        ("Double time".into(), SECONDARY)
    } else if (ratio - 0.5).abs() < 0.03 {
        ("Half time".into(), SECONDARY)
    } else if shift.abs() < 0.05 {
        ("Same tempo".into(), SECONDARY)
    } else {
        let sign = if shift > 0.0 { '+' } else { '−' };
        let ink = if shift.abs() > 6.0 { WARN } else { SECONDARY };
        (format!("{sign}{:.1}%", shift.abs()), ink)
    };
    Some(
        text(label)
            .font(TextStyle::new(13.0, 400.0).features("'tnum' 1"))
            .color(ink),
    )
}

fn format_bpm(bpm: Option<f64>) -> String {
    match bpm {
        Some(n) if (n - n.round()).abs() < 0.05 => format!("{n:.0}"),
        Some(n) => format!("{n:.1}"),
        None => "—".into(),
    }
}

fn preview(s: &State, id: Id, size: f32, prefix: &str, title: &str) -> El {
    if track(s, id).is_none() {
        return cover(s, id, size);
    }
    let playing = s.player.is_playing(id);
    let mut tile = el()
        .key(format!("set-{prefix}-play-{id}"))
        .size(size, size)
        .radius(6.0)
        .hover_group()
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .role("button")
        .label(format!(
            "{} {title}",
            if playing { "Pause" } else { "Play" }
        ))
        .on_press(move |s: &mut State| s.player.play_or_toggle(id, s.backend.as_deref()))
        .child(cover(s, id, size))
        .child(
            el().size(size, size)
                .absolute(0.0, 0.0)
                .radius(6.0)
                .center()
                .hover_passes_below()
                .fill(Color::BLACK.alpha(0.5))
                .group_opacity(if playing { 1.0 } else { 0.0 }, 1.0)
                .child(icon(if playing { "pause" } else { "play" }, 18.0, INK)),
        );
    if s.player.id == Some(id) {
        tile = tile.child(
            el().size(size, size)
                .absolute(0.0, 0.0)
                .radius(6.0)
                .border(2.0, ACCENT),
        );
    }
    tile
}

fn add_tracks_button(k: &Kit, label: &'static str, glyph: &'static str, enabled: bool) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .label_with(move |_, _| {
            let ink = oklch(0.2, 0.03, 35.0);
            row()
                .center_y()
                .gap(8.0)
                .child(icon(glyph, 16.0, ink))
                .child(text(label).font(TextStyle::new(14.0, 650.0)).color(ink))
        })
        .disabled(!enabled)
        .on_press(|s: &mut State| {
            s.set.field = TextEdit::default();
            s.set.overlay = Some(Overlay::Tracks);
        })
        .build(k)
        .h(36.0)
        .px(14.0)
        .radius(8.0)
        .fill(ACCENT)
        .hover_fill(oklch(0.79, 0.135, 35.0))
        .key("set-add-tracks")
}

pub(crate) fn view(s: &State, k: &Kit, layer: &mut Vec<El>) -> El {
    let Some(draft) = &s.set.draft else {
        let mut body = col().center().gap(12.0).child(
            text(if s.set.busy {
                "Loading set…"
            } else {
                "Your set didn’t open"
            })
            .color(INK),
        );
        if !s.set.busy {
            body = body.child(action(k, "Try again", "set-retry", true, on_open));
        }
        return body;
    };
    let ready = !s.set.busy && !s.set.save_failed;
    let timeline = studio::model::build(s, draft, &s.studio.analyses);
    let mut head = row()
        .items_end()
        .gap(12.0)
        .px(28.0)
        .pt(24.0)
        .pb(16.0)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(4.0)
                .child(
                    text(&draft.name)
                        .font(TextStyle::new(24.0, 650.0).lh(27.6).tracking(-0.36))
                        .color(INK)
                        .truncate(),
                )
                .child(
                    small(k, metadata(s, draft, &timeline))
                        .font(TextStyle::new(13.0, 400.0).lh(18.85).features("'tnum' 1")),
                ),
        )
        .child(
            Button::new("Undo")
                .variant(ButtonVariant::Ghost)
                .label_with(|_, ink| icon("undo", 18.0, ink))
                .disabled(!ready || s.set.undo.is_empty())
                .on_press(undo)
                .build(k)
                .size(34.0, 34.0)
                .px(0.0)
                .key("set-undo"),
        )
        .child(
            Button::new("Export")
                .variant(ButtonVariant::Ghost)
                .label_with(|_, _| {
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(icon("export", 16.0, INK))
                        .child(text("Export").font(TextStyle::new(14.0, 550.0)).color(INK))
                })
                .disabled(!can_switch(s) || draft.track_ids.is_empty())
                .on_press(|s: &mut State| start_export(s, Export::RunSheet))
                .build(k)
                .h(36.0)
                .px(14.0)
                .radius(8.0)
                .border(1.0, LINE_STRONG)
                .key("set-export"),
        );
    if !draft.track_ids.is_empty() {
        head = head.child(add_tracks_button(k, "Add tracks", "plus", ready));
    }

    let mut main = col().grow(1.0).min_w(0.0).min_h(0.0).child(head);
    if s.set.save_failed {
        main = main.child(
            row()
                .px(28.0)
                .py(6.0)
                .gap(8.0)
                .center_y()
                .child(text("Couldn’t save your last change.").color(INK).grow(1.0))
                .child(action(k, "Retry", "set-retry-save", !s.set.busy, save))
                .child(action(
                    k,
                    "Use saved",
                    "set-use-saved",
                    !s.set.busy,
                    use_saved,
                )),
        );
    }
    if let Some(dialog) = s.set.overlay {
        main = main.child(overlay(s, k, draft, dialog, layer));
    }
    let scrollbar = ScrollBarStyle::native(oklch(0.415, 0.004, 100.0), oklch(0.48, 0.004, 100.0))
        .webkit_parts(12.0, 3.0, 0.0)
        .inside()
        .always_visible();
    let mut order = col()
        .key("set-order-content")
        .pl(16.0)
        .pr(28.0)
        .pt(4.0)
        .pb(48.0);
    if draft.track_ids.is_empty() {
        order = order.child(
            col()
                .pt(96.0)
                .gap(12.0)
                .center()
                .child(
                    text("Start your set")
                        .font(TextStyle::new(20.0, 650.0))
                        .color(INK),
                )
                .child(add_tracks_button(k, "Browse library", "library", ready)),
        );
    }
    if !draft.track_ids.is_empty() || !draft.sequences.is_empty() {
        if let Some(arc) = energy_arc(s, k, draft) {
            order = order.child(arc.ml(12.0));
        }
        if timeline.clips.len() == draft.track_ids.len() {
            order = order.child(flow(s, k, &timeline).ml(12.0));
        }
        order = order.child(sequences(s, k, draft, &timeline).ml(12.0));
        order = order.child(heading("Track order").ml(12.0).mt(16.0).mb(8.0));
    }
    for (index, &id) in draft.track_ids.iter().enumerate() {
        order = order.child(track_row(s, k, draft, index, id));
        if let Some(&to) = draft.track_ids.get(index + 1) {
            let pair = format!("{id}:{to}");
            let handoff = timeline.transitions.iter().find(|tr| tr.key == pair)
                .filter(|_| timeline.clips.len() == draft.track_ids.len());
            order = order.child(connector(s, k, draft, id, to, handoff));
        }
    }
    main = main.child(
        col()
            .key("set-order")
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(order)
            .scroll_bar_styled(scrollbar),
    );
    row()
        .key("set-view")
        .fill(BG.alpha(0.40))
        .h_full()
        .min_h(0.0)
        .child(main)
        .child(panel(s, k, draft, scrollbar))
}

/// DaJent-style Set Energy Arc showing 1-10 dancefloor progression across the set.
fn energy_arc(s: &State, k: &Kit, draft: &Draft) -> Option<El> {
    let points: Vec<(usize, Option<f32>)> = draft
        .track_ids
        .iter()
        .enumerate()
        .map(|(i, id)| (i, s.facts.get(id).and_then(|f| f.energy_1_10)))
        .collect();
    let known: Vec<f32> = points.iter().filter_map(|(_, e)| *e).collect();
    if known.is_empty() {
        return None;
    }
    let avg = known.iter().sum::<f32>() / known.len() as f32;
    let peak = known.iter().copied().fold(0.0_f32, f32::max);
    let low = known.iter().copied().fold(10.0_f32, f32::min);
    let summary = format!("Range {low:.1}–{peak:.1} · Avg {avg:.1} / 10");

    let chart = rune::canvas_with(move |[w, h], _| {
        let mut shape = rune::Shape::new().view_box(w, h);
        if w <= 8.0 || h <= 8.0 || points.is_empty() {
            return shape;
        }
        // Subtle 3 / 6 / 9 horizontal guide lines
        for level in [3.0_f32, 6.0, 9.0] {
            let y = h - 6.0 - ((level - 1.0) / 9.0) * (h - 14.0);
            shape = shape.rect([0.0, y, w, 1.0], Color::WHITE.alpha(0.06));
        }
        let n = points.len();
        let slot_w = w / n as f32;
        let bar_w = (slot_w * 0.56).clamp(6.0, 32.0);
        let mut prev_pt: Option<[f32; 2]> = None;
        for (idx, energy) in &points {
            let cx = (*idx as f32 + 0.5) * slot_w;
            if let Some(e) = energy {
                let norm = ((*e - 1.0) / 9.0).clamp(0.05, 1.0);
                let bh = norm * (h - 14.0);
                let top = h - 6.0 - bh;
                let col = energy_color(*e);
                shape = shape.rect([cx - bar_w * 0.5, top, bar_w, bh], col.alpha(0.24));
                let pt = [cx, top];
                if let Some(prev) = prev_pt {
                    shape = shape.line(prev, pt, 2.0, LineCap::Round, col.alpha(0.85));
                }
                shape = shape.rect([cx - 3.0, top - 3.0, 6.0, 6.0], col);
                prev_pt = Some(pt);
            } else {
                prev_pt = None;
            }
        }
        shape
    })
    .w_full()
    .h(58.0);

    Some(
        col()
            .key("set-energy-arc")
            .gap(6.0)
            .mb(16.0)
            .px(12.0)
            .py(10.0)
            .radius(8.0)
            .fill(SURFACE)
            .border(1.0, LINE)
            .child(
                row()
                    .center_y()
                    .justify_between()
                    .child(heading("Energy arc"))
                    .child(
                        small(k, summary)
                            .font(TextStyle::new(12.0, 500.0).features("'tnum' 1")),
                    ),
            )
            .child(chart),
    )
}

fn flow(s: &State, k: &Kit, timeline: &Timeline) -> El {
    let duration = timeline.duration;
    let mut chart = col().gap(4.0).key("set-flow").mb(18.0)
        .on_layout(|s: &mut State, rect| s.set.flow_width = rect[2]);
    if duration <= 0.0 {
        return chart;
    }
    let mut ruler = row().justify_between().mb(4.0);
    for i in 0..=4 {
        ruler = ruler.child(small(k, clock(duration * i as f64 / 4.0)));
    }
    chart = chart.child(row().center_y().justify_between()
        .child(heading("Set flow"))
        .child(action(k, "Open Studio", "set-flow-studio", !s.set.busy, |s| {
            s.player.pause();
            crate::switch_tab(s, crate::Tab::Studio);
        })))
        .child(ruler);
    let mut lanes: Vec<Vec<(usize, &studio::model::Clip)>> = Vec::new();
    for (index, clip) in timeline.clips.iter().enumerate() {
        if let Some(lane) = lanes.iter_mut().find(|row| {
            row.last().is_some_and(|(_, prev)| prev.lane == clip.lane && prev.end <= clip.start)
        }) {
            lane.push((index, clip));
        } else {
            lanes.push(vec![(index, clip)]);
        }
    }
    for lane in lanes {
        let mut strip = row().h(68.0).fill(SURFACE).radius(6.0).clip_rounded(6.0);
        for (index, clip) in lane {
            let id = clip.id;
            let length = clip.end - clip.start;
            let offset = clip.source_start;
            let tint = if clip.lane == 0 { oklch(0.81, 0.12, 219.0) } else { oklch(0.81, 0.14, 53.0) };
            let left = (clip.start / duration) as f32 * s.set.flow_width;
            let width = (length / duration) as f32 * s.set.flow_width;
            let tempo = format!("{} BPM", format_bpm(clip.bpm));
            let caption = if timeline.clips.len() > 8 || width < 78.0 { (index + 1).to_string() } else { clip.name.clone() };
            let mut bar = col().absolute(left, 0.0).size(width, 68.0).clip_soft(0.0)
                .fill(tint.alpha(0.10)).hover_fill(tint.alpha(0.2))
                .child(row().px(6.0).h(26.0).center_y().gap(6.0)
                    .children((width >= 28.0).then(|| text(caption).font(TextStyle::new(12.5, 650.0)).color(INK).truncate()))
                    .children((width >= 150.0).then(|| small(k, &tempo).color(tint))));
            if let Some(audio) = s.studio.analyses.get(&id).filter(|a| a.bands.is_some()).cloned() {
                bar = bar.child(rune::canvas_with(move |[w, h], _| {
                    let bands = audio.bands.as_ref().unwrap();
                    let mut wave = rune::Shape::new().view_box(w, h);
                    let n = bands.low.len().min(bands.mid.len()).min(bands.high.len());
                    for x in 0..w as usize {
                        let at = |x: usize| ((offset + length * x as f64 / f64::from(w)) * bands.rate) as usize;
                        let start = at(x);
                        let stop = at(x + 1).max(start + 1).min(n);
                        if start >= stop { continue; }
                        let level = (start..stop).map(|i| bands.low[i].max(bands.mid[i]).max(bands.high[i]))
                            .sum::<f32>() / (stop - start) as f32;
                        let amp = level * h / 200.0;
                        wave = wave.rect([x as f32, h * 0.5 - amp, 1.0, 2.0 * amp], tint);
                    }
                    wave
                }).w_full().h(38.0));
            }
            strip = strip.child(crate::clickable(
                bar.help(format!("{} · {} · {tempo}", clock(clip.start), clip.name)),
                format!("Track notes for {}", clip.name), format!("flow-track-{id}"),
                move |s| open_track(s, id),
            ));
        }
        chart = chart.child(strip);
    }
    chart
}

fn sequences(s: &State, k: &Kit, draft: &Draft, timeline: &Timeline) -> El {
    let mut list = col().gap(6.0).pb(12.0).border_sides([0.0, 0.0, 1.0, 0.0], LINE)
        .child(row().center_y().justify_between()
            .child(heading("Sequences"))
            .child(action(k, "+ New sequence", "set-new-sequence", !s.set.save_failed && draft.track_ids.len() >= 2, |s| {
                s.set.range = [0, s.set.draft.as_ref().unwrap().track_ids.len() - 1];
                s.set.range_menu = None;
                s.set.sequence_name = TextEdit::default();
                s.set.field = TextEdit::default();
                s.set.overlay = Some(Overlay::Sequence(None));
            })));
    for (index, seq) in draft.sequences.iter().enumerate() {
        let names = seq.track_ids.iter().map(|&id| title(track(s, id))).collect::<Vec<_>>().join(" → ");
        let mut covers = row().gap(3.0);
        for &id in seq.track_ids.iter().take(3) {
            covers = covers.child(cover(s, id, 36.0));
        }
        let in_order = draft.track_ids.windows(seq.track_ids.len()).any(|ids| ids == seq.track_ids);
        let mut item = row().center_y().gap(12.0).padding(10.0).fill(SURFACE).radius(6.0);
        item = item.child(crate::clickable(
            row().grow(1.0).min_w(0.0).center_y().gap(12.0).hover_fill(RAISED)
                .child(covers)
                .child(col().grow(1.0).min_w(0.0).gap(3.0)
                    .child(text(&seq.name).font(TextStyle::new(14.0, 650.0)).color(INK).truncate())
                    .child(small(k, names).truncate())
                    .children((!seq.notes.is_empty()).then(|| small(k, &seq.notes).color(SECONDARY).max_lines(2))))
                .child(icon("notes", 16.0, SECONDARY)),
            format!("Edit {}", seq.name), format!("set-sequence-{index}"), move |s| {
                let seq = &s.set.draft.as_ref().unwrap().sequences[index];
                s.set.sequence_name = TextEdit::new(&seq.name);
                s.set.field = TextEdit::new(&seq.notes);
                s.set.overlay = Some(Overlay::Sequence(Some(index)));
            }));
        if !in_order {
            item = item.child(small(k, "Order changed"));
        } else if !timeline.clips.windows(seq.track_ids.len()).any(|clips| {
            clips.iter().map(|c| c.id).eq(seq.track_ids.iter().copied())
        }) {
            item = item.child(small(k, "Missing duration"));
        } else {
            item = item.child(action(k, "Open in Studio", format!("sequence-studio-{index}"), !s.set.busy,
                move |s| {
                    s.player.pause();
                    s.studio.requested_sequence = Some(index);
                    crate::switch_tab(s, crate::Tab::Studio);
                }));
        }
        list = list.child(item);
    }
    list
}

fn sequence_editor(s: &State, k: &Kit, draft: &Draft, index: Option<usize>, layer: &mut Vec<El>) -> El {
    let ready = !s.set.busy && !s.set.save_failed;
    let mut form = col().gap(10.0);
    if let Some(seq) = index.and_then(|i| draft.sequences.get(i)) {
        form = form.child(small(k, seq.track_ids.iter().map(|&id| title(track(s, id))).collect::<Vec<_>>().join(" → ")).wrap().max_lines(3));
    } else {
        let labels = draft.track_ids.iter().enumerate().map(|(i, &id)| format!("{}   {}", i+1, title(track(s, id)))).collect::<Vec<_>>();
        let mut range = row().center_y().gap(10.0).flex_wrap();
        for (side, label) in ["From", "Through"].into_iter().enumerate() {
            let choices = labels.iter().map(String::as_str).collect::<Vec<_>>();
            let options = labels.clone();
            range = range.child(small(k, label)).child(
                Select::new(if side == 0 { "sequence-start" } else { "sequence-end" }, &choices)
                    .label(label).appearance(SelectAppearance::Field).width(210.0)
                    .current(choices.get(s.set.range[side]).copied())
                    .open(s.set.range_menu == Some(side))
                    .on_toggle(move |s: &mut State| s.set.range_menu = (s.set.range_menu != Some(side)).then_some(side))
                    .on_close(|s: &mut State| s.set.range_menu = None)
                    .on_choose(move |s: &mut State, value, _| {
                        s.set.range_menu = None;
                        if let Some(i) = options.iter().position(|label| label == value) {
                            s.set.range[side] = i;
                        }
                    }).build(k, layer));
        }
        form = form.child(range);
    }
    let [start, end] = s.set.range;
    let valid = index.is_some() || (start < end && end < draft.track_ids.len());
    let mut buttons = row().gap(8.0).justify_end().center_y();
    if !valid {
        buttons = buttons.child(small(k, "Choose at least two tracks in order."));
    }
    if let Some(i) = index {
        buttons = buttons.child(action(k, "Remove sequence", "sequence-remove", ready, move |s| {
            s.set.overlay = None;
            edit(s, |d| { d.sequences.remove(i); });
        }));
    }
    form.child(TextInput::new(&s.set.sequence_name).label("Sequence name").placeholder("Sequence name")
        .width(None).read_only(!ready).on_edit(|s: &mut State| &mut s.set.sequence_name).build(k).key("sequence-name"))
        .child(TextArea::new(&s.set.field).label("Sequence notes").placeholder("Sequence notes")
            .width(None).rows(2).read_only(!ready).on_edit(|s: &mut State| &mut s.set.field).build(k).key("sequence-notes"))
        .child(buttons.child(action(k, "Save sequence", "sequence-save", ready && valid && !s.set.sequence_name.text.trim().is_empty(), move |s| {
            let name = s.set.sequence_name.text.trim().to_owned();
            let notes = s.set.field.text.trim().to_owned();
            s.set.overlay = None;
            edit(s, |draft| {
                if let Some(i) = index {
                    draft.sequences[i].name = name;
                    draft.sequences[i].notes = notes;
                } else {
                    draft.sequences.push(Sequence { track_ids: draft.track_ids[start..=end].to_vec(), name, notes });
                }
            });
        })))
}

fn metadata(s: &State, draft: &Draft, timeline: &Timeline) -> String {
    let n = draft.track_ids.len();
    if n == 0 {
        return "No tracks yet".into();
    }
    let mut info = format!("{n} {}", if n == 1 { "track" } else { "tracks" });
    if timeline.duration > 0.0 && timeline.clips.len() == n {
        info.push_str(&format!(" · {} mix", clock(timeline.duration)));
    }
    let bpms = draft
        .track_ids
        .iter()
        .filter_map(|&id| bpm(s, id))
        .collect::<Vec<_>>();
    if let Some(lo) = bpms.iter().copied().reduce(f64::min) {
        let hi = bpms.iter().copied().reduce(f64::max).unwrap_or(lo);
        if lo.round() == hi.round() {
            info.push_str(&format!(" · {lo:.0} BPM"));
        } else {
            info.push_str(&format!(" · {lo:.0}–{hi:.0} BPM"));
        }
    }
    info
}

struct OrderedTrack(Id);

fn row_key(id: Id) -> String {
    format!("set-track-{id}")
}

fn open_track(s: &mut State, id: Id) {
    s.set.field = TextEdit::new(
        s.set
            .draft
            .as_ref()
            .and_then(|draft| draft.track_notes.get(&id))
            .map_or("", String::as_str),
    );
    s.set.overlay = Some(Overlay::Track(id));
}

fn track_row(s: &State, k: &Kit, draft: &Draft, index: usize, id: Id) -> El {
    let entry = track(s, id);
    let current = s.player.id == Some(id);
    let mut labels = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(title(entry))
                .font(TextStyle::new(15.0, 600.0).lh(19.5))
                .color(if current {
                    ACCENT
                } else if entry.is_none() {
                    SECONDARY
                } else {
                    INK
                })
                .truncate(),
        )
        .child(match entry {
            None => row().child(chip("File missing", Tone::Danger)),
            Some(track) if track.pending_delete => {
                row().child(chip("Marked for deletion", Tone::Danger))
            }
            Some(track) => small(k, track.artist.as_deref().unwrap_or("Unknown artist"))
                .font(TextStyle::new(13.0, 400.0).lh(17.55))
                .truncate(),
        });
    if let Some(note) = draft
        .track_notes
        .get(&id)
        .and_then(|note| note.lines().find(|line| !line.trim().is_empty()))
    {
        labels = labels.child(small(k, note).truncate());
    }
    row()
        .key(row_key(id))
        .h(72.0)
        .center_y()
        .gap(12.0)
        .pl(4.0)
        .pr(8.0)
        .radius(12.0)
        .hover(RAISED)
        .hover_group()
        .focus_fill(RAISED)
        .focus_border(ACCENT.alpha(0.6))
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .label(format!("{}. {}", index + 1, title(entry)))
        .on_press_tx(move |_: &mut State, tx| tx.focus(row_key(id), false))
        .on_double_press(move |s: &mut State| {
            if track(s, id).is_some() {
                s.player.play_or_toggle(id, s.backend.as_deref());
            }
        })
        .on_secondary_press(move |s: &mut State, _, _| open_track(s, id))
        .on_key(move |s: &mut State, event, tx| {
            let step = match &event.key {
                Key::Up => -1,
                Key::Down => 1,
                Key::Command('z') if !event.mods.shift => {
                    undo(s);
                    return true;
                }
                Key::Text(key)
                    if key == " " && !event.mods.alt && !event.mods.ctrl && !event.mods.cmd =>
                {
                    if track(s, id).is_some() {
                        s.player.play_or_toggle(id, s.backend.as_deref());
                    }
                    return true;
                }
                _ => return false,
            };
            if let Some(next) = index
                .checked_add_signed(step)
                .and_then(|to| s.set.draft.as_ref()?.track_ids.get(to).map(|id| (to, *id)))
            {
                if event.mods.alt {
                    move_track(s, id, next.0);
                } else {
                    tx.focus(row_key(next.1), true);
                    tx.scroll_into_view(row_key(next.1));
                }
            }
            true
        })
        .on_payload_drop_as(move |s: &mut State, source: &OrderedTrack, point, _| {
            let Some(draft) = &s.set.draft else { return };
            let Some(from) = draft.track_ids.iter().position(|&id| id == source.0) else {
                return;
            };
            let target = index + usize::from(point.y >= point.h / 2.0);
            move_track(s, source.0, target - usize::from(from < target));
        })
        .child(
            el().size(16.0, 40.0)
                .center()
                .drag_payload(OrderedTrack(id))
                .drag_preview_label(title(entry))
                .child(icon("drag", 16.0, MUTED).group_opacity(0.0, 1.0)),
        )
        .child(
            small(k, (index + 1).to_string())
                .font(TextStyle::new(13.0, 400.0).features("'tnum' 1"))
                .align(Align::End)
                .w(24.0),
        )
        .child(match entry {
            Some(entry) => preview(s, id, 52.0, "order", entry.name()),
            None => el()
                .size(52.0, 52.0)
                .radius(6.0)
                .fill(CONTROL)
                .border(1.0, LINE),
        })
        .child(labels)
        .child(el().w(84.0).center().child(energy_meter(
            s.facts.get(&id).and_then(|f| f.energy_1_10),
            true,
        )))
        .child(el().w(44.0).center().child(key_badge(
            s.facts.get(&id).and_then(|f| f.key.as_deref()),
            false,
        )))
        .child(
            text(format_bpm(bpm(s, id)))
                .font(TextStyle::new(14.0, 400.0).features("'tnum' 1"))
                .color(SECONDARY)
                .align(Align::End)
                .w(48.0),
        )
        .child(
            small(
                k,
                entry
                    .and_then(|track| track.duration)
                    .filter(|&duration| duration > 0.0)
                    .map_or_else(|| "—".into(), player::time),
            )
            .font(TextStyle::new(13.0, 400.0).features("'tnum' 1"))
            .align(Align::End)
            .w(48.0),
        )
        .child(
            Button::new(format!("Note and options for {}", title(entry)))
                .variant(ButtonVariant::Ghost)
                .label_with(|font, _| row().center_y().gap(6.0).child(icon("notes", 15.0, SECONDARY)).child(text("Note").font(font).color(SECONDARY)))
                .on_press(move |s: &mut State| open_track(s, id))
                .build(k)
                .key(format!("set-more-{id}"))
                .size(68.0, 34.0)
                .px(0.0),
        )
}

fn connector(s: &State, k: &Kit, draft: &Draft, from: Id, to: Id, handoff: Option<&studio::model::Transition>) -> El {
    let prep = draft.transitions.get(&format!("{from}:{to}"));
    let from_key = key(s, from);
    let to_key = key(s, to);
    let mut line = row()
        .key(format!("set-transition-{from}-{to}"))
        .ml(68.0)
        .h(40.0)
        .gap(12.0)
        .pr(8.0)
        .center_y()
        .radius(8.0)
        .hover(RAISED)
        .hover_group()
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .label(format!(
            "Transition from {} into {}",
            title(track(s, from)),
            title(track(s, to))
        ))
        .on_press(move |s: &mut State| open_transition(s, from, to))
        .child(el().w(52.0).center().child(icon("transition", 16.0, MUTED)));
    let (compat_label, compat_tone) = compat(from_key, to_key);
    let key_shift = from_key
        .zip(to_key)
        .and_then(|(a, b)| backend::analysis::camelot_key_shift(&a.label(), &b.label()));
    let key_chip = match (compat_tone, key_shift) {
        (Tone::Danger, Some(shift @ (1 | -1 | 2 | -2))) => {
            chip(&format!("Key Match ({shift:+} st)"), Tone::Info)
        }
        _ => chip(compat_label, compat_tone),
    };
    line = line.child(key_chip);
    if let Some(tempo) = tempo(bpm(s, from), bpm(s, to)) {
        line = line.child(tempo);
    }
    if let (Some(e1), Some(e2)) = (
        s.facts.get(&from).and_then(|f| f.energy_1_10),
        s.facts.get(&to).and_then(|f| f.energy_1_10),
    ) {
        let delta = e2 - e1;
        let e_col = if delta >= 1.2 {
            energy_color(9.0)
        } else if delta <= -1.2 {
            energy_color(2.5)
        } else {
            SECONDARY
        };
        line = line.child(
            text(format!("{delta:+.1} E"))
                .font(TextStyle::new(12.0, 600.0).features("'tnum' 1"))
                .color(e_col),
        );
    }
    if let (Some(v1), Some(v2)) = (
        s.facts.get(&from).and_then(|f| f.vocal_pct),
        s.facts.get(&to).and_then(|f| f.vocal_pct),
    ) && v1 >= 45.0
        && v2 >= 45.0
    {
        line = line.child(chip("Vocal overlap", Tone::Warn));
    }
    if let Some(plan) = handoff.map(|tr| &tr.prep).or(prep) {
        let bars = plan.bars();
        let label = plan.preset.unwrap_or(Preset::Crossfade).label();
        let start = handoff.map_or_else(String::new, |tr| format!("{}   ", clock(tr.start)));
        line = line.child(small(k, format!("{start}{label} · {bars} {}", if bars == 1 { "bar" } else { "bars" })).truncate());
    }
    let rehearsal = prep.map_or(Rehearsal::NotTried, Transition::rehearsal);
    let mark = match rehearsal {
        Rehearsal::NotTried => el(),
        Rehearsal::NeedsWork => el().size(8.0, 8.0).radius(4.0).fill(WARN),
        Rehearsal::Works => icon("check", 14.0, oklch(0.8, 0.16, 150.0)),
    };
    line = line.child(
        el().size(16.0, 16.0)
            .center()
            .child(mark)
            .label(rehearsal.label())
            .help(rehearsal.label()),
    );
    if let Some(note) = prep.map(|p| p.notes.trim()).filter(|note| !note.is_empty()) {
        line = line.child(
            small(k, note).truncate()
                .help(note)
                .label(format!("Note: {note}")),
        );
    }
    line.child(el().grow(1.0))
        .child(icon("chevronRight", 16.0, SECONDARY))
}

fn field(s: &State, k: &Kit, id: &'static str, label: &'static str) -> El {
    TextInput::new(&s.set.field)
        .label(label)
        .placeholder(label)
        .width(None)
        .read_only(s.set.busy)
        .on_edit(|s: &mut State| &mut s.set.field)
        .build(k)
        .key(id)
}

fn overlay(s: &State, k: &Kit, draft: &Draft, dialog: Overlay, layer: &mut Vec<El>) -> El {
    let ready = !s.set.busy && !s.set.save_failed;
    let (label, content) = match dialog {
        Overlay::Tracks => {
            let query = s.set.field.text.trim().to_lowercase();
            let mut results = col().gap(4.0);
            for entry in s
                .data
                .iter()
                .flat_map(|data| &data.tracks)
                .filter(|entry| !entry.pending_delete && !draft.track_ids.contains(&entry.id))
                .filter(|entry| {
                    query.is_empty()
                        || entry.name().to_lowercase().contains(&query)
                        || entry
                            .artist
                            .as_ref()
                            .is_some_and(|artist| artist.to_lowercase().contains(&query))
                })
                .take(60)
            {
                let id = entry.id;
                results = results.child(
                    row()
                        .center_y()
                        .gap(8.0)
                        .child(
                            text(entry.name())
                                .color(INK)
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate(),
                        )
                        .child(action(
                            k,
                            "Add",
                            format!("set-add-library-{id}"),
                            ready,
                            move |s| add_track(s, id),
                        )),
                );
            }
            (
                "Browse library",
                col()
                    .gap(8.0)
                    .child(field(s, k, "set-search-tracks", "Search title or artist"))
                    .child(col().h(188.0).scroll(ScrollSpec::default()).child(results)),
            )
        }
        Overlay::Sequence(index) => ("Sequence", sequence_editor(s, k, draft, index, layer)),
        Overlay::Track(id) => {
            let index = draft.track_ids.iter().position(|&track| track == id);
            (
                title(track(s, id)),
                col()
                    .gap(8.0)
                    .child(
                        row()
                            .center_y()
                            .gap(8.0)
                            .child(field(s, k, "set-track-note", "Track note").grow(1.0))
                            .child(action(
                                k,
                                "Save note",
                                "set-save-track-note",
                                ready,
                                move |s| {
                                    let note = s.set.field.text.trim().to_owned();
                                    s.set.overlay = None;
                                    edit(s, |draft| {
                                        if note.is_empty() {
                                            draft.track_notes.remove(&id);
                                        } else {
                                            draft.track_notes.insert(id, note);
                                        }
                                    });
                                },
                            )),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .child(action(
                                k,
                                "Suggest after",
                                "set-suggest-after",
                                ready && track(s, id).is_some(),
                                move |s| {
                                    edit(s, |draft| {
                                        draft.seed_track_id =
                                            (draft.track_ids.last() != Some(&id)).then_some(id)
                                    });
                                },
                            ))
                            .child(action(
                                k,
                                "Move up",
                                "set-move-up",
                                ready && index.is_some_and(|i| i > 0),
                                move |s| {
                                    if let Some(to) = index.and_then(|i| i.checked_sub(1)) {
                                        move_track(s, id, to);
                                    }
                                },
                            ))
                            .child(action(
                                k,
                                "Move down",
                                "set-move-down",
                                ready && index.is_some_and(|i| i + 1 < draft.track_ids.len()),
                                move |s| {
                                    if let Some(from) = index {
                                        move_track(s, id, from + 1);
                                    }
                                },
                            ))
                            .child(action(
                                k,
                                "Remove",
                                "set-remove-track",
                                ready && index.is_some(),
                                move |s| {
                                    s.set.overlay = None;
                                    edit(s, |draft| draft.track_ids.retain(|&track| track != id));
                                },
                            )),
                    ),
            )
        }
        Overlay::Transition(from, to) => ("Transition", transition_editor(s, k, draft, from, to)),
        Overlay::Export(kind) => {
            let playlist = !s.set.gap_list.iter().any(|gap| gap.kind == GapKind::File)
                && draft
                    .track_ids
                    .iter()
                    .all(|&id| track(s, id).is_some_and(|t| !t.pending_delete));
            (
                "Export",
                col()
                    .gap(8.0)
                    .child(
                        row()
                            .gap(8.0)
                            .child(action(
                                k,
                                Export::RunSheet.label(),
                                "set-run-sheet",
                                ready,
                                |s| start_export(s, Export::RunSheet),
                            ))
                            .child(action(
                                k,
                                Export::Playlist.label(),
                                "set-m3u8",
                                ready && playlist,
                                |s| start_export(s, Export::Playlist),
                            )),
                    )
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(field(s, k, "set-export-path", "Save as").grow(1.0))
                            .child({
                                let enabled = can_switch(s) && (kind != Export::Playlist || playlist);
                                let filename = match kind {
                                    Export::RunSheet => format!("{}.html", draft.name.trim().replace(['/', '\\', ':'], "-")),
                                    Export::Playlist => format!("{}.m3u8", draft.name.trim().replace(['/', '\\', ':'], "-")),
                                };
                                Button::new("Choose file…")
                                    .variant(ButtonVariant::Outline)
                                    .disabled(!enabled)
                                    .on_press_tx(move |_: &mut State, tx| {
                                        let options = rune::FileDialogOptions {
                                            title: kind.label().into(),
                                            file_name: Some(filename.clone()),
                                            ..rune::FileDialogOptions::default()
                                        };
                                        let options = match kind {
                                            Export::RunSheet => options.filter("HTML", &["html"]),
                                            Export::Playlist => options.filter("M3U8 playlist", &["m3u8"]),
                                        };
                                        tx.save_file(options, move |s: &mut State, answer, _| match answer {
                                            Ok(Some(path)) => export_to_path(s, kind, path),
                                            Ok(None) => (),
                                            Err(error) => s.notice = Some(error.to_string()),
                                        });
                                    })
                                    .build(k)
                                    .key("set-export-dialog")
                            })
                            .child(action(
                                k,
                                "Save file",
                                "set-export-save",
                                can_switch(s) && (kind != Export::Playlist || playlist),
                                move |s| export(s, kind),
                            )),
                    ),
            )
        }
    };
    col()
        .key("set-details")
        .mx(28.0)
        .mb(12.0)
        .px(12.0)
        .py(12.0)
        .gap(8.0)
        .radius(10.0)
        .fill(RAISED)
        .child(
            row()
                .center_y()
                .gap(8.0)
                .child(
                    text(label)
                        .font(k.ty.ui_medium)
                        .color(INK)
                        .grow(1.0)
                        .truncate(),
                )
                .child(action(k, "Close", "set-close-details", true, |s| {
                    s.set.overlay = None
                })),
        )
        .child(content)
}

fn transition_editor(s: &State, k: &Kit, draft: &Draft, from: Id, to: Id) -> El {
    let transition = draft.transitions.get(&format!("{from}:{to}"));
    let rehearsal = transition.map_or(Rehearsal::NotTried, Transition::rehearsal);
    let ready = !s.set.busy && !s.set.save_failed;
    let mut marks = row().gap(8.0);
    for state in Rehearsal::ALL {
        let item = action(
            k,
            state.label(),
            format!("set-rehearsal-{}", state.label()),
            ready,
            move |s| {
                change_transition(s, from, to, |transition| {
                    transition.rehearsal = Some(state);
                    transition.practiced = state == Rehearsal::Works;
                });
            },
        );
        marks = marks.child(if state == rehearsal {
            item.border(1.0, MUTED)
                .label(format!("{} (selected)", state.label()))
        } else {
            item
        });
    }

    let point_text = |point: &MixPoint| {
        let seconds = point.time as u64;
        format!("{}:{:02}  {}", seconds / 60, seconds % 60, point.label)
    };
    let mut editor = col()
        .gap(8.0)
        .child(
            small(
                k,
                format!("{} → {}", title(track(s, from)), title(track(s, to))),
            )
            .truncate(),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(
                    TextArea::new(&s.set.field)
                        .label("Transition notes")
                        .placeholder("Transition notes")
                        .width(None)
                        .rows(2)
                        .read_only(!ready)
                        .on_edit(|s: &mut State| &mut s.set.field)
                        .build(k)
                        .key("set-transition-note")
                        .grow(1.0),
                )
                .child(action(
                    k,
                    "Save note",
                    "set-save-transition-note",
                    ready,
                    move |s| {
                        change_transition(s, from, to, |_| {});
                    },
                )),
        )
        .child(
            row()
                .gap(8.0)
                .center_y()
                .child(marks.grow(1.0))
                .child(action(
                    k,
                    "Open in Studio",
                    "set-transition-studio",
                    true,
                    move |s| crate::views::studio::open_transition(s, format!("{from}:{to}")),
                )),
        );

    for (index, label) in ["Mix out", "Mix in"].into_iter().enumerate() {
        let saved = transition.and_then(|transition| {
            if index == 0 {
                transition.mix_out.as_ref()
            } else {
                transition.mix_in.as_ref()
            }
        });
        let summary = saved.map_or_else(
            || label.to_owned(),
            |point| format!("{label} · {}", point_text(point)),
        );
        let mut choices = row()
            .gap(8.0)
            .center_y()
            .child(small(k, summary).w(160.0).truncate());
        match &s.set.mix_choices[index] {
            None => choices = choices.child(small(k, "Loading mix points…")),
            Some(points) if points.is_empty() => {
                choices = choices.child(small(k, "No saved markers"))
            }
            Some(points) => {
                for (option, point) in points.iter().enumerate() {
                    let choice = point.clone();
                    choices = choices.child(action(
                        k,
                        point_text(point),
                        format!("set-mix-{index}-{option}"),
                        ready,
                        move |s| {
                            change_transition(s, from, to, |transition| {
                                if index == 0 {
                                    transition.mix_out = Some(choice.clone());
                                } else {
                                    transition.mix_in = Some(choice.clone());
                                }
                            });
                        },
                    ));
                }
            }
        }
        if saved.is_some() {
            choices = choices.child(action(
                k,
                "Clear",
                format!("set-mix-clear-{index}"),
                ready,
                move |s| {
                    change_transition(s, from, to, |transition| {
                        if index == 0 {
                            transition.mix_out = None;
                        } else {
                            transition.mix_in = None;
                        }
                    });
                },
            ));
        }
        editor = editor.child(choices);
    }
    editor
}

pub(super) fn start_export(s: &mut State, kind: Export) {
    let dir = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads");
    let dir = if dir.is_dir() { dir } else { PathBuf::new() };
    s.set.field = TextEdit::new(
        dir.join(format!("dj-set.{}", kind.extension()))
            .to_string_lossy(),
    );
    s.set.overlay = Some(Overlay::Export(kind));
}

fn panel(s: &State, k: &Kit, draft: &Draft, scrollbar: ScrollBarStyle) -> El {
    let ready = !s.set.busy && !s.set.save_failed;
    let dirty = s.set.notes.text != draft.notes;
    let mut content = col().pl(20.0).pr(32.0).pt(24.0).pb(40.0).gap(32.0);
    if let Some(seed) = draft.seed() {
        content = content.child(suggestions(s, k, draft, seed));
    }
    let mut notes = col().gap(12.0).child(heading("Set notes")).child(
        TextArea::new(&s.set.notes)
            .label("Set notes")
            .placeholder("Opening idea, backup plan…")
            .width(None)
            .rows(5)
            .read_only(!ready)
            .on_edit(|s: &mut State| &mut s.set.notes)
            .build(k)
            .h(120.0)
            .radius(8.0)
            .fill(RAISED)
            .border(1.0, LINE)
            .key("set-notes"),
    );
    if dirty {
        notes = notes.child(action(k, "Save notes", "set-save-notes", ready, |s| {
            let notes = s.set.notes.text.clone();
            edit(s, |draft| draft.notes = notes);
        }));
    }
    content = content.child(notes);
    if !s.set.gap_list.is_empty() {
        let mut checks = col().gap(4.0).child(
            row()
                .center_y()
                .gap(8.0)
                .child(heading("Before you play").grow(1.0))
                .child(
                    Button::new("Check again")
                        .variant(ButtonVariant::Ghost)
                        .label_with(|_, ink| icon("sync", 16.0, ink))
                        .disabled(s.set.busy)
                        .on_press(|s: &mut State| refresh_checks(s, true))
                        .build(k)
                        .size(28.0, 28.0)
                        .px(0.0)
                        .key("set-refresh-gaps"),
                ),
        );
        for gap in &s.set.gap_list {
            let id = gap.track_id;
            let issue = if gap.kind == GapKind::File {
                "File missing".to_owned()
            } else {
                gap.missing.join(" · ")
            };
            let title = track(s, id).map_or(gap.title.as_str(), Track::name);
            let ink = if gap.kind == GapKind::File {
                oklch(0.78, 0.15, 10.0)
            } else {
                WARN
            };
            checks = checks.child(
                row()
                    .h(36.0)
                    .px(8.0)
                    .gap(10.0)
                    .center_y()
                    .radius(8.0)
                    .hover(RAISED)
                    .focusable(true)
                    .focus_ring(2.0, -2.0, ACCENT)
                    .role("button")
                    .label(format!("{title}: {issue}"))
                    .child(el().size(7.0, 7.0).radius(4.0).fill(ink))
                    .child(
                        small(k, title)
                            .color(SECONDARY)
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(small(k, issue))
                    .on_press_tx(move |_: &mut State, tx| {
                        tx.focus(row_key(id), true);
                        tx.scroll_into_view(row_key(id));
                    })
                    .key(format!("set-gap-{id}")),
            );
        }
        content = content.child(checks);
    }
    row()
        .w(380.0)
        .min_h(0.0)
        .fill(SURFACE.alpha(0.54))
        .border_sides([0.0, 0.0, 0.0, 1.0], LINE)
        .border_layout()
        .child(
            col()
                .key("set-panel")
                .min_w(0.0)
                .min_h(0.0)
                .grow(1.0)
                .scroll(ScrollSpec::default())
                .child(content)
                .scroll_bar_styled(scrollbar),
        )
}

fn suggestions(s: &State, k: &Kit, draft: &Draft, seed: Id) -> El {
    let mut panel = col().gap(12.0)
        .child(heading("Next track"))
        .child(row().center_y().gap(10.0)
            .child(cover(s, seed, 36.0))
            .child(col().grow(1.0).min_w(0.0).gap(2.0)
                .child(small(k, "Mixing out of"))
                .child(text(title(track(s, seed))).font(TextStyle::new(14.0, 650.0)).color(INK).truncate())));
    let mut filters = row().gap(2.0).padding(3.0).radius(8.0).fill(RAISED);
    for (priority, label, key) in [
        (Priority::Balanced, "Balanced", "set-priority-balanced"),
        (Priority::Tempo, "Closer tempo", "set-priority-tempo"),
        (Priority::Key, "Closer key", "set-priority-key"),
    ] {
        let selected = priority == s.set.priority;
        let item = Button::new(label)
            .variant(ButtonVariant::Ghost)
            .pressed(selected)
            .label_with(move |_, _| {
                text(label)
                    .font(TextStyle::new(13.0, 550.0))
                    .color(if selected { INK } else { SECONDARY })
            })
            .on_press(move |s: &mut State| {
                s.set.priority = priority;
                refresh_suggestions(s);
            })
            .build(k)
            .key(key)
            .h(30.0)
            .px(0.0)
            .grow(1.0)
            .radius(6.0);
        filters = filters.child(if selected {
            item.fill(crate::CONTROL)
                .border(1.0, LINE_STRONG)
        } else {
            item
        });
    }
    let half_double = s.set.half_double;
    let toggle = row()
        .key("set-half-double")
        .h(28.0)
        .gap(10.0)
        .center_y()
        .focusable(true)
        .focus_ring(2.0, -2.0, ACCENT)
        .role("switch")
        .label("Half/double tempo")
        .checked(half_double)
        .on_press(|s: &mut State| {
            s.set.half_double = !s.set.half_double;
            refresh_suggestions(s);
        })
        .child(
            row()
                .size(30.0, 18.0)
                .px(3.0)
                .center_y()
                .radius(9.0)
                .fill(if half_double {
                    ACCENT.alpha(0.16)
                } else {
                    oklch(0.415, 0.004, 100.0)
                })
                .border(if half_double { 1.0 } else { 0.0 }, ACCENT.alpha(0.6))
                .child(
                    el().size(12.0, 12.0)
                        .radius(6.0)
                        .ml(if half_double { 12.0 } else { 0.0 })
                        .fill(if half_double { ACCENT } else { SECONDARY }),
                ),
        )
        .child(small(k, "Half/double tempo").color(SECONDARY));
    panel = panel.child(col().gap(10.0).child(filters).child(row().child(toggle)));

    let mut picks = col().gap(2.0).mx(-8.0);
    if s.set.suggestions_loading {
        panel = panel.child(small(k, "Loading suggestions…"));
    } else if s.set.candidates.is_empty() {
        panel = panel.child(small(
            k,
            if track(s, seed).is_some() {
                "No close matches"
            } else {
                "File missing"
            },
        ));
    } else {
        for candidate in &s.set.candidates {
            let id = candidate.track_id;
            let entry = track(s, id);
            picks = picks.child(pick(
                s,
                k,
                draft,
                seed,
                Pick {
                    id,
                    title: entry.map_or(&candidate.title, Track::name),
                    artist: entry
                        .and_then(|entry| entry.artist.as_deref())
                        .or(candidate.artist.as_deref()),
                    bpm: candidate.bpm,
                    key: keys::parse(candidate.key.as_deref()),
                },
            ));
        }
    }
    if !s.set.candidates.is_empty() && !s.set.suggestions_loading {
        panel = panel.child(picks);
    }
    panel
}

struct Pick<'a> {
    id: Id,
    title: &'a str,
    artist: Option<&'a str>,
    bpm: Option<f64>,
    key: Option<keys::Camelot>,
}

fn pick(s: &State, k: &Kit, draft: &Draft, seed: Id, pick: Pick<'_>) -> El {
    let id = pick.id;
    let info = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(1.0)
        .child(
            text(pick.title)
                .font(TextStyle::new(14.0, 600.0).lh(18.2))
                .color(if s.player.id == Some(id) { ACCENT } else { INK })
                .truncate(),
        )
        .child(
            small(k, pick.artist.unwrap_or("Unknown artist"))
                .font(TextStyle::new(13.0, 400.0).lh(17.55))
                .truncate(),
        );
    let added = draft.track_ids.contains(&id);
    let enabled = !added && !s.set.busy && !s.set.save_failed;
    let ink = if added {
        oklch(0.80, 0.16, 150.0)
    } else {
        SECONDARY
    };
    row()
        .key(format!("set-candidate-{id}"))
        .padding(8.0)
        .gap(10.0)
        .center_y()
        .radius(8.0)
        .hover(RAISED)
        .child(preview(s, id, 40.0, "pick", pick.title))
        .child(info)
        .children(
            s.facts
                .get(&id)
                .and_then(|f| f.energy_1_10)
                .map(|e| {
                    text(format!("E{e:.1}"))
                        .font(TextStyle::new(11.5, 650.0).features("'tnum' 1"))
                        .color(energy_color(e))
                }),
        )
        .child(key_badge(
            pick.key.map(keys::Camelot::label).as_deref(),
            true,
        ).help(compat(key(s, seed), pick.key).0))
        .child(
            small(k, format_bpm(pick.bpm))
                .font(TextStyle::new(13.0, 400.0).features("'tnum' 1"))
                .color(SECONDARY)
                .align(Align::End)
                .w(30.0),
        )
        .child(
            Button::new(format!(
                "{} {}",
                if added { "In set" } else { "Add" },
                pick.title
            ))
            .variant(ButtonVariant::Ghost)
            .label_with(move |_, _| icon(if added { "check" } else { "plus" }, 16.0, ink))
            .on_press(move |s: &mut State| insert_track(s, id, true))
            .disabled(!enabled)
            .build(k)
            .key(format!("set-add-pick-{id}"))
            .size(32.0, 32.0)
            .px(0.0)
            .radius(8.0)
            .border(if enabled { 1.0 } else { 0.0 }, LINE_STRONG),
        )
}
