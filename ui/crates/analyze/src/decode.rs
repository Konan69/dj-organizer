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
        pcm.rate = spec.rate;
        if layout != spec.channels {
            layout = spec.channels;
            buffer = None;
        }
        if buffer.as_ref().is_none_or(|buffer: &SampleBuffer<f32>| {
            buffer.capacity() < audio.capacity() * layout.count()
        }) {
            buffer = Some(SampleBuffer::<f32>::new(audio.capacity() as u64, spec));
        }
        let buffer = buffer.as_mut().unwrap();
        buffer.copy_interleaved_ref(audio);
        let channels = layout.count();
        for frame in buffer.samples().chunks_exact(channels) {
            let [left, right] = match frame {
                [mono] => [*mono; 2],
                [left, right] => [*left, *right],
                _ => {
                    let sum: f32 = frame.iter().copied().sum();
                    [sum / channels as f32; 2]
                }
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
