use std::path::PathBuf;

use anyhow::Result;
use backend::Backend;
use backend::practice::MixSegment;

#[derive(Debug, Clone, Default)]
pub struct DecomposeOptions {
    pub audio_path: Option<PathBuf>,
    pub use_audio_match: bool,
}

pub fn decompose_mix(
    _backend: &Backend,
    _video_id: &str,
    _options: &DecomposeOptions,
) -> Result<Vec<MixSegment>> {
    Ok(Vec::new())
}
