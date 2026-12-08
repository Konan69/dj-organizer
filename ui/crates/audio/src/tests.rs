use std::f32::consts::TAU;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use dj_backend::prep::Preset;

use super::*;
use crate::echo::Echo;
use crate::eq::Isolator;
use crate::limiter::Limiter;
use crate::stretch::Stretch;

fn sine(hz: f32, frame: usize, rate: u32) -> f32 {
    (TAU * hz * (frame as f32 / rate as f32)).sin()
}

fn rms(samples: impl Iterator<Item = f32>, count: usize) -> f32 {
    (samples.map(|value| value * value).sum::<f32>() / count as f32).sqrt()
}

#[test]
fn isolator_sums_flat_and_cuts_bass() {
    for hz in [
        20.0, 80.0, 250.0, 800.0, 2_500.0, 5_000.0, 15_000.0, 20_000.0,
    ] {
        for bass in [0.0, 1.0] {
            let mut eq = Isolator::new(DEFAULT_SAMPLE_RATE);
            let samples = (0..24_000).map(|frame| {
                let input = sine(hz, frame, DEFAULT_SAMPLE_RATE);
                eq.process([input, -input], [bass, 1.0, 1.0])[0]
            });
            let db = 20.0 * (rms(samples.skip(12_000), 12_000) * 2.0_f32.sqrt()).log10();
            if bass == 1.0 || hz == 5_000.0 {
                assert!(db.abs() < 0.1, "{hz} Hz at gain {bass}: {db} dB");
            } else if hz == 80.0 {
                assert!(db < -24.0, "{db} dB");
            }
        }
    }
}

#[test]
fn echo_delays_stereo_and_removes_low_frequency_feedback() {
    let mut echo = Echo::new(DEFAULT_SAMPLE_RATE);
    echo.set_beat(0.2);
    for _ in 0..2_400 {
        echo.process([0.0; 2], 1.0);
    }
    assert_eq!(echo.process([0.8, -0.4], 1.0), [0.0; 2]);
    for _ in 1..7_200 {
        assert_eq!(echo.process([0.0; 2], 0.0), [0.0; 2]);
    }
    let first = echo.process([0.0; 2], 0.0);
    assert!(first[0] > 0.79 && first[1] < -0.39);
    for _ in 1..7_200 {
        echo.process([0.0; 2], 0.0);
    }
    let second = echo.process([0.0; 2], 0.0);
    assert!((0.42..0.45).contains(&(second[0] / first[0])));
    assert!((second[0] + 2.0 * second[1]).abs() < 1e-6);

    let feedback_ratio = |hz| {
        let mut echo = Echo::new(DEFAULT_SAMPLE_RATE);
        echo.set_beat(0.8);
        for _ in 0..2_400 {
            echo.process([0.0; 2], 1.0);
        }
        for frame in 0..9_600 {
            echo.process([sine(hz, frame, DEFAULT_SAMPLE_RATE), 0.0], 1.0);
        }
        let output: Vec<_> = (9_600..67_200)
            .map(|_| echo.process([0.0; 2], 0.0)[0])
            .collect();
        let level = |start: usize| rms(output[start..start + 4_800].iter().copied(), 4_800);
        level(50_400) / level(21_600)
    };
    assert!(feedback_ratio(40.0) < 0.13);
    assert!(feedback_ratio(1_000.0) > 0.4);
}

#[test]
fn limiter_preserves_quiet_audio_and_sanitizes_overload() {
    assert_eq!(Limiter::process([0.5, -0.5]), [0.5, -0.5]);
    let [left, right] = Limiter::process([1.1, -1.4]);
    assert!((0.891_25..1.0).contains(&left));
    assert!((-1.0..-left).contains(&right));
    assert_eq!(Limiter::process([f32::NAN, f32::INFINITY]), [0.0; 2]);
}

#[test]
fn stretch_bypasses_unity_and_changes_duration_without_shifting_pitch() {
    let mut unity = Stretch::new(DEFAULT_SAMPLE_RATE, 1.0);
    let start = [0.1, -0.2, 0.3, -0.4];
    assert_eq!(unity.process(&start, &mut []), &start);
    let input: Vec<_> = (0..51_840)
        .flat_map(|frame| {
            [
                sine(440.0, frame, DEFAULT_SAMPLE_RATE),
                sine(660.0, frame, DEFAULT_SAMPLE_RATE),
            ]
        })
        .collect();
    let mut stretch = Stretch::new(DEFAULT_SAMPLE_RATE, 1.08);
    let mut output = vec![0.0; 96_000];
    let output = stretch.process(&input, &mut output);
    assert_eq!((input.len() as f64 / output.len() as f64), 1.08);
    for (channel, hz) in [440, 660].into_iter().enumerate() {
        let crossings = output[24_000..72_000]
            .chunks_exact(2)
            .map(|frame| frame[channel])
            .zip(
                output[24_002..72_002]
                    .chunks_exact(2)
                    .map(|frame| frame[channel]),
            )
            .filter(|&(first, next)| first <= 0.0 && next > 0.0)
            .count();
        assert!(crossings.abs_diff(hz / 2) <= 2, "{crossings}");
    }
}

struct Fixtures(PathBuf);

impl Fixtures {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "dj-audio-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }

