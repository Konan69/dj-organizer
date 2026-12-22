use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The physical ensemble persists for the recording. Order matches the GPU programs.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum World {
    Sea,
    Garden,
    Thread,
    Flight,
    Alloy,
    Marquee,
    Iris,
    Night,
    Portrait,
    Prism,
    Tide,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum Lead {
    Ensemble,
    Melody,
    Voice,
    Bass,
    Percussion,
    Still,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(rename_all = "snake_case")]
pub enum Act {
    Hush,
    Answer,
    Impact,
    Sustain,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(deny_unknown_fields)]
pub struct Shot {
    /// Recording time in seconds. Start at zero.
    pub at: f32,
    /// Seconds to move to this shot. Zero cuts on the cue.
    pub fade: f32,
    /// Choose the arrangement independently of the part playing it.
    pub act: Act,
    pub lead: Lead,
    /// Camera magnification, 0.5 to 2.5.
    pub zoom: f32,
    /// How much of the ensemble is revealed, 0 to 1.
    pub reveal: f32,
    /// Stage light, 0 to 1.5. Zero leaves only the words.
    pub light: f32,
    /// Signed camera turn in degrees, -60 to 60.
    pub yaw: f32,
    /// Palette temperature, -1 to 1.
    pub warmth: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[schemars(inline)]
#[serde(deny_unknown_fields)]
pub struct Direction {
    pub world: World,
    /// Chronological shots, including the opening, holds, changes and ending.
    pub shots: Vec<Shot>,
    /// Replace the recording's words with supplied timed LRC. Use an empty
    /// string to stage an instrumental version. Omit to use the track's LRC.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyrics: Option<String>,
}

impl Shot {
    fn controls(&self) -> [[f32; 4]; 3] {
        let focus = match self.lead {
            Lead::Ensemble | Lead::Still => [1.; 4],
            Lead::Melody => [1., 0.22, 0.2, 0.38],
            Lead::Voice => [0.2, 1., 0.12, 0.17],
            Lead::Bass => [0.34, 0.27, 1., 0.47],
            Lead::Percussion => [0.23, 0.19, 0.58, 1.],
        };
        let mut act = [0.; 4];
        act[self.act as usize] = 1.;
        [
            focus,
            [self.zoom, self.reveal, self.light, self.warmth],
            act,
        ]
    }
}
impl Direction {
    // The sound of the entire record chooses one cast. Individual phrases
    // direct it. A loud chorus cannot turn a quiet opening into a drop.
    pub(super) fn arrange(
        frames: &[super::Frame],
        motifs: &[super::Motif],
        [flux, high, width, _]: [f32; 4],
        [x, y, low_lock, high_lock]: [f32; 4],
        stems: bool,
        lyrics: &[super::lyrics::Line],
    ) -> Self {
        let pitch = x.hypot(y);
        let soft = motifs.iter().filter(|m| m.shape[0] < 0.3).count() as f32 / motifs.len() as f32;
        // A bright recording can still begin with a bowed or plucked lead.
        // Prefer the lyrical worlds when attacks are sparse throughout.
        let world = if flux < 0.22 || (soft > 0.25 && pitch > 0.27 && high < 0.055) {
            if width > 0.41 || pitch > 0.27 {
                World::Garden
            } else {
                World::Sea
            }
        } else if flux > 0.31 && (width < 0.28 || (high_lock > 0.59 && width < 0.34)) {
            World::Night
        } else if flux > 0.34 && high_lock > 0.34 {
            World::Thread
        } else if high_lock > 0.32 && low_lock < 0.62 && high > 0.046 && flux < 0.34 {
            World::Portrait
        } else if width > 0.415 && high > 0.043 && flux < 0.32 && pitch < 0.32 {
            World::Iris
        } else if high < 0.059
            && (width > 0.39
                || pitch > 0.31
                || (pitch > 0.17 && low_lock > 0.64 && high_lock < 0.33))
        {
            World::Flight
        } else if soft > 0.31 && high < 0.04 && low_lock > 0.55 {
            World::Night
        } else if flux < 0.3 && low_lock > 0.31 && (pitch > 0.19 || low_lock > 0.64) && high < 0.077
        {
            World::Marquee
        } else if high > 0.067 || (high > 0.056 && width > 0.36) {
            World::Alloy
        } else if high > 0.046 {
            World::Prism
        } else {
            World::Tide
        };

        let mut shots = Vec::with_capacity(motifs.len());
        let mut prior = 0.;
        for m in motifs {
            let start = (m.time * super::HZ).round() as usize;
            let end = (m.end * super::HZ).round() as usize;
            let start = start.min(frames.len() - 1);
            let section = &frames[start..end.clamp(start + 1, frames.len())];
            let mean = |f: fn(&super::Frame) -> f32| {
                section.iter().map(f).sum::<f32>() / section.len() as f32
            };
            let low = mean(|f| f.power[0]);
            let tone = mean(|f| f.tone[1]);
            let sung = mean(|f| f.voices[1]);
            let voice = stems && sung > 0.23
                || lyrics
                    .iter()
                    .any(|l| l.start < m.end as f32 && l.end > m.time as f32);
            let [kick, body, melody, air] = m.activity;
            let drive = mean(|f| f.arc[0]);
            let attack = mean(|f| f.flux);
            let density = (0.09 * (body + air) + 0.18 * attack).min(1.);
            let pressure = (drive * 0.51 + low * 1.18 + density * 0.31).min(1.);
            let jump = pressure - prior;
            let repeat = m.similarity > 0.67;
            let lead = if voice && (sung > low || pressure < 0.51) {
                Lead::Voice
            } else if kick > 1.25 && low > 0.22 && melody < 1.25 {
                Lead::Bass
            } else if air > melody * 1.33 && air + body > 3. {
                Lead::Percussion
            } else if tone > 0.29 && pressure < 0.64 {
                Lead::Melody
            } else {
                Lead::Ensemble
            };
            let mut act = if pressure > 0.6 || (pressure > 0.49 && jump > 0.25) {
                if (repeat && jump < 0.14) || (tone > 0.48 && density < 0.35) {
                    Act::Sustain
                } else {
                    Act::Impact
                }
            } else if voice || density > 0.39 {
                Act::Answer
            } else if pressure > 0.35 && prior > 0.31 {
                Act::Sustain
            } else {
                Act::Hush
            };
            match world {
                World::Garden | World::Sea if pressure < 0.34 => act = Act::Hush,
                World::Portrait if voice => act = if repeat { Act::Sustain } else { Act::Answer },
                World::Flight if pressure > 0.5 && air > melody => act = Act::Sustain,
                World::Thread if !voice && pressure < 0.31 => act = Act::Answer,
                World::Iris if matches!(act, Act::Impact) && low < 0.16 => act = Act::Sustain,
                _ => (),
            }
            let accent = jump > 0.23 && attack > 0.18;
            let span = (m.end - m.time) as f32;
            let reveal = if matches!(world, World::Garden) && shots.is_empty() && pressure < 0.41 {
                0.08
            } else {
                (0.22 + pressure * 0.69 + tone * 0.18 + if repeat { 0.07 } else { 0. }).min(1.)
            };
            let slow = matches!(world, World::Sea | World::Garden) || attack < 0.13;
            let fade = if shots.is_empty() {
                0.
            } else if accent {
                0.09
            } else if slow {
                span * 0.69
            } else {
                (span * 0.21).min(1.34)
            };
            let yaw = (m.shape[2] - width) * 26. + (m.shape[3] - 0.5) * 38.;
            shots.push(Shot {
                at: m.time as f32,
                fade: fade.min(span * 0.94),
                lead,
                act,
                zoom: (1.16 - 0.22 * reveal + 0.14 * (tone - 0.5)).clamp(0.89, 1.23),
                reveal,
                light: 0.87 + 0.26 * pressure + 0.091 * tone,
                yaw: yaw.clamp(-16., 16.),
                warmth: ((m.shape[3] - 0.5) * 1.3 + 0.34 * m.shape[0] - 0.41 * m.shape[1])
                    .clamp(-0.66, 0.66),
            });
            prior = pressure;
        }
        Self {
            world,
            shots,
            lyrics: None,
        }
    }

    pub fn check(&self, duration: f64) -> Result<()> {
        ensure!(
            self.shots
                .first()
                .is_some_and(|s| s.at == 0. && s.fade == 0.),
            "Start the first shot at 0 with fade 0"
        );
        for (i, s) in self.shots.iter().enumerate() {
            let end = self
                .shots
                .get(i + 1)
                .map_or(duration as f32, |next| next.at);
            ensure!(
                s.at < end && s.fade >= 0. && s.at + s.fade <= end,
                "Shot {i} is out of order or its fade crosses the next cue"
            );
            ensure!(
                (0.5..=2.5).contains(&s.zoom)
                    && (0.0..=1.0).contains(&s.reveal)
                    && (0.0..=1.5).contains(&s.light)
                    && (-60.0..=60.0).contains(&s.yaw)
                    && (-1.0..=1.0).contains(&s.warmth),
                "Shot {i} has a control outside its range"
            );
        }
        Ok(())
    }

    pub fn at(&self, t: f32) -> (f32, [[f32; 4]; 4]) {
        let i = self.shots.partition_point(|s| s.at <= t).saturating_sub(1);
        let current = &self.shots[i];
        let previous = &self.shots[i.saturating_sub(1)];
        let x = if current.fade > 0. {
            ((t - current.at) / current.fade).clamp(0., 1.)
        } else {
            1.
        };
        let mix = |a: f32, b: f32| a + (b - a) * x * x * (3. - 2. * x);
        let sample = if matches!(current.lead, Lead::Still) {
            t.min(current.at + current.fade)
        } else {
            t
        };
        let a = previous.controls();
        let b = current.controls();
        let controls = std::array::from_fn(|i| {
            if i == 0 {
                [
                    self.world as u32 as f32 + 1.,
                    mix(previous.yaw, current.yaw).to_radians(),
                    sample - current.at,
                    x,
                ]
            } else {
                std::array::from_fn(|j| mix(a[i - 1][j], b[i - 1][j]))
            }
        });
        (sample, controls)
    }
}
