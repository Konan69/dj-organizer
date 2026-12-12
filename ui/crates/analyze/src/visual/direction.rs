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
