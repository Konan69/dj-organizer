use std::borrow::Cow;
use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use symphonia::core::audio::{Channels, SampleBuffer};
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub(crate) struct Pcm {
    pub stereo: Vec<f32>,
    pub mono: Vec<f32>,
    pub rate: u32,
}

pub(crate) fn decode(path: &Path) -> Result<Pcm> {
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|ext| ext.to_str()) {
        hint.with_extension(ext);
    }
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(
            &hint,
            stream,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )?
        .format;
    let track = format
        .default_track()
        .filter(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        .or_else(|| {
            format
                .tracks()
                .iter()
                .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
        })
        .context("no audio stream")?;
    let id = track.id;
    let mut decoder =
        symphonia::default::get_codecs().make(&track.codec_params, &DecoderOptions::default())?;
    let mut pcm = Pcm {
        stereo: Vec::new(),
        mono: Vec::new(),
        rate: 0,
    };
    let mut buffer = None;
    let mut layout = Channels::empty();
    let mut weights = Vec::new();
    while let Some(packet) = match format.next_packet() {
        Ok(packet) => Some(packet),
        Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => None,
        Err(error) => return Err(error.into()),
    } {
        if packet.track_id() != id {
            continue;
        }
        let audio = match decoder.decode(&packet) {
            Ok(audio) => audio,
            Err(Error::DecodeError(_)) => continue,
            Err(error) => return Err(error.into()),
        };
        let spec = *audio.spec();
        ensure!(
            pcm.rate == 0 || pcm.rate == spec.rate,
            "audio sample rate changed midstream"
        );
        pcm.rate = spec.rate;
        if layout != spec.channels {
            layout = spec.channels;
            buffer = None;
            weights = stereo_weights(layout);
        }
        if buffer.as_ref().is_none_or(|buffer: &SampleBuffer<f32>| {
            buffer.capacity() < audio.capacity() * layout.count()
        }) {
            buffer = Some(SampleBuffer::<f32>::new(audio.capacity() as u64, spec));
        }
        let buffer = buffer.as_mut().unwrap();
        buffer.copy_interleaved_ref(audio);
        for frame in buffer.samples().chunks_exact(layout.count()) {
            let [left, right] = match frame {
                [mono] => [finite(*mono); 2],
                [left, right] => [finite(*left), finite(*right)],
                _ => frame.iter().zip(&weights).fold(
                    [0.0, 0.0],
                    |[left, right], (&sample, &[l, r])| {
                        let sample = finite(sample);
                        [left + sample * l, right + sample * r]
                    },
                ),
            };
            pcm.stereo.extend([left, right]);
            pcm.mono.push(0.5 * left + 0.5 * right);
        }
    }
    ensure!(
        pcm.rate > 0 && !pcm.mono.is_empty(),
        "audio stream contains no samples"
    );
    Ok(pcm)
}

fn finite(sample: f32) -> f32 {
    if sample.is_finite() { sample } else { 0.0 }
}

fn stereo_weights(channels: Channels) -> Vec<[f32; 2]> {
    use Channels as C;
    let surround = std::f32::consts::FRAC_1_SQRT_2;
    let mut weights: Vec<_> = channels
        .iter()
        .map(|channel| match channel {
            C::FRONT_LEFT => [1.0, 0.0],
            C::FRONT_RIGHT => [0.0, 1.0],
            C::REAR_LEFT
            | C::SIDE_LEFT
            | C::FRONT_LEFT_CENTRE
            | C::TOP_FRONT_LEFT
            | C::TOP_REAR_LEFT => [surround, 0.0],
            C::REAR_RIGHT
            | C::SIDE_RIGHT
            | C::FRONT_RIGHT_CENTRE
            | C::TOP_FRONT_RIGHT
            | C::TOP_REAR_RIGHT => [0.0, surround],
            C::LFE1 | C::LFE2 => [0.0, 0.0],
            _ => [surround; 2],
        })
        .collect();
    let scale = weights
        .iter()
        .fold([0.0f32; 2], |[l, r], &[a, b]| [l + a, r + b]);
    let scale = scale[0].max(scale[1]).max(1.0);
    for [left, right] in &mut weights {
        *left /= scale;
        *right /= scale;
    }
    weights
}

pub(crate) fn resample(samples: &[f32], rate: u32, target: u32) -> Cow<'_, [f32]> {
    if rate == target {
        return Cow::Borrowed(samples);
    }
    let step = f64::from(rate) / f64::from(target);
    let count = (samples.len() as f64 / step).ceil() as usize;
    Cow::Owned(
        (0..count)
            .map(|index| {
                let position = index as f64 * step;
                let left = (position as usize).min(samples.len() - 1);
                let right = (left + 1).min(samples.len() - 1);
                samples[left] + (samples[right] - samples[left]) * position.fract() as f32
            })
            .collect(),
    )
}
