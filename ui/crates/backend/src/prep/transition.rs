use serde::{Deserialize, Serialize};

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub notes: String,
    pub practiced: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rehearsal: Option<Rehearsal>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_out: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mix_in: Option<Point>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bars: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preset: Option<Preset>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq: Option<Eq>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "explicit_fx"
    )]
    pub fx: Option<Option<Fx>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset_beats: Option<f64>,
}

fn explicit_fx<'de, D: serde::Deserializer<'de>>(de: D) -> Result<Option<Option<Fx>>, D::Error> {
    Option::<Fx>::deserialize(de).map(Some)
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fx {
    Echo,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Rehearsal {
    #[default]
    NotTried,
    NeedsWork,
    Works,
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    BassSwap,
    #[default]
    Crossfade,
    HighToLow,
    LowToHigh,
    EchoOut,
    Cut,
    Custom,
}

impl Preset {
    pub fn label(self) -> &'static str {
        match self {
            Self::BassSwap => "Bass swap",
            Self::Crossfade => "Crossfade",
            Self::HighToLow => "High to low",
            Self::LowToHigh => "Low to high",
            Self::EchoOut => "Echo out",
            Self::Cut => "Cut",
            Self::Custom => "Custom",
        }
    }

    pub fn spec(self) -> (u8, Eq, Option<Fx>) {
        use Mode::{Crossfade, FadeOut, Swap};
        let (bars, volume, fx) = match self {
            Self::EchoOut => (4, Band::new(FadeOut, 0.0), Some(Fx::Echo)),
            Self::Cut => (1, Band::new(Swap, 0.0), None),
            _ => (16, Band::new(Crossfade, 0.5), None),
        };
        let mut eq = Eq {
            volume,
            ..Eq::default()
        };
        match self {
            Self::BassSwap => eq.bass = Band::new(Swap, 0.5),
            Self::HighToLow => {
                eq.bass = Band::new(Swap, 0.75);
                eq.mid = Band::new(Swap, 0.5);
                eq.high = Band::new(Swap, 0.25);
            }
            Self::LowToHigh => {
                eq.bass = Band::new(Swap, 0.25);
                eq.mid = Band::new(Swap, 0.5);
                eq.high = Band::new(Swap, 0.75);
            }
            _ => {}
        }
        (bars, eq, fx)
    }
}

impl Transition {
    pub fn bars(&self) -> u8 {
        self.bars
            .unwrap_or_else(|| self.preset.unwrap_or_default().spec().0)
    }
    pub fn eq(&self) -> Eq {
        self.eq
            .unwrap_or_else(|| self.preset.unwrap_or_default().spec().1)
    }
    pub fn fx(&self) -> Option<Fx> {
        self.fx
            .unwrap_or_else(|| self.preset.unwrap_or_default().spec().2)
    }
    pub fn rehearsal(&self) -> Rehearsal {
        self.rehearsal.unwrap_or(if self.practiced {
            Rehearsal::Works
        } else {
            Rehearsal::NotTried
        })
    }
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub struct Eq {
    pub volume: Band,
    pub bass: Band,
    pub mid: Band,
    pub high: Band,
}

impl Eq {
    pub fn bands(self) -> [Band; 4] {
        [self.volume, self.bass, self.mid, self.high]
    }
}

#[derive(Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    #[default]
    None,
    Crossfade,
    FadeIn,
    FadeOut,
    Swap,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
pub struct Band {
    pub mode: Mode,
    pub at: f64,
}

impl Band {
    pub fn new(mode: Mode, at: f64) -> Self {
        Self { mode, at }
    }

    pub fn gain(self, progress: f64, incoming: bool) -> f32 {
        let at = self.at.clamp(0.0, 1.0);
        let half = at.min(1.0 - at);
        match self.mode {
            Mode::Crossfade if half > 0.0 => {
                let phase = ((progress - (at - half)) / (2.0 * half)).clamp(0.0, 1.0)
                    * std::f64::consts::FRAC_PI_2;
                if incoming {
                    phase.sin() as f32
                } else {
                    phase.cos() as f32
                }
            }
            Mode::Swap | Mode::Crossfade => ((progress >= at) == incoming) as u8 as f32,
            Mode::FadeIn if incoming => progress as f32,
            Mode::FadeOut if !incoming => (1.0 - progress) as f32,
            _ => 1.0,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Point {
    pub time: f64,
    pub label: String,
    pub kind: PointKind,
}

#[derive(Clone, Copy, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PointKind {
    Cue,
    Phrase,
}

impl Rehearsal {
    pub const ALL: [Self; 3] = [Self::NotTried, Self::NeedsWork, Self::Works];

    pub fn label(self) -> &'static str {
        match self {
            Self::NotTried => "Not tried",
            Self::NeedsWork => "Needs work",
            Self::Works => "Works on decks",
        }
    }
}

pub fn anchors(analysis: &crate::analysis::Analysis) -> Vec<Point> {
    let mut anchors: Vec<_> = analysis
        .cues
        .iter()
        .filter(|cue| cue.time >= 0.0 && (analysis.duration <= 0.0 || cue.time < analysis.duration))
        .map(|cue| Point {
            time: cue.time,
            label: cue.label.clone(),
            kind: PointKind::Cue,
        })
        .collect();
    for phrase in &analysis.phrases {
        if anchors
            .iter()
            .all(|anchor| (anchor.time - phrase.start).abs() >= 1.0)
        {
            anchors.push(Point {
                time: phrase.start,
                label: phrase.label.clone(),
                kind: PointKind::Phrase,
            });
        }
    }
    anchors.sort_by(|a, b| a.time.total_cmp(&b.time));
    anchors
}
