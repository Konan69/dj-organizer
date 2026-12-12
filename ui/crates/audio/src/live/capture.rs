use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle, Thread};

use anyhow::{Result, ensure};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::DEFAULT_SAMPLE_RATE;

const RECORDING: u8 = 1;
const WRITING: u8 = 2;

struct Shared {
    state: AtomicU8,
    frames: AtomicUsize,
    stop: AtomicBool,
    drain: Mutex<Drain>,
}

struct Drain {
    ring: Consumer<[f32; 2]>,
    samples: Vec<[f32; 2]>,
}

impl Drain {
    fn drain(&mut self) {
        let Self { ring, samples } = self;
        while let Ok(frame) = ring.pop() {
            samples.push(frame);
        }
    }
}

pub(super) struct Capture {
    shared: Arc<Shared>,
    worker: Option<JoinHandle<()>>,
}

pub(super) struct CaptureWriter {
    shared: Arc<Shared>,
    wake: Thread,
    ring: Producer<[f32; 2]>,
    frames: usize,
}

impl Capture {
    pub fn new() -> (Self, CaptureWriter) {
        let (producer, consumer) = RingBuffer::new(DEFAULT_SAMPLE_RATE as usize * 2);
        let shared = Arc::new(Shared {
            state: AtomicU8::new(0),
            frames: AtomicUsize::new(0),
            stop: AtomicBool::new(false),
            drain: Mutex::new(Drain {
                ring: consumer,
                samples: Vec::new(),
            }),
        });
        let worker = {
            let shared = Arc::clone(&shared);
            thread::spawn(move || {
                while !shared.stop.load(Ordering::Acquire) {
                    shared.drain.lock().unwrap().drain();
                    thread::park();
                }
            })
        };
        let writer = CaptureWriter {
            shared: Arc::clone(&shared),
            wake: worker.thread().clone(),
            ring: producer,
            frames: 0,
        };
        (
            Self {
                shared,
                worker: Some(worker),
            },
            writer,
        )
    }

    pub fn start(&mut self) {
        if self.recording() {
            return;
        }
        self.shared.drain.lock().unwrap().samples.clear();
        self.shared.frames.store(0, Ordering::Relaxed);
        self.shared.state.store(RECORDING, Ordering::Release);
    }

    pub fn stop_to_wav(&mut self, path: &Path) -> Result<f64> {
        self.shared.state.fetch_and(!RECORDING, Ordering::AcqRel);
        while self.shared.state.load(Ordering::Acquire) & WRITING != 0 {
            thread::yield_now();
        }
        let mut drain = self.shared.drain.lock().unwrap();
        drain.drain();
        ensure!(
            drain.samples.iter().flatten().any(|s| s.abs() * f32::from(i16::MAX) >= 0.5),
            "No audio reached the master output. Play a track and check the faders."
        );
        std::fs::create_dir_all(path.parent().unwrap_or(Path::new(".")))?;
        write_wav(path, &drain.samples)?;
        Ok(self.seconds())
    }

    pub fn recording(&self) -> bool {
        self.shared.state.load(Ordering::Acquire) & RECORDING != 0
    }

    pub fn seconds(&self) -> f64 {
        self.shared.frames.load(Ordering::Acquire) as f64 / f64::from(DEFAULT_SAMPLE_RATE)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.state.fetch_and(!RECORDING, Ordering::Release);
        self.shared.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

impl CaptureWriter {
    pub fn begin_block(&mut self) -> bool {
        self.frames = 0;
        self.shared
            .state
            .compare_exchange(
                RECORDING,
                RECORDING | WRITING,
                Ordering::AcqRel,
                Ordering::Relaxed,
            )
            .is_ok()
    }

    pub fn push(&mut self, frame: [f32; 2]) {
        if self.ring.push(frame).is_ok() {
            self.frames += 1;
            if self.frames.is_multiple_of(2048) {
                self.wake.unpark();
            }
        }
    }

    pub fn end_block(&mut self) {
        self.shared.frames.fetch_add(self.frames, Ordering::Relaxed);
        self.shared.state.fetch_and(!WRITING, Ordering::Release);
        self.wake.unpark();
    }
}

pub fn take_peaks(path: &Path) -> Result<(f64, Vec<f32>)> {
    let mut file = File::open(path)?;
    let mut header = [0u8; 44];
    file.read_exact(&mut header)?;
    ensure!(&header[..4] == b"RIFF" && &header[36..40] == b"data", "Unknown take format");
    let frames = u32::from_le_bytes(header[40..44].try_into()?) as usize / 4;
    let stride = frames.div_ceil(1600).max(1);
    let mut peaks = Vec::new();
    let mut block = vec![0u8; stride * 4];
    for start in (0..frames).step_by(stride) {
        let samples = &mut block[..(frames - start).min(stride) * 4];
        file.read_exact(samples)?;
        let peak = samples.chunks_exact(2)
            .map(|s| i16::from_le_bytes([s[0], s[1]]).unsigned_abs())
            .max().unwrap_or_default();
        peaks.push(f32::from(peak) / 32768.0);
    }
    Ok((frames as f64 / f64::from(DEFAULT_SAMPLE_RATE), peaks))
}

fn write_wav(path: &Path, samples: &[[f32; 2]]) -> Result<()> {
    ensure!(
        samples.len() <= ((u32::MAX - 36) / 4) as usize,
        "capture exceeds RIFF size"
    );
    let bytes = samples.len() as u32 * 4;
    let mut output = BufWriter::new(File::create_new(path)?);
    output.write_all(b"RIFF")?;
    output.write_all(&(36 + bytes).to_le_bytes())?;
    output.write_all(b"WAVEfmt ")?;
    output.write_all(&16_u32.to_le_bytes())?;
    output.write_all(&1_u16.to_le_bytes())?;
    output.write_all(&2_u16.to_le_bytes())?;
    output.write_all(&DEFAULT_SAMPLE_RATE.to_le_bytes())?;
    output.write_all(&(DEFAULT_SAMPLE_RATE * 4).to_le_bytes())?;
    output.write_all(&4_u16.to_le_bytes())?;
    output.write_all(&16_u16.to_le_bytes())?;
    output.write_all(b"data")?;
    output.write_all(&bytes.to_le_bytes())?;
    for &frame in samples {
        for sample in frame {
            let pcm = (sample.clamp(-1.0, 1.0) * f32::from(i16::MAX)).round() as i16;
            output.write_all(&pcm.to_le_bytes())?;
        }
    }
    output.flush()?;
    Ok(())
}
