use anyhow::Result;
use dj_backend::analysis::Loudness;
use ebur128::{EbuR128, Mode};

pub(crate) fn measure(stereo: &[f32], rate: u32) -> Result<Loudness> {
    let mut meter = EbuR128::new(2, rate, Mode::I | Mode::TRUE_PEAK)?;
    for chunk in stereo.chunks(8192) {
        meter.add_frames_f32(chunk)?;
    }
    let integrated_lufs = meter.loudness_global()?;
    let peak_db = 20.0 * meter.true_peak(0)?.max(meter.true_peak(1)?).log10();
    Ok(Loudness {
        integrated_lufs: integrated_lufs.is_finite().then_some(integrated_lufs),
        peak_db: peak_db.is_finite().then_some(peak_db),
    })
}
