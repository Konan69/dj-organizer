use backend::Id;
use rune::{Color, El, TextStyle, col, el, row, text};
use rune_kit::Kit;

use crate::views::{learn, set};
use crate::{State, Tab, agent, clickable, kit, switch_tab};

use super::controls::press;
use super::engine;
use super::layout::{JogStyle, LibMode, MsgTone, PopoverKind};
use super::theme::{
    accent, btn, ctl, ctl_h, cue_amber, display_section_name, format_mmss, icon_btn, ink, line,
    mut_fg, play_green, rec_red, sec, seg_btn, seg_track, surface,
};

fn tabs(s: &State) -> El {
    let mut tabs = row().gap(2.0);
    for (tab, title) in [
        (Tab::Library, "Library"),
        (Tab::Set, "Set"),
        (Tab::Studio, "Studio"),
        (super::deck_tab(s), "Decks"),
        (Tab::Learn, "Learn"),
    ] {
        let active = s.tab == tab;
        let label = text(title)
            .font(TextStyle::new(14.0, if active { 650.0 } else { 550.0 }))
            .color(if active { ink() } else { sec() });
        tabs = tabs.child(clickable(
            col()
                .focus_ring(2.0, -2.0, ink())
                .child(row().h(53.0).px(9.0).center().child(label))
                .child(
                    el().h(3.0)
                        .mx(8.0)
                        .radius(3.0)
                        .fill(if active { accent() } else { Color::TRANSPARENT }),
                ),
            title,
            format!("tab-{title}"),
            move |s| switch_tab(s, tab),
        ));
    }
    tabs
}

fn transition_detail(s: &State, next: Id, current: Option<Id>) -> Option<String> {
    let planned = current.and_then(|id| {
        set::draft(s)?
            .transitions
            .get(&format!("{id}:{next}"))
    });
    let analysis = |id: Id| s.practise.deck_analyses.get(&id);
    let section = |id: Id, time: f64| {
        analysis(id)
            .and_then(|a| engine::section_at(a, time))
            .map(|(_, p)| format!("  {}", display_section_name(&p.label)))
            .unwrap_or_default()
    };
    let out = current.and_then(|id| {
        let time = planned
            .and_then(|t| t.mix_out.as_ref())
            .map(|p| p.time)
            .or_else(|| {
                let phrases = &analysis(id)?.phrases;
                Some(phrases.get(phrases.len().saturating_sub(2))?.start)
            })?;
        Some(format!("Out {}{}", format_mmss(time), section(id, time)))
    });
    let into = planned
        .and_then(|t| t.mix_in.as_ref())
        .map(|p| p.time)
        .or_else(|| Some(analysis(next)?.phrases.first()?.start))
        .map(|time| format!("In {}{}", format_mmss(time), section(next, time)));
    let parts: Vec<String> = [out, into].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join("    /    "))
}

fn status(s: &State) -> El {
    let line_text = |value: String, color: Color| {
        text(value.clone())
            .font(TextStyle::new(12.5, 600.0))
            .color(color)
            .help_when_truncated(value)
            .shrink()
            .truncate()
    };
    let message = &s.practise.message;
    if s.tab != Tab::Perform || !message.text.is_empty() {
        let color = match message.tone {
            MsgTone::Neutral => mut_fg(),
            MsgTone::Warn => cue_amber(),
            MsgTone::Good => play_green(),
        };
        return line_text(message.text.clone(), color);
    }
    let snap = engine::current_snapshot(s);
    let Some((next, current)) = engine::next_set_track(s, &snap) else {
        let label = set::draft(s)
            .filter(|d| !d.track_ids.is_empty())
            .map_or_else(
                || "Open format".into(),
                |d| {
                    let count = d.track_ids.len();
                    let unit = if count == 1 { "track" } else { "tracks" };
                    format!("{}  /  {count} {unit}", d.name)
                },
            );
        return line_text(label, mut_fg());
    };
    let title = engine::track_meta(s, Some(next)).0;
    let cue = col()
        .shrink()
        .h(40.0)
        .px(6.0)
        .justify_center()
        .gap(3.0)
        .radius(6.0)
        .hover_fill(ctl())
        .child(
            text(format!("Next   {title}"))
                .font(TextStyle::new(13.0, 650.0))
                .color(cue_amber())
                .truncate(),
        )
        .children(transition_detail(s, next, current).map(|detail| {
            text(detail)
                .font(TextStyle::new(12.0, 550.0))
                .color(sec())
                .truncate()
        }));
    press(cue, title, "perform-next", false, engine::jump_to_next_in_set)
}

fn left(s: &State) -> El {
    let practice = s.tab == Tab::Practise;
    let mut group = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(12.0)
        .child(kit::app_mark(22.0))
        .child(
            seg_track()
                .child(seg_btn("Practice", "mode-drill", practice, false, |s| {
                    switch_tab(s, Tab::Practise);
                }))
                .child(seg_btn("Perform", "mode-run", !practice, false, |s| {
                    switch_tab(s, Tab::Perform);
                })),
        );
    if engine::flx4_connected(s) {
        group = group.child(
            row()
                .center_y()
                .gap(6.0)
                .child(el().size(6.0, 6.0).radius(3.0).fill(play_green()))
                .child(
                    text("DDJ-FLX4")
                        .font(TextStyle::new(12.0, 700.0))
                        .color(sec()),
                ),
        );
    }
    group.child(status(s))
}

