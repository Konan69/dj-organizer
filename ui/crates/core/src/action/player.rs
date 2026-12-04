use crate::model::TrackId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PlayerAction {
    Play { track: TrackId },
    Pause,
    Resume,
    Seek { seconds: f64 },
    SetVolume { volume: f32 },
    /// Rekordbox analysis (waveform, beats, cues) for one track.
    Analysis { track: TrackId },
}
