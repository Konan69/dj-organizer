use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Deck {
    One,
    Two,
}

impl Deck {
    pub fn index(self) -> usize {
        match self {
            Self::One => 0,
            Self::Two => 1,
        }
    }

    pub fn number(self) -> u8 {
        match self {
            Self::One => 1,
            Self::Two => 2,
        }
    }

    pub fn from_number(number: u8) -> Option<Self> {
        match number {
            1 => Some(Self::One),
            2 => Some(Self::Two),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EqBand {
    Low,
    Mid,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PadMode {
    HotCue,
    BeatLoop,
    BeatJump,
    Sampler,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Flx4Event {
    PlayPause { deck: Deck, pressed: bool },
    Cue { deck: Deck, pressed: bool },
    BeatSync { deck: Deck, pressed: bool },
    HeadphoneCue { deck: Deck, pressed: bool },
    MasterCue { pressed: bool },
    LoadDeck { deck: Deck },
    BrowseEncoder { delta: i8 },
    BrowsePush { pressed: bool },
    ChannelFader { deck: Deck, value: f32 },
    Crossfader { value: f32 },
    Eq { deck: Deck, band: EqBand, value: f32 },
    Trim { deck: Deck, value: f32 },
    Cfx { deck: Deck, value: f32 },
    TempoFader { deck: Deck, value: f32 },
    JogTouch { deck: Deck, touched: bool },
    JogTurn { deck: Deck, delta: i8, touched: bool },
    Pad { deck: Deck, mode: PadMode, index: u8, pressed: bool },
    LoopIn { deck: Deck, pressed: bool },
    LoopOut { deck: Deck, pressed: bool },
    LoopToggle { deck: Deck, pressed: bool },
    LoopHalve { deck: Deck },
    LoopDouble { deck: Deck },
    BeatFxToggle { pressed: bool },
    BeatFxLevel { value: f32 },
    HeadphoneMix { value: f32 },
    HeadphoneLevel { value: f32 },
    MasterLevel { value: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Flx4Led {
    Play { deck: Deck, on: bool },
    Cue { deck: Deck, on: bool },
    BeatSync { deck: Deck, on: bool },
    HeadphoneCue { deck: Deck, on: bool },
    MasterCue { on: bool },
    LoopActive { deck: Deck, on: bool },
    BeatFx { on: bool },
    Pad { deck: Deck, mode: PadMode, index: u8, on: bool },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flx4Status {
    pub connected: bool,
    pub device_name: Option<String>,
    pub backend: String,
}

#[derive(Debug, Default)]
pub struct Flx4Parser {
    cc_msb: [[u8; 32]; 16],
    jog_touched: [bool; 2],
}

impl Flx4Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse(&mut self, _message: &[u8]) -> Option<Flx4Event> {
        let _ = (&self.cc_msb, &self.jog_touched);
        None
    }

    pub fn encode_led(_led: Flx4Led) -> [u8; 3] {
        [0x90, 0x00, 0x00]
    }
}

pub struct Flx4Bridge {
    status: Flx4Status,
    parser: Arc<Mutex<Flx4Parser>>,
    events: Arc<Mutex<VecDeque<Flx4Event>>>,
    sent_leds: Vec<Flx4Led>,
}

impl Flx4Bridge {
    pub fn new() -> Self {
        Self {
            status: Flx4Status {
                connected: false,
                device_name: None,
                backend: if cfg!(target_os = "linux") {
                    "virtual".into()
                } else {
                    "midir".into()
                },
            },
            parser: Arc::new(Mutex::new(Flx4Parser::new())),
            events: Arc::new(Mutex::new(VecDeque::new())),
            sent_leds: Vec::new(),
        }
    }

    pub fn connect_auto(&mut self) -> Result<Flx4Status> {
        Ok(self.status.clone())
    }

    pub fn status(&self) -> Flx4Status {
        self.status.clone()
    }

    pub fn poll_events(&mut self) -> Vec<Flx4Event> {
        self.events.lock().unwrap().drain(..).collect()
    }

    pub fn inject_event(&mut self, event: Flx4Event) {
        self.events.lock().unwrap().push_back(event);
    }

    pub fn inject_raw_midi(&mut self, message: &[u8]) -> Option<Flx4Event> {
        let event = self.parser.lock().unwrap().parse(message)?;
        self.events.lock().unwrap().push_back(event);
        Some(event)
    }

    pub fn send_led(&mut self, led: Flx4Led) -> bool {
        self.sent_leds.push(led);
        self.status.connected
    }

    pub fn sent_leds(&self) -> &[Flx4Led] {
        &self.sent_leds
    }
}

impl Default for Flx4Bridge {
    fn default() -> Self {
        Self::new()
    }
}