fn session_actions(s: &State) -> Vec<El> {
    if engine::recording_secs(s).is_some() {
        let flags = engine::active_flags(s);
        return vec![
            btn("Flag", "coach-flag", false, false, engine::flag_take)
                .min_w(86.0)
                .justify_center()
                .help("Flag this moment for review")
                .children((flags > 0).then(|| {
                    text(flags.to_string())
                        .font(TextStyle::new(12.5, 600.0).features("'tnum' 1"))
                        .color(cue_amber())
                })),
        ];
    }
    if learn::challenge::guided(s) {
        return vec![
            btn("Retry", "coach-rew8", false, false, engine::retry),
            btn("Free play", "end-guide", false, false, learn::challenge::end),
        ];
    }
    if s.tab == Tab::Perform {
        let label = if engine::sheet_saved_active(s) { "Saved" } else { "Run sheet" };
        return vec![
            btn(label, "perform-export", false, false, engine::export_run_sheet)
                .min_w(78.0)
                .justify_center()
                .help("Save the running order as a sheet"),
        ];
    }
    let saved = s.practise.restart.is_some();
    let prompt = if engine::latest_attempt(s).is_some() {
        "What should I change on my next take?"
    } else {
        "Help me practice this transition"
    };
    vec![
        btn("Ask agent", "coach-ask-agent", false, false, move |s| {
            agent::open_with_prompt(s, prompt);
        })
        .min_w(86.0)
        .justify_center()
        .help("Ask agent (Ctrl K)"),
        btn(
            if saved { "Reset start" } else { "Set start" },
            "coach-mark",
            false,
            false,
            engine::set_start,
        ),
        btn(
            if saved { "Retry" } else { "Back 8 bars" },
            "coach-rew8",
            false,
            false,
            engine::retry,
        ),
    ]
}

fn record_button(s: &State) -> El {
    let elapsed = engine::recording_secs(s);
    let on = elapsed.is_some();
    let label = elapsed.map_or_else(|| "Record".into(), |t| format!("Stop  {}", format_mmss(t)));
    let base = row()
        .h(32.0)
        .px(10.0)
        .center_y()
        .gap(6.0)
        .radius(6.0)
        .fill(if on { rec_red().alpha(0.2) } else { ctl() })
        .hover_fill(if on { rec_red().alpha(0.3) } else { ctl_h() })
        .child(
            el().size(9.0, 9.0)
                .radius(if on { 2.0 } else { 4.5 })
                .fill(rec_red()),
        )
        .child(
            text(label)
                .font(TextStyle::new(12.5, 600.0).features("'tnum' 1"))
                .color(if on { ink() } else { sec() }),
        );
    press(
        base,
        if on { "Stop recording" } else { "Record a take" },
        "coach-rec-take",
        false,
        engine::toggle_recording,
    )
}

fn view_group(s: &State) -> El {
    let lay = &s.practise.prefs.layout;
    let expanded = lay.lib == LibMode::Expanded;
    row()
        .gap(1.0)
        .child(
            icon_btn("waves", "Waveforms", "toggle-waves", lay.waves, expanded, |s| {
                let lay = &mut s.practise.prefs.layout;
                lay.waves = !lay.waves;
                engine::save_prefs(s);
            })
            .corners([6.0, 0.0, 0.0, 6.0]),
        )
        .child(
            icon_btn(
                "expandArrows",
                "Next sections",
                "toggle-expand",
                lay.expand_visible(),
                expanded || lay.is_vertical(),
                |s| {
                    let lay = &mut s.practise.prefs.layout;
                    lay.expand = !lay.expand;
                    engine::save_prefs(s);
                },
            )
            .radius(0.0),
        )
        .child(
            icon_btn(
                "layout",
                "Layout",
                "open-layout-menu",
                s.practise.popover == Some(PopoverKind::Layout),
                false,
                |s| engine::toggle_popover(s, PopoverKind::Layout),
            )
            .corners([0.0, 6.0, 6.0, 0.0]),
        )
}

fn right(s: &State) -> El {
    let lay = &s.practise.prefs.layout;
    let pads = lay.pads_visible(s.practise.show_controls);
    let pads_fixed = lay.jog == JogStyle::None || lay.lib == LibMode::Expanded;
    row()
        .grow(1.0)
        .center_y()
        .justify_end()
        .gap(6.0)
        .children(session_actions(s))
        .child(
            btn(
                "AV",
                "toggle-av",
                s.practise.projector.is_some(),
                false,
                engine::toggle_projector,
            )
            .help("Visuals on the second screen"),
        )
        .child(icon_btn(
            "grid",
            "Pads",
            "toggle-pads",
            pads,
            pads_fixed,
            |s| {
                s.practise.show_controls = !s.practise.show_controls;
            },
        ))
        .child(record_button(s))
        .child(view_group(s))
}

pub(super) fn view(s: &State, _k: &Kit, _layer: &mut Vec<El>) -> El {
    row()
        .w_full()
        .h(56.0)
        .pl(16.0)
        .pr(12.0)
        .gap(16.0)
        .center_y()
        .fill(surface())
        .border_sides([0.0, 0.0, 1.0, 0.0], line())
        .child(left(s))
        .child(tabs(s))
        .child(right(s))
}
