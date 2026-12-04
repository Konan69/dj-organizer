use rune::{El, col, row, text};
use rune_kit::Kit;

use crate::{INK, SURFACE, State, button};

#[derive(Clone, Copy)]
pub(crate) enum Tool {
    Staging,
    Upstream,
    Stores,
    Changes,
    Duplicates,
    Ops,
}

impl Tool {
    fn label(self) -> &'static str {
        match self {
            Self::Staging => "Pull new music",
            Self::Upstream => "Compare with YouTube Music",
            Self::Stores => "Compare rekordbox and disk",
            Self::Changes => "Changes to apply",
            Self::Duplicates => "Duplicates",
            Self::Ops => "Change log",
        }
    }
}

pub(crate) fn menu(s: &State, k: &Kit) -> El {
    let mut menu = row().fill(SURFACE).padding(8.0).gap(6.0);
    for tool in [
        Tool::Staging,
        Tool::Upstream,
        Tool::Stores,
        Tool::Changes,
        Tool::Duplicates,
        Tool::Ops,
    ] {
        let n = s.data.as_ref().map_or(0, |d| d.counts.duplicates);
        let label = if matches!(tool, Tool::Duplicates) && n > 0 {
            format!("Duplicates ({n})")
        } else {
            tool.label().into()
        };
        menu = menu.child(button(label, tool.label(), k, move |s| {
            s.menu = false;
            s.modal = Some(tool);
        }));
    }
    menu
}

pub(crate) fn view(_s: &State, tool: Tool, k: &Kit) -> El {
    col()
        .center()
        .gap(12.0)
        .child(
            text(tool.label())
                .font(rune::TextStyle::new(24.0, 650.0))
                .color(INK),
        )
        .child(button("Close", "close-tool", k, |s| s.modal = None))
}

/// This view's own state. The view's owner adds fields here; `State.tools` holds it.
#[derive(Default)]
pub(crate) struct ToolsState {}

/// Called when a tool modal opens. Start loads here with `s.request(...)`.
pub(crate) fn on_open(_s: &mut State, _tool: Tool) {}
