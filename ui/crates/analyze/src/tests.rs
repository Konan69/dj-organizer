use std::f64::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dj_backend::analysis::AnalysisStatus;

use super::*;

const RATE: u32 = 44_100;
const KICK_START: f64 = 0.08;
const PERIOD: f64 = 60.0 / 128.0;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("dj-analyze-{}-{nonce}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    fn wav(&self, name: &str, seconds: u32, channels: u16, sample: impl Fn(f64) -> f64) -> PathBuf {
        let path = self.0.join(name);
        let bytes = seconds * RATE * u32::from(channels) * 2;
        let mut wav = Vec::with_capacity(bytes as usize + 44);
        wav.extend(b"RIFF");
        wav.extend((bytes + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend(1u16.to_le_bytes());
        wav.extend(channels.to_le_bytes());
        wav.extend(RATE.to_le_bytes());
        wav.extend((2 * u32::from(channels) * RATE).to_le_bytes());
        wav.extend((2 * channels).to_le_bytes());
        wav.extend(16u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(bytes.to_le_bytes());
        for frame in 0..seconds * RATE {
            let value =
                (sample(f64::from(frame) / f64::from(RATE)) * f64::from(i16::MAX)).round() as i16;
            for _ in 0..channels {
                wav.extend(value.to_le_bytes());
            }
        }
        fs::write(&path, wav).unwrap();
        path
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn kick(t: f64) -> f64 {
    if t < KICK_START {
        return 0.0;
    }
    let beat = (t - KICK_START) / PERIOD;
    let elapsed = beat.fract() * PERIOD;
    let amplitude = if (beat as usize).is_multiple_of(4) {
        0.8
    } else {
        0.55
    };
    amplitude * (TAU * 60.0 * elapsed).sin() * (-elapsed * 75.0).exp()
}

#[test]
fn analyzes_four_on_the_floor_and_persists_complete_payload() {
    let fixture = Fixture::new();
    let path = fixture.wav("four-on-the-floor.wav", 30, 1, |time| {
        kick(time) + 0.08 * (TAU * 440.0 * time).sin()
    });
    fs::write(fixture.0.join("beat_this.onnx"), b"invalid model").unwrap();
    let backend = Backend::open_in(fixture.0.join("library")).unwrap();
    let models = backend.models_dir();
    fs::create_dir(&models).unwrap();
    fs::rename(
        fixture.0.join("beat_this.onnx"),
        models.join("beat_this.onnx"),
    )
    .unwrap();
    let report = analyze_file_into(&backend, &path).unwrap();
    assert!(report.error.is_none());
    assert_eq!(report.engine, Some(BeatEngine::Dsp));
    assert_eq!(report.source, "headroom-model-1");
    assert!((report.bpm.unwrap() - 128.0).abs() < 1.0, "{report:?}");
    let analysis = backend.analysis(report.track_id).unwrap();
    assert_eq!(analysis.status, AnalysisStatus::Ready);
    assert_eq!(analysis.duration, 30.0);
    assert_eq!(analysis.beats.len(), 64);
    assert!(
        (analysis.beats[0].time - KICK_START).abs() < 0.03,
        "{:?}",
        analysis.beats[0]
    );
    assert_eq!(analysis.beats[0].beat, 1);
    for (index, beat) in analysis.beats.iter().enumerate() {
        assert_eq!(beat.beat, (index % 4 + 1) as u8);
    }
    for pair in analysis.beats.windows(2) {
        assert!((pair[1].time - pair[0].time - PERIOD).abs() < 0.0005);
    }
    assert_eq!(analysis.phrases.first().unwrap().start, 0.0);
    assert_eq!(analysis.phrases.last().unwrap().end, 30.0);
    for pair in analysis.phrases.windows(2) {
        assert_eq!(pair[0].end, pair[1].start);
        assert!(
            analysis
                .beats
                .iter()
                .any(|beat| beat.beat == 1 && beat.time == pair[1].start)
        );
    }
    let bands = analysis.bands.unwrap();
    assert_eq!(bands.rate, 25.0);
    let waveform = analysis.waveform.unwrap();
    let energy = analysis.energy.unwrap();
    assert_eq!(energy.rate, Some(1.0));
    for (values, length) in [
        (bands.low, 750),
        (bands.mid, 750),
        (bands.high, 750),
        (waveform.samples, 400),
        (energy.values, 30),
    ] {
        assert_eq!(values.len(), length);
        assert!(values.iter().all(|value| (0.0..=100.0).contains(value)));
    }
    assert_eq!(
        backend
            .track_loudness(report.track_id)
            .unwrap()
            .unwrap()
            .integrated_lufs,
        report.integrated_lufs
    );
    assert_eq!(backend.track_info(report.track_id).unwrap().bpm, report.bpm);
    assert!(analyze_missing(&backend).unwrap().is_empty());
    drop(backend);
    let reopened = Backend::open_in(fixture.0.join("library")).unwrap();
    assert_eq!(reopened.analysis(report.track_id).unwrap().beats.len(), 64);
}

#[test]
fn identifies_major_and_minor_chords_and_measures_a_known_sine() {
    let fixture = Fixture::new();
    for (key, frequencies) in [
        ("8B", [261.6256, 329.6276, 391.9954]),
        ("8A", [220.0, 261.6256, 329.6276]),
    ] {
        let chord = fixture.wav(&format!("{key}.wav"), 2, 1, |time| {
            frequencies
                .iter()
                .map(|frequency| (TAU * frequency * time).sin())
                .sum::<f64>()
                * 0.2
        });
        let readout = analyze_file(&chord, &fixture.0).unwrap().payload;
        assert_eq!(readout.key.as_deref(), Some(key));
        assert_eq!(readout.keys[0].start, 0.0);
        assert_eq!(readout.keys[0].end, Some(2.0));
    }
    let sine = fixture.wav("tone.wav", 2, 2, |time| 0.25 * (TAU * 1000.0 * time).sin());
    let loudness = analyze_file(&sine, &fixture.0)
        .unwrap()
        .payload
        .loudness
        .unwrap();
    assert!(
        (loudness.integrated_lufs.unwrap() + 12.04).abs() < 0.15,
        "{loudness:?}"
    );
    assert!(
        (loudness.peak_db.unwrap() + 12.04).abs() < 0.05,
        "{loudness:?}"
    );
}

#[test]
fn queue_prioritizes_and_cancels_without_writing_cancelled_tracks() {
    let fixture = Fixture::new();
    let source = fixture.wav("source.wav", 4, 1, kick);
    let queued = fixture.0.join("queued.wav");
    let cancelled = fixture.0.join("cancelled.wav");
    fs::copy(&source, &queued).unwrap();
    fs::copy(&source, &cancelled).unwrap();
    let backend = Arc::new(Backend::open_in_memory().unwrap());
    let active = backend.register_audio_file(&source).unwrap();
    let foreground = backend.register_audio_file(&queued).unwrap();
    let pending = backend.register_audio_file(&cancelled).unwrap();
    let background = backend
        .register_audio_file(Path::new("/nonexistent/headroom-test.wav"))
        .unwrap();
    let (events, observe) = mpsc::channel();
    let (release, wait) = mpsc::channel();
    let queue = AnalysisQueue::start(Arc::clone(&backend), move |event| {
        let is_active = matches!(&event, QueueEvent::Started(id) if *id == active);
        events.send(event).unwrap();
        if is_active {
            let _ = wait.recv_timeout(Duration::from_secs(10));
        }
    });
    let event = || observe.recv_timeout(Duration::from_secs(10)).unwrap();
    queue.enqueue(active, Priority::Background);
    assert!(matches!(event(), QueueEvent::Started(id) if id == active));
    queue.enqueue(background, Priority::Background);
    queue.enqueue(foreground, Priority::Background);
    queue.enqueue(foreground, Priority::Foreground);
    queue.enqueue(pending, Priority::Foreground);
    assert_eq!(queue.pending(), 4);
    queue.cancel(pending);
    queue.cancel(active);
    release.send(()).unwrap();
    assert!(matches!(event(), QueueEvent::Started(id) if id == foreground));
    assert!(matches!(event(), QueueEvent::Finished(report) if report.track_id == foreground));
    assert!(matches!(event(), QueueEvent::Started(id) if id == background));
    assert!(matches!(event(), QueueEvent::Failed(id, _) if id == background));
    assert!(matches!(event(), QueueEvent::Idle));
    assert_eq!(queue.pending(), 0);
    assert_eq!(
        backend.analysis(foreground).unwrap().status,
        AnalysisStatus::Ready
    );
    assert_eq!(
        backend.analysis(active).unwrap().status,
        AnalysisStatus::Missing
    );
    assert_eq!(
        backend.analysis(pending).unwrap().status,
        AnalysisStatus::Missing
    );
}
