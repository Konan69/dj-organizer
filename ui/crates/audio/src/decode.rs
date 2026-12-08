use std::fs::File;
use std::io::ErrorKind;
use std::path::Path;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use rtrb::Producer;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder, DecoderOptions};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::TimeBase;

use crate::stretch::Stretch;
use crate::{ClipPlan, DEFAULT_SAMPLE_RATE, MixPlan, Timeline, to_frame, to_seconds};

#[derive(Clone, Copy)]
pub(crate) struct DeckFrame {
    pub generation: u64,
    pub clip: Option<usize>,
    pub transition: Option<usize>,
    pub audio: [f32; 2],
}

pub(crate) struct DecodeRequest {
    pub plan: Arc<MixPlan>,
    pub timeline: Timeline,
    pub generation: u64,
    pub start: u64,
}

pub(crate) type DecodeIssue = Arc<Mutex<Option<(u64, String)>>>;

pub(crate) fn run(
    requests: Receiver<DecodeRequest>,
    mut rings: [Producer<DeckFrame>; 2],
    issue: DecodeIssue,
) {
    let mut stream: Option<Decks> = None;
    loop {
        let request = if let Some(active) = &mut stream
            && !active.finished()
        {
            match requests.try_recv() {
                Ok(request) => request,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    let slots = rings[0].slots().min(rings[1].slots()).min(512);
                    if slots > 0 {
                        for _ in 0..slots {
                            if active.finished() {
                                break;
                            }
                            let frames = active.next();
                            if let Some(error) = active.issue.take() {
                                *issue.lock().unwrap() = Some((active.request.generation, error));
                            }
                            for (ring, frame) in rings.iter_mut().zip(frames) {
                                let _ = ring.push(frame);
                            }
                        }
                        continue;
                    }
                    match requests.recv_timeout(Duration::from_millis(15)) {
                        Ok(request) => request,
                        Err(RecvTimeoutError::Disconnected) => return,
                        Err(RecvTimeoutError::Timeout) => continue,
                    }
                }
            }
        } else {
            match requests.recv() {
                Ok(request) => request,
                Err(_) => return,
            }
        };
        stream = Some(Decks::new(requests.try_iter().last().unwrap_or(request)));
    }
}

struct Decks {
    request: DecodeRequest,
    frame: u64,
    boundary: u64,
    indices: [Option<usize>; 2],
    decks: [Option<Deck>; 2],
    transition: Option<usize>,
    issue: Option<String>,
}

impl Decks {
    fn new(request: DecodeRequest) -> Self {
        Self {
            frame: request.start,
            boundary: request.start,
            request,
            indices: [None; 2],
            decks: [None, None],
            transition: None,
            issue: None,
        }
    }

    fn finished(&self) -> bool {
        self.frame >= self.request.timeline.end
    }

    fn next(&mut self) -> [DeckFrame; 2] {
        if self.frame >= self.boundary {
            self.update_section();
        }
        let frames = std::array::from_fn(|slot| {
            let clip = self.indices[slot];
            let audio = match self.decks[slot].as_mut().map(Deck::next).transpose() {
                Ok(frame) => frame.unwrap_or_default(),
                Err(error) => {
                    self.decks[slot] = None;
                    let path = &self.request.plan.clips[clip.unwrap()].path;
                    self.issue = Some(format!("{}: {error:#}", path.display()));
                    [0.0; 2]
                }
            };
            DeckFrame {
                generation: self.request.generation,
                clip,
                transition: self.transition,
                audio,
            }
        });
        let next = self.request.timeline.advance(self.frame);
        if next <= self.frame {
            for (deck, index) in self.decks.iter_mut().zip(self.indices) {
                if let (Some(active), Some(index)) = (deck.as_mut(), index) {
                    let clip = &self.request.plan.clips[index];
                    if to_frame(clip.start) <= next && next < to_frame(clip.end) {
                        if let Err(error) = active.seek(clip.source_at(to_seconds(next)).max(0.0)) {
                            *deck = None;
                            self.issue = Some(format!("{}: {error:#}", clip.path.display()));
                        }
                    }
                }
            }
            self.boundary = next;
        }
        self.frame = next;
        frames
    }