    fn clip(&self, name: &str, rate: u32, start: f64, end: f64, tones: [f32; 2]) -> ClipPlan {
        let path = self.0.join(name);
        let data_bytes = rate * 4;
        let mut wave = b"RIFF".to_vec();
        wave.extend((36 + data_bytes).to_le_bytes());
        wave.extend(b"WAVEfmt ");
        wave.extend(16_u32.to_le_bytes());
        wave.extend(1_u16.to_le_bytes());
        wave.extend(2_u16.to_le_bytes());
        wave.extend(rate.to_le_bytes());
        wave.extend((rate * 4).to_le_bytes());
        wave.extend(4_u16.to_le_bytes());
        wave.extend(16_u16.to_le_bytes());
        wave.extend(b"data");
        wave.extend(data_bytes.to_le_bytes());
        for frame in 0..rate as usize {
            for hz in tones {
                wave.extend(((sine(hz, frame, rate) * 4_000.0) as i16).to_le_bytes());
            }
        }
        fs::write(&path, wave).unwrap();
        ClipPlan {
            track: TrackId::default(),
            path,
            start,
            end,
            source_start: 0.0,
            rate: 1.0,
            bpm: None,
            gain: AutoGain::UNITY,
        }
    }
}

impl Drop for Fixtures {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn render(mixer: &mut Mixer, frames: usize) -> Vec<f32> {
    let mut samples = vec![0.0; frames * 2];
    for block in samples.chunks_mut(512) {
        mixer.render_block(&mut []);
        let deadline = Instant::now() + Duration::from_secs(3);
        while mixer.buffered() < block.len() / 2 {
            assert!(Instant::now() < deadline, "decoder did not fill mixer");
            mixer.render_block(&mut []);
            thread::yield_now();
        }
        mixer.render_block(block);
    }
    samples
}

fn level(samples: &[f32], start: f64, end: f64, channel: usize) -> f32 {
    let (first, end) = (to_frame(start) as usize, to_frame(end) as usize);
    rms(
        samples[first * 2 + channel..end * 2]
            .iter()
            .copied()
            .step_by(2),
        end - first,
    )
}

fn tone(samples: &[f32], start: f64, end: f64, hz: f32) -> f32 {
    let (first, end) = (to_frame(start) as usize, to_frame(end) as usize);
    let mut sum = [0.0_f32; 2];
    for frame in first..end {
        let phase = TAU * hz * (frame as f32 / DEFAULT_SAMPLE_RATE as f32);
        sum[0] += samples[frame * 2] * phase.sin();
        sum[1] += samples[frame * 2] * phase.cos();
    }
    sum[0].hypot(sum[1]) * 2.0 / (end - first) as f32
}

#[test]
fn offline_mixer_renders_bass_swap_echo_gain_seek_and_gapless_loop() {
    let files = Fixtures::new();
    let mut outgoing = files.clip("out.wav", 44_100, 0.0, 0.8, [80.0, 4_000.0]);
    outgoing.gain = AutoGain {
        gain_linear: 0.5,
        ..AutoGain::UNITY
    };
    let mut incoming = files.clip("in.wav", 48_000, 0.4, 1.3, [140.0, 0.0]);
    incoming.rate = 1.08;
    let (_, eq, _) = Preset::BassSwap.spec();
    let mut plan = MixPlan {
        clips: vec![outgoing, incoming],
        transitions: vec![TransitionPlan {
            start: 0.4,
            end: 0.8,
            beat_sec: 0.2,
            eq,
            fx: None,
            outgoing: 0,
            incoming: 1,
        }],
        ..MixPlan::default()
    };
    let (mut engine, mut mixer) = StudioEngine::offline();
    engine.load(plan.clone());
    engine.play(0.0);
    let dry = render(&mut mixer, to_frame(0.95) as usize);
    assert!(tone(&dry, 0.45, 0.55, 80.0) > 0.08);
    assert!(tone(&dry, 0.65, 0.75, 80.0) < 0.015);
    assert!(tone(&dry, 0.45, 0.55, 140.0) < 0.015);
    assert!(tone(&dry, 0.65, 0.75, 140.0) > 0.08);

    plan.auto_gain = true;
    plan.transitions[0].fx = Some(Fx::Echo);
    plan.loop_range = Some((0.94, 1.04));
    engine.load(plan);
    engine.play(0.0);
    let wet = render(&mut mixer, to_frame(0.95) as usize);
    let gain_ratio = level(&wet, 0.1, 0.2, 1) / level(&dry, 0.1, 0.2, 1);
    assert!((0.49..0.51).contains(&gain_ratio));
    assert!(level(&dry, 0.85, 0.92, 1) < 1e-6);
    assert!(level(&wet, 0.85, 0.92, 1) > 0.025);

    engine.seek(0.99);
    let looped = render(&mut mixer, to_frame(0.09) as usize);
    assert!((looped[0] - wet[wet.len() - 2]).abs() < 0.002);
    assert!(
        looped[0..to_frame(0.004) as usize * 2]
            .iter()
            .all(|x| x.abs() < 0.13)
    );
    assert!(level(&looped, 0.053, 0.057, 0) > 0.06);
    assert!((engine.position() - 0.975).abs() < 1e-6);

    engine.pause();
    let fade = render(&mut mixer, 512);
    assert_eq!(fade[fade.len() - 2..], [0.0; 2]);
    assert!(!engine.playing());
    assert!(engine.issue().is_none());
}

#[cfg(target_os = "linux")]
#[test]
fn live_engine_advances_position_and_reports_file_errors() {
    let files = Fixtures::new();
    let clip = files.clip("missing.wav", 48_000, 0.0, 1.0, [150.0, 200.0]);
    fs::remove_file(&clip.path).unwrap();
    let mut engine = StudioEngine::default();
    engine.load(MixPlan {
        clips: vec![clip],
        ..MixPlan::default()
    });
    engine.play(0.1);
    let deadline = Instant::now() + Duration::from_secs(3);
    while engine.position() < 0.15 || engine.issue().is_none() {
        assert!(
            Instant::now() < deadline,
            "live output or decoder did not advance"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert!(engine.issue().unwrap().contains("missing.wav"));
}
