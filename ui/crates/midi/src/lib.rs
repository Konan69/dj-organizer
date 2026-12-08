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
    cc: [[CcPair; 32]; 16],
    jog_touched: [bool; 2],
}

impl Flx4Parser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn parse(&mut self, message: &[u8]) -> Option<Flx4Event> {
        use Flx4Event::*;

        let &[status, control, value] = message else {
            return None;
        };
        if control > 0x7f || value > 0x7f {
            return None;
        }
        let channel = status & 0x0f;
        let deck = Deck::from_number(channel + 1);
        match status & 0xf0 {
            0x80 | 0x90 => {
                let pressed = status & 0xf0 == 0x90 && value != 0;
                if let Some(deck) = deck {
                    return Some(match control {
                        0x0b => PlayPause { deck, pressed },
                        0x0c => Cue { deck, pressed },
                        0x58 => BeatSync { deck, pressed },
                        0x54 => HeadphoneCue { deck, pressed },
                        0x10 => LoopIn { deck, pressed },
                        0x11 => LoopOut { deck, pressed },
                        0x14 | 0x4d => LoopToggle { deck, pressed },
                        0x12 | 0x51 if pressed => LoopHalve { deck },
                        0x13 | 0x53 if pressed => LoopDouble { deck },
                        0x36 => {
                            self.jog_touched[deck.index()] = pressed;
                            JogTouch {
                                deck,
                                touched: pressed,
                            }
                        }
                        _ => return None,
                    });
                }
                Some(match (channel, control) {
                    (4, 0x47) => BeatFxToggle { pressed },
                    (6, 0x46) if pressed => LoadDeck { deck: Deck::One },
                    (6, 0x47) if pressed => LoadDeck { deck: Deck::Two },
                    (6, 0x41) => BrowsePush { pressed },
                    (6, 0x63) => MasterCue { pressed },
                    (7 | 9, _) => {
                        let mode = match control & 0xf8 {
                            0x00 => PadMode::HotCue,
                            0x60 => PadMode::BeatLoop,
                            0x20 => PadMode::BeatJump,
                            0x30 => PadMode::Sampler,
                            _ => return None,
                        };
                        let deck = if channel == 7 { Deck::One } else { Deck::Two };
                        Pad {
                            deck,
                            mode,
                            index: control & 7,
                            pressed,
                        }
                    }
                    _ => return None,
                })
            }
            0xb0 => {
                if let Some(deck) = deck
                    && matches!(control, 0x21..=0x23)
                {
                    let delta = relative(value)?;
                    let touched = self.jog_touched[deck.index()];
                    return Some(JogTurn {
                        deck,
                        delta,
                        touched,
                    });
                }
                if channel == 6 && control == 0x40 {
                    let delta = if value < 0x40 {
                        value as i8
                    } else {
                        (i16::from(value) - 128) as i8
                    };
                    return (delta != 0).then_some(BrowseEncoder { delta });
                }
                if control >= 0x40 {
                    return None;
                }
                let base = control & 0x1f;
                let pair = &mut self.cc[usize::from(channel)][usize::from(base)];
                let value = pair.update(control >= 0x20, value);
                Some(match (channel, base) {
                    (4, 0x02) => BeatFxLevel { value },
                    (6, 0x08) => MasterLevel { value },
                    (6, 0x0c) => HeadphoneMix { value },
                    (6, 0x0d) => HeadphoneLevel { value },
                    (6, 0x1f) => Crossfader { value },
                    (6, 0x17) => Cfx {
                        deck: Deck::One,
                        value,
                    },
                    (6, 0x18) => Cfx {
                        deck: Deck::Two,
                        value,
                    },
                    _ => {
                        let deck = deck?;
                        match base {
                            0x00 => TempoFader {
                                deck,
                                value: 2.0 * value - 1.0,
                            },
                            0x04 => Trim { deck, value },
                            0x07 => Eq {
                                deck,
                                band: EqBand::High,
                                value,
                            },
                            0x0b => Eq {
                                deck,
                                band: EqBand::Mid,
                                value,
                            },
                            0x0f => Eq {
                                deck,
                                band: EqBand::Low,
                                value,
                            },
                            0x13 => ChannelFader { deck, value },
                            0x17 => Cfx { deck, value },
                            _ => return None,
                        }
                    }
                })
            }
            _ => None,
        }
    }

    pub fn encode_led(led: Flx4Led) -> [u8; 3] {
        use Flx4Led::*;

        let (channel, note, on) = match led {
            Play { deck, on } => (deck.index(), 0x0b, on),
            Cue { deck, on } => (deck.index(), 0x0c, on),
            BeatSync { deck, on } => (deck.index(), 0x58, on),
            HeadphoneCue { deck, on } => (deck.index(), 0x54, on),
            LoopActive { deck, on } => (deck.index(), 0x14, on),
            MasterCue { on } => (6, 0x63, on),
            BeatFx { on } => (4, 0x47, on),
            Pad {
                deck,
                mode,
                index,
                on,
            } => {
                let base = match mode {
                    PadMode::HotCue => 0x00,
                    PadMode::BeatLoop => 0x60,
                    PadMode::BeatJump => 0x20,
                    PadMode::Sampler => 0x30,
                };
                (7 + 2 * deck.index(), base + (index & 7), on)
            }
        };
        [0x90 | channel as u8, note, if on { 0x7f } else { 0 }]
    }
}