    fn update_section(&mut self) {
        let plan = &self.request.plan;
        let frame = self.frame;
        let mut boundary = self.request.timeline.end;
        let mut contains = |start, end| {
            let (start, end) = (to_frame(start), to_frame(end));
            if start > frame {
                boundary = boundary.min(start);
            }
            if end > frame {
                boundary = boundary.min(end);
            }
            start <= frame && frame < end
        };
        let mut transition = None;
        for (index, item) in plan.transitions.iter().enumerate() {
            if contains(item.start, item.end) && transition.is_none() {
                transition = Some(index);
            }
        }
        let preferred = transition.map(|index| {
            let item = &plan.transitions[index];
            [item.outgoing, item.incoming]
        });
        let mut selected = [None; 2];
        let mut count = 0;
        for (index, clip) in plan.clips.iter().enumerate() {
            if contains(clip.start, clip.end) && count < 2 {
                selected[count] = Some(index);
                count += 1;
            }
        }
        if let Some(preferred) = preferred {
            let active = preferred.map(|index| {
                plan.clips
                    .get(index)
                    .filter(|clip| to_frame(clip.start) <= frame && frame < to_frame(clip.end))
                    .map(|_| index)
            });
            if active[0].is_some() && active[1].is_some() && active[0] != active[1] {
                selected = active;
            }
        }
        let mut indices = self
            .indices
            .map(|index| index.filter(|index| selected.contains(&Some(*index))));
        for index in selected.into_iter().flatten() {
            if !indices.contains(&Some(index))
                && let Some(slot) = indices.iter_mut().find(|slot| slot.is_none())
            {
                *slot = Some(index);
            }
        }
        for (slot, index) in indices.into_iter().enumerate() {
            if index == self.indices[slot] {
                continue;
            }
            self.decks[slot] = index.and_then(|index| {
                let clip = &plan.clips[index];
                match Deck::open(clip, to_seconds(frame)) {
                    Ok(deck) => Some(deck),
                    Err(error) => {
                        self.issue = Some(format!("{}: {error:#}", clip.path.display()));
                        None
                    }
                }
            });
        }
        self.indices = indices;
        self.transition = transition;
        self.boundary = boundary;
    }
}

struct Deck {
    source: Source,
    stretch: Stretch,
    rate: f64,
    input: Vec<f32>,
    output: Vec<f32>,
    cursor: usize,
    output_frames: usize,
}

impl Deck {
    fn open(clip: &ClipPlan, time: f64) -> Result<Self> {
        ensure!(
            clip.rate.is_finite() && clip.rate > 0.0,
            "invalid playback rate"
        );
        let rate = if (clip.rate - 1.0).abs() < 1e-4 {
            1.0
        } else {
            clip.rate
        };
        let mut deck = Self {
            source: Source::open(&clip.path)?,
            stretch: Stretch::new(DEFAULT_SAMPLE_RATE, rate),
            rate,
            input: Vec::new(),
            output: Vec::new(),
            cursor: 0,
            output_frames: 0,
        };
        deck.seek(clip.source_at(time).max(0.0))?;
        Ok(deck)
    }

    fn seek(&mut self, seconds: f64) -> Result<()> {
        self.source.seek(seconds)?;
        self.cursor = 0;
        self.output_frames = 0;
        self.output.clear();
        self.stretch.reset();
        let (input_latency, mut output_latency) = self.stretch.latency();
        if input_latency != 0 {
            self.fill_input(input_latency)?;
            self.stretch.prime(&self.input);
            while output_latency != 0 {
                self.fill_output()?;
                self.cursor = (output_latency * 2).min(self.output.len());
                output_latency -= self.cursor / 2;
            }
        }
        Ok(())
    }

    fn fill_input(&mut self, frames: usize) -> Result<()> {
        self.input.clear();
        for _ in 0..frames {
            self.input.extend(self.source.next()?);
        }
        Ok(())
    }

    fn fill_output(&mut self) -> Result<()> {
        const BLOCK: usize = 512;
        let next = self.output_frames + BLOCK;
        let input_frames = (next as f64 * self.rate).round() as usize
            - (self.output_frames as f64 * self.rate).round() as usize;
        self.fill_input(input_frames)?;
        self.output.resize(BLOCK * 2, 0.0);
        self.stretch.process(&self.input, &mut self.output);
        self.output_frames = next;
        self.cursor = 0;
        Ok(())
    }

    fn next(&mut self) -> Result<[f32; 2]> {
        if self.rate == 1.0 {
            return self.source.next();
        }
        if self.cursor == self.output.len() {
            self.fill_output()?;
        }
        let frame = [self.output[self.cursor], self.output[self.cursor + 1]];
        self.cursor += 2;
        Ok(frame)
    }
}

