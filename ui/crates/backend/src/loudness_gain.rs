use serde::{Deserialize, Serialize};

use crate::analysis::Loudness;

pub const TARGET_LUFS: f64 = -12.0;
pub const PEAK_CEILING_DB: f64 = -1.0;
pub const MIN_GAIN_DB: f64 = -18.0;
pub const MAX_GAIN_DB: f64 = 12.0;
pub const PREVIEW_HEADROOM_DB: f64 = -6.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AutoGain {
    pub gain_db: f64,
    pub gain_linear: f32,
    pub ceiling_clamped: bool,
}

impl AutoGain {
    pub const UNITY: Self = Self {
        gain_db: 0.0,
        gain_linear: 1.0,
        ceiling_clamped: false,
    };

    pub fn compute(loudness: Option<Loudness>) -> Self {
        let Some(loudness) = loudness else {
            return Self::UNITY;
        };
        let Some(integrated) = loudness.integrated_lufs else {
            return Self::UNITY;
        };
        if !integrated.is_finite() || integrated <= -70.0 || integrated > 12.0 {
            return Self::UNITY;
        }
        let raw_db = (TARGET_LUFS - integrated).clamp(MIN_GAIN_DB, MAX_GAIN_DB);
        let (gain_db, ceiling_clamped) = match loudness.peak_db {
            Some(peak) if peak.is_finite() => {
                let max_safe = (PEAK_CEILING_DB - peak).clamp(MIN_GAIN_DB, MAX_GAIN_DB);
                if raw_db > max_safe {
                    (max_safe, true)
                } else {
                    (raw_db, false)
                }
            }
            _ => (raw_db, false),
        };
        let gain_linear = 10.0_f64.powf(gain_db / 20.0) as f32;
        Self {
            gain_db,
            gain_linear,
            ceiling_clamped,
        }
    }

    pub fn for_unit_fader(self, fader: f32, enabled: bool) -> f32 {
        let fader = fader.clamp(0.0, 1.0);
        let ref_scale = 10.0_f64.powf(PREVIEW_HEADROOM_DB / 20.0) as f32;
        if !enabled {
            return (fader * ref_scale).clamp(0.0, 1.0);
        }
        (fader * ref_scale * self.gain_linear).clamp(0.0, 1.0)
    }

    pub fn format_db(self) -> String {
        if self.gain_db.abs() < 0.05 {
            "0.0 dB".into()
        } else {
            format!("{:+.1} dB", self.gain_db)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_loud_track_attenuation_without_clamping() {
        let gain = AutoGain::compute(Some(Loudness {
            integrated_lufs: Some(-6.5),
            peak_db: Some(-0.2),
        }));
        assert!((gain.gain_db - (-5.5)).abs() < 1e-6);
        assert!(!gain.ceiling_clamped);
        assert!((gain.gain_linear - 10.0_f32.powf(-5.5 / 20.0)).abs() < 1e-4);
    }

    #[test]
    fn clamps_boost_to_peak_ceiling() {
        let gain = AutoGain::compute(Some(Loudness {
            integrated_lufs: Some(-18.0),
            peak_db: Some(-2.5),
        }));
        assert!((gain.gain_db - 1.5).abs() < 1e-6);
        assert!(gain.ceiling_clamped);
    }

    #[test]
    fn invalid_or_missing_loudness_returns_unity() {
        assert_eq!(AutoGain::compute(None), AutoGain::UNITY);
        assert_eq!(
            AutoGain::compute(Some(Loudness {
                integrated_lufs: Some(f64::NEG_INFINITY),
                peak_db: None,
            })),
            AutoGain::UNITY
        );
        assert_eq!(
            AutoGain::compute(Some(Loudness {
                integrated_lufs: Some(f64::NAN),
                peak_db: Some(-1.0),
            })),
            AutoGain::UNITY
        );
    }

    #[test]
    fn unit_fader_stays_in_range_and_preserves_headroom() {
        let quiet = AutoGain::compute(Some(Loudness {
            integrated_lufs: Some(-17.0),
            peak_db: Some(-7.0),
        }));
        let loud = AutoGain::compute(Some(Loudness {
            integrated_lufs: Some(-7.0),
            peak_db: Some(-0.2),
        }));
        let q_on = quiet.for_unit_fader(0.8, true);
        let l_on = loud.for_unit_fader(0.8, true);
        let bypass = AutoGain::UNITY.for_unit_fader(0.8, false);
        assert!(q_on > bypass && q_on <= 1.0);
        assert!(l_on < bypass && l_on > 0.0);
    }
}
