use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;

use backend::Id;
use midi::Deck;
use rune::TextEdit;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct DeckDragTrack(pub(super) Id);

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum WaveOrient {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum WavePos {
    #[default]
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum JogStyle {
    None,
    Compact,
    Cdj,
    #[default]
    Vinyl,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum LibMode {
    #[default]
    Split,
    Expanded,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum MixerMode {
    #[default]
    Eq,
    Stems,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum WaveColor {
    #[default]
    Sections,
    Bands,
    Spectrum,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum BarNums {
    #[default]
    Section,
    All,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum ChipMode {
    #[default]
    Name,
    Bars,
    Both,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum PadMode {
    #[default]
    Cue,
    Loop,
    Jump,
    Stems,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum JumpSize {
    #[default]
    Phrase,
    Beats(u8),
}

pub(super) const JUMP_SIZES: [JumpSize; 7] = [
    JumpSize::Phrase,
    JumpSize::Beats(32),
    JumpSize::Beats(16),
    JumpSize::Beats(8),
    JumpSize::Beats(4),
    JumpSize::Beats(2),
    JumpSize::Beats(1),
];

impl JumpSize {
    pub(super) fn caption(self) -> String {
        match self {
            Self::Phrase => "PHRASE".into(),
            Self::Beats(1) => "1 BEAT".into(),
            Self::Beats(n) => format!("{n} BEATS"),
        }
    }

    pub(super) fn menu_label(self) -> String {
        match self {
            Self::Phrase => "Phrase".into(),
            Self::Beats(1) => "1 beat".into(),
            Self::Beats(n) => format!("{n} beats"),
        }
    }

    pub(super) fn smaller(self) -> Self {
        let idx = JUMP_SIZES.iter().position(|&j| j == self).unwrap_or(0);
        JUMP_SIZES[(idx + 1).min(JUMP_SIZES.len() - 1)]
    }

    pub(super) fn bigger(self) -> Self {
        let idx = JUMP_SIZES.iter().position(|&j| j == self).unwrap_or(0);
        JUMP_SIZES[idx.saturating_sub(1)]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum FxMode {
    #[default]
    Filter,
    Echo,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Debug)]
#[serde(rename_all = "snake_case")]
pub(super) enum KeyFmt {
    #[default]
    Camelot,
    Musical,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum MsgTone {
    #[default]
    Neutral,
    Warn,
    Good,
}

#[derive(Clone, Default, Debug)]
pub(super) struct DecksMessage {
    pub(super) text: String,
    pub(super) tone: MsgTone,
}

#[derive(Clone, PartialEq, Debug)]
pub(super) enum PopoverKind {
    Layout,
    WaveOptions,
    Tempo(Deck),
    CueMenu(Deck),
    JumpMenu(Deck),
    FxMenu(Deck),
    VibesFilter,
    RowContext { track_id: Id, anchor_key: String },
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub(super) struct DecksLayout {
    pub(super) pos: WavePos,
    pub(super) orient: WaveOrient,
    pub(super) jog: JogStyle,
    pub(super) lib: LibMode,
    pub(super) waves: bool,
    pub(super) expand: bool,
    pub(super) mixer: MixerMode,
}

impl Default for DecksLayout {
    fn default() -> Self {
        Self {
            pos: WavePos::Top,
            orient: WaveOrient::Horizontal,
            jog: JogStyle::Vinyl,
            lib: LibMode::Split,
            waves: true,
            expand: false,
            mixer: MixerMode::Eq,
        }
    }
}

#[derive(Clone, Serialize, Deserialize, Debug)]
#[serde(default)]
pub(super) struct WaveOptions {
    pub(super) bars: f64,
    pub(super) color: WaveColor,
    pub(super) head: f32,
    pub(super) tags: bool,
    pub(super) nums: BarNums,
    pub(super) chips: ChipMode,
    pub(super) vocals: bool,
}

impl Default for WaveOptions {
    fn default() -> Self {
        Self {
            bars: 32.0,
            color: WaveColor::Sections,
            head: 0.5,
            tags: true,
            nums: BarNums::Section,
            chips: ChipMode::Name,
            vocals: false,
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct DecksPrefs {
    pub(super) layout: DecksLayout,
    pub(super) wave: WaveOptions,
    pub(super) key_fmt: KeyFmt,
}

impl DecksPrefs {
    pub(super) fn load(data_dir: &Path) -> Self {
        let path = data_dir.join("decks_layout.json");
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut prefs: Self = serde_json::from_str(&raw).unwrap_or_default();
        prefs.wave.bars = prefs.wave.bars.clamp(1.0, 64.0);
        prefs.wave.head = prefs.wave.head.clamp(0.15, 0.85);
        prefs
    }

    pub(super) fn save(&self, data_dir: &Path) {
        let path = data_dir.join("decks_layout.json");
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[derive(Clone, Debug)]
pub(super) struct DeckUiState {
    pub(super) pad_mode: PadMode,
    pub(super) jump: JumpSize,
    pub(super) cue_tag: String,
    pub(super) fx: FxMode,
    pub(super) remain: bool,
    pub(super) taps: Vec<Instant>,
    pub(super) bpm_input: TextEdit,
    pub(super) drop_hover: bool,
}

impl Default for DeckUiState {
    fn default() -> Self {
        Self {
            pad_mode: PadMode::Cue,
            jump: JumpSize::Phrase,
            cue_tag: String::new(),
            fx: FxMode::Filter,
            remain: true,
            taps: Vec::new(),
            bpm_input: TextEdit::default(),
            drop_hover: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Default, Debug)]
pub(super) enum BrowserList {
    #[default]
    Collection,
    Queue,
    YourTakes,
    Set,
    Playlist(Id),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SortCol {
    Artist,
    Title,
    Bpm,
    Key,
    Energy,
    Time,
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum SortDir {
    #[default]
    Asc,
    Desc,
}

#[derive(Clone, Default)]
pub(super) struct ModeViewState {
    pub(super) list: BrowserList,
    pub(super) query: String,
    pub(super) filter_key: bool,
    pub(super) filter_bpm: bool,
    pub(super) filter_vibes: HashSet<&'static str>,
    pub(super) sort_col: Option<SortCol>,
    pub(super) sort_dir: SortDir,
    pub(super) selected_id: Option<Id>,
}

#[derive(Default)]
pub(super) struct BrowserState {
    pub(super) list: BrowserList,
    pub(super) search: TextEdit,
    pub(super) filter_key: bool,
    pub(super) filter_bpm: bool,
    pub(super) filter_vibes: HashSet<&'static str>,
    pub(super) sort_col: Option<SortCol>,
    pub(super) sort_dir: SortDir,
    pub(super) selected_id: Option<Id>,
    pub(super) selected_row: usize,
    pub(super) mode_cache: HashMap<bool, ModeViewState>,
}

impl BrowserState {
    pub(super) fn switch_mode(&mut self, from_perform: bool, to_perform: bool, has_set: bool) {
        if from_perform == to_perform {
            return;
        }
        self.mode_cache.insert(
            from_perform,
            ModeViewState {
                list: self.list.clone(),
                query: self.search.text.clone(),
                filter_key: self.filter_key,
                filter_bpm: self.filter_bpm,
                filter_vibes: self.filter_vibes.clone(),
                sort_col: self.sort_col,
                sort_dir: self.sort_dir,
                selected_id: self.selected_id,
            },
        );
        if let Some(saved) = self.mode_cache.get(&to_perform).cloned() {
            self.list = if !to_perform && saved.list == BrowserList::Set {
                BrowserList::Collection
            } else {
                saved.list
            };
            self.search = TextEdit::new(&saved.query);
            self.filter_key = saved.filter_key;
            self.filter_bpm = saved.filter_bpm;
            self.filter_vibes = saved.filter_vibes;
            self.sort_col = saved.sort_col;
            self.sort_dir = saved.sort_dir;
            self.selected_id = saved.selected_id;
        } else {
            self.list = if to_perform && has_set {
                BrowserList::Set
            } else {
                BrowserList::Collection
            };
            self.search = TextEdit::default();
            self.filter_key = false;
            self.filter_bpm = false;
            self.filter_vibes.clear();
            self.sort_col = None;
            self.sort_dir = SortDir::Asc;
            self.selected_id = None;
        }
        self.selected_row = 0;
    }
}

pub(super) const VIBE_OPTIONS: [&str; 13] = [
    "Bright",
    "Dark",
    "Driving",
    "Chilled",
    "Hard",
    "Smooth",
    "Vocal",
    "Instr.",
    "Elec.",
    "Organic",
    "Hypnotic",
    "Percussive",
    "Melodic",
];

impl DecksLayout {
    pub(super) fn is_vertical(&self) -> bool {
        self.waves && self.orient == WaveOrient::Vertical && self.lib != LibMode::Expanded
    }

    pub(super) fn effective_pos(&self) -> WavePos {
        if !self.waves || self.is_vertical() {
            WavePos::Top
        } else {
            self.pos
        }
    }

    pub(super) fn pads_visible(&self, pads_toggled: bool) -> bool {
        self.lib != LibMode::Expanded && (self.jog == JogStyle::None || pads_toggled)
    }

    pub(super) fn expand_visible(&self) -> bool {
        self.expand && self.lib != LibMode::Expanded && !self.is_vertical()
    }

    pub(super) fn is_compact(&self, pads_toggled: bool) -> bool {
        self.pads_visible(pads_toggled)
            || (!self.is_vertical() && self.effective_pos() == WavePos::Middle)
    }

    pub(super) fn jog_diameter(&self, pads_toggled: bool) -> f32 {
        let pads = self.pads_visible(pads_toggled);
        let vert = self.is_vertical();
        let mid = !vert && self.effective_pos() == WavePos::Middle;
        let compact = self.is_compact(pads_toggled);
        if pads && mid {
            124.0
        } else if pads && self.jog == JogStyle::Cdj {
            166.0
        } else if compact || self.jog == JogStyle::Compact {
            150.0
        } else if vert {
            190.0
        } else {
            214.0
        }
    }
}