struct Source {
    reader: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track: u32,
    time_base: TimeBase,
    start_ts: u64,
    sample_rate: u32,
    position: f64,
    packet_start: u64,
    packet_channels: usize,
    packet: Option<SampleBuffer<f32>>,
    eof: bool,
    previous: Option<(u64, [f32; 2])>,
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        let stream = MediaSourceStream::new(
            Box::new(File::open(path)?),
            MediaSourceStreamOptions::default(),
        );
        let mut hint = Hint::new();
        if let Some(extension) = path.extension().and_then(|ext| ext.to_str()) {
            hint.with_extension(extension);
        }
        let reader = symphonia::default::get_probe()
            .format(
                &hint,
                stream,
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )?
            .format;
        let track = reader
            .default_track()
            .filter(|track| track.codec_params.codec != CODEC_TYPE_NULL)
            .or_else(|| {
                reader
                    .tracks()
                    .iter()
                    .find(|track| track.codec_params.codec != CODEC_TYPE_NULL)
            })
            .context("audio track unavailable")?;
        let params = &track.codec_params;
        let sample_rate = params
            .sample_rate
            .filter(|&rate| rate != 0)
            .context("audio sample rate unavailable")?;
        Ok(Self {
            decoder: symphonia::default::get_codecs().make(params, &DecoderOptions::default())?,
            track: track.id,
            time_base: params
                .time_base
                .unwrap_or_else(|| TimeBase::new(1, sample_rate)),
            start_ts: params.start_ts,
            sample_rate,
            reader,
            position: 0.0,
            packet_start: 0,
            packet_channels: 0,
            packet: None,
            eof: false,
            previous: None,
        })
    }

    fn seek(&mut self, seconds: f64) -> Result<()> {
        let timestamp = self
            .time_base
            .calc_timestamp(seconds.into())
            .saturating_add(self.start_ts);
        match self.reader.seek(
            SeekMode::Accurate,
            SeekTo::TimeStamp {
                ts: timestamp,
                track_id: self.track,
            },
        ) {
            Ok(_) => self.eof = false,
            Err(Error::SeekError(symphonia::core::errors::SeekErrorKind::OutOfRange)) => {
                self.eof = true
            }
            Err(error) => return Err(error.into()),
        }
        self.decoder.reset();
        self.packet = None;
        self.previous = None;
        self.position = seconds * f64::from(self.sample_rate);
        Ok(())
    }

    fn next(&mut self) -> Result<[f32; 2]> {
        let index = self.position as u64;
        let frac = self.position.fract() as f32;
        let first = match self.previous {
            Some((previous, frame)) if previous == index => frame,
            _ => self.sample(index)?,
        };
        self.previous = Some((index, first));
        let frame = if frac == 0.0 {
            first
        } else {
            let next = self.sample(index.saturating_add(1))?;
            std::array::from_fn(|ch| first[ch] + frac * (next[ch] - first[ch]))
        };
        self.position += f64::from(self.sample_rate) / f64::from(DEFAULT_SAMPLE_RATE);
        Ok(frame)
    }

    fn sample(&mut self, index: u64) -> Result<[f32; 2]> {
        while !self.eof {
            if let Some(packet) = &self.packet {
                let Some(offset) = index.checked_sub(self.packet_start) else {
                    return Ok([0.0; 2]);
                };
                if offset < (packet.len() / self.packet_channels) as u64 {
                    let offset = offset as usize * self.packet_channels;
                    let stereo = &packet.samples()[offset..];
                    return Ok([stereo[0], stereo[usize::from(self.packet_channels > 1)]]
                        .map(|sample| if sample.is_finite() { sample } else { 0.0 }));
                }
            }
            let packet = match self.reader.next_packet() {
                Ok(packet) if packet.track_id() == self.track => packet,
                Ok(_) => continue,
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => {
                    self.eof = true;
                    break;
                }
                Err(error) => return Err(error.into()),
            };
            let decoded = self.decoder.decode(&packet)?;
            let spec = *decoded.spec();
            self.packet_channels = spec.channels.count();
            let time = self
                .time_base
                .calc_time(packet.ts().saturating_sub(self.start_ts));
            self.packet_start =
                ((time.seconds as f64 + time.frac) * f64::from(self.sample_rate)).round() as u64;
            if self
                .packet
                .as_ref()
                .is_none_or(|buffer| buffer.capacity() < decoded.capacity() * self.packet_channels)
            {
                self.packet = Some(SampleBuffer::new(decoded.capacity() as u64, spec));
            }
            self.packet.as_mut().unwrap().copy_interleaved_ref(decoded);
        }
        Ok([0.0; 2])
    }
}

pub(crate) fn decode_pcm(path: &Path) -> Result<Vec<[f32; 2]>> {
    let mut source = Source::open(path)?;
    let mut samples = Vec::new();
    loop {
        let position = source.position;
        let frame = source.next()?;
        if source.eof {
            let last_packet_frames = source
                .packet
                .as_ref()
                .map_or(0, |packet| packet.len() / source.packet_channels);
            if position >= (source.packet_start + last_packet_frames as u64) as f64 {
                break;
            }
        }
        samples.push(frame);
    }
    Ok(samples)
}