#[derive(Debug, Default)]
struct CcPair {
    msb: u8,
    lsb: Option<u8>,
}

impl CcPair {
    fn update(&mut self, low: bool, value: u8) -> f32 {
        if low {
            self.lsb = Some(value);
        } else {
            self.msb = value;
        }
        (u16::from(self.msb) * 128 + u16::from(self.lsb.unwrap_or(self.msb))) as f32 / 16383.0
    }
}

fn relative(value: u8) -> Option<i8> {
    match value {
        1..=127 if value != 64 => Some(value as i8 - 64),
        _ => None,
    }
}

pub struct Flx4Bridge {
    status: Flx4Status,
    parser: Arc<Mutex<Flx4Parser>>,
    events: Arc<Mutex<VecDeque<Flx4Event>>>,
    sent_leds: Vec<Flx4Led>,
    #[cfg(not(target_os = "linux"))]
    ports: Option<(midir::MidiInputConnection<()>, midir::MidiOutputConnection)>,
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
            #[cfg(not(target_os = "linux"))]
            ports: None,
        }
    }

    pub fn connect_auto(&mut self) -> Result<Flx4Status> {
        #[cfg(not(target_os = "linux"))]
        if self.ports.is_none() {
            let input = midir::MidiInput::new("Headroom FLX4 input")?;
            let output = midir::MidiOutput::new("Headroom FLX4 output")?;
            let input_port = input.ports().into_iter().find_map(|port| {
                let name = input.port_name(&port).ok()?;
                name.to_ascii_lowercase()
                    .contains("flx4")
                    .then_some((port, name))
            });
            let output_port = output.ports().into_iter().find(|port| {
                output
                    .port_name(port)
                    .is_ok_and(|name| name.to_ascii_lowercase().contains("flx4"))
            });
            if let (Some((input_port, name)), Some(output_port)) = (input_port, output_port) {
                let output = output
                    .connect(&output_port, "Headroom FLX4 LEDs")
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                let parser = Arc::clone(&self.parser);
                let events = Arc::clone(&self.events);
                let input = input
                    .connect(
                        &input_port,
                        "Headroom FLX4",
                        move |_, message, _| {
                            if let Some(event) = parser.lock().unwrap().parse(message) {
                                events.lock().unwrap().push_back(event);
                            }
                        },
                        (),
                    )
                    .map_err(|error| anyhow::anyhow!("{error}"))?;
                self.ports = Some((input, output));
                self.status.connected = true;
                self.status.device_name = Some(name);
            }
        }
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
        #[cfg(not(target_os = "linux"))]
        return self
            .ports
            .as_mut()
            .is_some_and(|(_, port)| port.send(&Flx4Parser::encode_led(led)).is_ok());
        #[cfg(target_os = "linux")]
        true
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

#[cfg(test)]
mod tests;
