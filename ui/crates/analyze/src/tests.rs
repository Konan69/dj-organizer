use std::f64::consts::TAU;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use backend::analysis::AnalysisStatus;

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
fn visual_score_keeps_the_sustained_note_under_a_drum_hit() -> Result<()> {
    let files = Fixture::new();
    let audio = files.wav("two-parts.wav", 8, 2, |t| {
        0.18 * (TAU * 440. * t).sin() + kick(t)
    });
    let score = visual::Score::read(&audio, &files.0, &[])?;
    let hit = KICK_START + 8. * PERIOD;
    let before = score.at(hit - 0.14);
    let during = score.at(hit + 0.02);
    assert!(during.drums[0] > before.drums[0] + 0.25);
    assert!(before.voices[1] > 0.5 && during.voices[1] > 0.5);
    let trail = score.attacks((hit + 0.20) as f32).collect::<Vec<_>>();
    assert!(trail[8..=11].iter().any(|v| v[0] > 0.25));
    Ok(())
}

#[test]
fn visual_score_follows_a_quiet_string_entrance_before_the_drop() -> Result<()> {
    let files = Fixture::new();
    let audio = files.wav("bow.wav", 12, 2, |t| {
        if t < 0.52 {
            return 0.;
        }
        if t < 4. {
            return 0.036 * ((t - 0.52) * 5.).min(1.) * (TAU * 415. * t).sin();
        }
        0.59 * (TAU * 990. * t).sin() + kick(t)
    });
    let score = visual::Score::read(&audio, &files.0, &[])?;
    let entry = score.notes(0.8)[16..24].iter().copied().find(|v| v[1] > 0.);
    let [age, _, _, length] = entry.expect("soft opening note missing");
    assert!((0.8 - age - 0.52).abs() < 0.09);
    assert!(length > 2.);
    Ok(())
}

#[test]
fn visual_parts_can_enter_and_leave_inside_a_phrase() -> Result<()> {
    let files = Fixture::new();
    let music = |t: f64| {
        let lead = 0.14 * (TAU * 440. * t).sin();
        let tick = if (3.25..4.25).contains(&t) {
            let dt = (t - 3.25) % 0.25;
            0.28 * (TAU * 7100. * dt).sin() * (-dt * 47.).exp()
        } else {
            0.
        };
        let sub = if t >= 6.4 {
            0.55 * (TAU * 55. * t).sin()
        } else {
            0.
        };
        lead + tick + sub
    };
    let beats = (0..24)
        .map(|i| backend::analysis::AnalysisBeat {
            time: f64::from(i) * 0.5,
            beat: (i % 4 + 1) as u8,
            bpm: 120.,
        })
        .collect::<Vec<_>>();
    for level in [1., 0.25] {
        let audio = files.wav("entrances.wav", 12, 2, |t| level * music(t));
        let score = visual::Score::read(&audio, &files.0, &beats)?;
        let count = |t| score.notes(t)[24..].iter().filter(|n| n[1] > 0.2).count();
        assert_eq!(count(3.2), 0);
        assert_eq!(count(4.1), 4);
        assert_eq!(count(7.), 0);
        assert_eq!(count(3.56), 2);
        assert!(score.motifs.iter().any(|m| (m.time - 6.4).abs() < 0.05));
    }
    Ok(())
}

#[test]
fn visual_score_recognizes_a_return_even_when_the_first_entry_is_off_grid() -> Result<()> {
    let files = Fixture::new();
    let audio = files.wav("return.wav", 24, 2, |time| {
        let section = if time >= 16.0 { time - 16.0 } else { time - 1.5 };
        if !(0.0..8.0).contains(&section) {
            return 0.0;
        }
        let note = (section * 4.0).floor();
        let frequency = 90.0 + ((note * 1.37).sin() + 1.0).powi(2) * 1100.0;
        (TAU * frequency * section).sin() * 0.6
    });
    let beats: Vec<_> = (0..48)
        .map(|i| backend::analysis::AnalysisBeat {
            time: f64::from(i) / 2.0,
            beat: (i % 4 + 1) as u8,
            bpm: 120.0,
        })
        .collect();
    let score = visual::Score::read(&audio, &files.0, &beats)?;
    let last = score.motifs.last().unwrap();
    assert!((last.source - 1.5).abs() < 0.05);
    assert!(last.similarity > 0.95);
    assert_eq!(score.at(16.0).clock[1], 32.0);
    assert_eq!(score.at(11.).from, score.at(15.).from);
    assert_ne!(score.at(16.).from, score.at(18.).from);
    assert_eq!(score.at(15.99).to, score.at(16.).from);
    Ok(())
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
    assert_eq!(report.source, source().as_str());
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
    assert!(matches!(event(), QueueEvent::Synced(Ok(false))));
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

#[test]
fn matches_noisy_excerpt_to_the_correct_library_track_and_offset() -> Result<()> {
    fn music(track: usize, time: f64) -> f64 {
        let roots = [
            [48, 53, 55, 45, 50, 47, 48],
            [51, 58, 49, 56, 53, 59, 54],
            [46, 54, 57, 47, 52, 60, 50],
        ];
        let beat = time / [0.39, 0.52, 0.61][track];
        let chord = roots[track][((beat / 3.0) as usize) % 7];
        let envelope = 0.3 + 0.7 * (-4.0 * beat.fract()).exp();
        let third = [4, 3, 4][track];
        [0, third, 7]
            .into_iter()
            .map(|interval| {
                let hz = 440.0 * 2.0_f64.powf(f64::from(chord + interval - 69) / 12.0);
                let phase = TAU * hz * time;
                0.16 * (phase.sin() + 0.4 * (2.0 * phase).sin() + 0.2 * (3.0 * phase).sin())
            })
            .sum::<f64>()
            * envelope
    }
    let fixture = Fixture::new();
    let backend = Backend::open_in_memory()?;
    let ids: Vec<_> = (0..3)
        .map(|track| {
            let path = fixture.wav(&format!("Track {}.wav", track + 1), 12, 1, |time| {
                music(track, time)
            });
            backend.register_audio_file(&path)
        })
        .collect::<Result<_>>()?;
    backend.register_audio_file(&fixture.0.join("missing.wav"))?;
    assert_eq!(index_library_fingerprints(&backend)?, 3);
    assert_eq!(index_library_fingerprints(&backend)?, 0);

    let rate = 22_050;
    let start = 4.7;
    let mut noise = 7u32;
    let excerpt: Vec<_> = (0..4 * rate)
        .map(|index| {
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            let disturbance = (2.0 * f64::from(noise) / f64::from(u32::MAX) - 1.0) * 0.06;
            (music(1, start + f64::from(index) / f64::from(rate)) + disturbance) as f32
        })
        .collect();
    let matches = match_pcm_to_library(&backend, &excerpt, rate, 3)?;
    assert_eq!(matches.len(), 3);
    assert_eq!(matches[0].track_id, ids[1], "{matches:?}");
    assert_eq!(matches[0].title, "Track 2");
    assert!((matches[0].offset_sec - start).abs() < 0.4, "{matches:?}");
    assert!(matches[0].score > 0.7, "{matches:?}");

    let mix = fixture.wav("mix.wav", 5, 1, |time| {
        if time < 1.0 {
            music(0, time)
        } else {
            music(1, start + time - 1.0)
        }
    });
    backend.learn_add_manual(
        "audio-set",
        "Set",
        None,
        Some(5),
        backend::LearnKind::Set,
        "0:01 Unknown tune",
        &[],
    )?;
    let segments = decompose_mix(
        &backend,
        "audio-set",
        &DecomposeOptions {
            audio_path: Some(mix),
            use_audio_match: true,
        },
    )?;
    assert_eq!(segments[0].matched_track_id, Some(ids[1]));
    assert!((segments[0].match_offset_sec.unwrap() - start).abs() < 0.4);

    let unlisted = fixture.wav("unlisted.wav", 12, 1, |time| {
        if time < 6.0 {
            music(0, time + 1.3)
        } else {
            music(1, time - 6.0 + start)
        }
    });
    backend.learn_add_manual("unlisted", "Set", None, None, backend::LearnKind::Set, "", &[])?;
    let segments = decompose_mix(
        &backend,
        "unlisted",
        &DecomposeOptions {
            audio_path: Some(unlisted),
            use_audio_match: true,
        },
    )?;
    assert_eq!(segments.len(), 2, "{segments:?}");
    assert_eq!(segments[0].matched_track_id, Some(ids[0]));
    assert_eq!(segments[0].end_sec, Some(6.0));
    assert_eq!(segments[1].matched_track_id, Some(ids[1]));
    assert_eq!(segments[1].start_sec, 6.0);
    assert!((segments[1].match_offset_sec.unwrap() - start).abs() < 0.4);
    assert!(segments[1].coaching_note.contains("Low/mid/high"));
    assert_eq!(backend.get_mix_decomposition("unlisted")?, segments);
    Ok(())
}

#[test]
fn reports_low_overlap_without_grading_the_mix() {
    use backend::practice::{AttemptEvent, AttemptRating};

    let event = |bar: f64, deck, kind: &str, value| AttemptEvent {
        id: 0,
        attempt_id: 1,
        time_sec: (bar - 1.0) * 2.0,
        bar: Some(bar),
        deck,
        kind: kind.into(),
        value,
        extra: None,
    };
    let mut events = [
        event(1.0, 1, "play", 1.0),
        event(1.0, 1, "eq_low", 0.55),
        event(1.0, 2, "channel_fader", 0.0),
        event(1.0, 2, "play", 1.0),
        event(5.0, 2, "eq_low", 0.55),
        event(5.0, 2, "channel_fader", 1.0),
        event(9.0, 1, "eq_low", 0.0),
        event(13.0, 1, "stop", 0.0),
    ];
    let clash = analyze_attempt_events(&events, 120.0, 16);
    assert_eq!(clash.rating, AttemptRating::Unrated);
    assert!((clash.low_clash_bars - 4.0).abs() < 0.01);
    assert_eq!(
        clash.summary,
        "Both LOW controls were up around bars 5–8. Listen for the two kicks."
    );
    assert_eq!(clash.entry_bar_offset, None);

    events[4].value = 0.0;
    let mut clean = events.to_vec();
    clean.push(event(9.0, 2, "eq_low", 0.55));
    let landed = analyze_attempt_events(&clean, 120.0, 16);
    assert_eq!(landed.rating, AttemptRating::Unrated);
    assert_eq!(landed.low_clash_bars, 0.0);
    assert!(landed.summary.is_empty());
}

#[test]
fn decomposes_saved_chapters_and_timestamped_notes_against_library() -> Result<()> {
    use backend::{LearnChapter, LearnKind};

    let backend = Backend::open_in_memory()?;
    let first = backend.register_audio_file(Path::new("/library/Turn On The Lights.wav"))?;
    let second = backend.register_audio_file(Path::new("/library/Hold On.wav"))?;
    for (track, bpm, key) in [(first, 126.0, "8A"), (second, 128.0, "9A")] {
        backend.write_analysis(
            track,
            &source(),
            &AnalysisPayload {
                bpm: Some(bpm),
                key: Some(key.into()),
                ..Default::default()
            },
        )?;
    }
    let video = backend.learn_add_manual(
        "set",
        "Club set",
        Some("DJ"),
        Some(360),
        LearnKind::Set,
        "0:01 Ignore this while chapters exist",
        &[
            LearnChapter {
                start: 120,
                title: "Hold On by Artist".into(),
            },
            LearnChapter {
                start: 0,
                title: "Fred again.. – Turn On The Lights".into(),
            },
            LearnChapter {
                start: 240,
                title: "Someone — Unreleased Dub".into(),
            },
        ],
    )?;
    let segments = decompose_mix(&backend, &video.video_id, &DecomposeOptions::default())?;
    assert_eq!(segments.len(), 3);
    assert_eq!(segments[0].matched_track_id, Some(first));
    assert_eq!(segments[0].artist, "Fred again..");
    assert_eq!(segments[0].end_sec, Some(120.0));
    assert_eq!(segments[1].matched_track_id, Some(second));
    assert_eq!(segments[1].bpm, Some(128.0));
    assert_eq!(segments[1].key_label.as_deref(), Some("9A"));
    assert!(segments[1].transition_kind.is_empty());
    assert_eq!(segments[1].transition_bars, None);
    assert_eq!(segments[2].matched_track_id, None);
    assert_eq!(segments[2].end_sec, Some(360.0));
    assert_eq!(backend.get_mix_decomposition(&video.video_id)?, segments);

    backend.learn_add_manual(
        "set",
        "Club set",
        None,
        None,
        LearnKind::Set,
        "notes\n14:20 Fred again.. - Turn On The Lights\n01:05:00 Hold On by Artist",
        &[],
    )?;
    let segments = decompose_mix(&backend, "set", &DecomposeOptions::default())?;
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].start_sec, 860.0);
    assert_eq!(segments[0].matched_track_id, Some(first));
    assert_eq!(segments[1].start_sec, 3900.0);
    assert_eq!(segments[1].matched_track_id, Some(second));
    assert_eq!(backend.get_mix_decomposition("set")?, segments);
    Ok(())
}

#[test]
fn irons_fast_quantized_beats_above_150_bpm() {
    let fps = 50.0;
    let period = 60.0 / 160.0;
    let duration = 60.0;
    let beats: Vec<f64> = (0..160)
        .map(|i| ((i as f64 * period) * fps).round() / fps)
        .collect();
    let downbeats: Vec<f64> = beats.iter().step_by(4).copied().collect();
    let accents = vec![0.1; (duration * fps) as usize + 1];
    let (grid, numbers, bpm) =
        iron_grid::fit_ironed_grid(beats, &downbeats, &accents, fps, &[], duration, period);
    assert!((bpm - 160.0).abs() < 0.05, "bpm={bpm}");
    for pair in grid.windows(2) {
        assert!((pair[1] - pair[0] - period).abs() < 0.0005);
    }
    for (index, &number) in numbers.iter().enumerate() {
        assert_eq!(number, (index % 4 + 1) as u8);
    }
}

#[test]
fn preserves_rekordbox_layers_and_makes_loudness_upgrade_optional() {
    use backend::analysis::{AnalysisBeat, AnalysisPhrase, KeySegment};
    use backend::analysis_write::CurvePayload;

    let fixture = Fixture::new();
    let path = fixture.wav("rb-track.wav", 12, 1, |time| {
        kick(time) + 0.08 * (TAU * 440.0 * time).sin()
    });
    let backend = Backend::open_in(fixture.0.join("library")).unwrap();
    let id = backend.register_audio_file(&path).unwrap();
    backend
        .write_analysis(
            id,
            &Source::Rekordbox,
            &AnalysisPayload {
                duration: Some(12.0),
                bpm: Some(140.0),
                key: Some("9A".into()),
                beats: vec![AnalysisBeat {
                    time: 0.25,
                    beat: 1,
                    bpm: 140.0,
                }],
                phrases: vec![AnalysisPhrase {
                    start: 0.0,
                    end: 12.0,
                    label: "Chorus".into(),
                    kind: 5,
                    mood: 1,
                }],
                keys: vec![KeySegment {
                    start: 0.0,
                    end: Some(12.0),
                    key: "9A".into(),
                }],
                curves: vec![
                    CurvePayload {
                        kind: "low",
                        rate: Some(150.0),
                        data: vec![12, 34, 56],
                    },
                    CurvePayload {
                        kind: "mid",
                        rate: Some(150.0),
                        data: vec![20, 30, 40],
                    },
                    CurvePayload {
                        kind: "high",
                        rate: Some(150.0),
                        data: vec![5, 10, 15],
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();

    assert!(backend.tracks_missing_analysis().unwrap().is_empty());
    assert_eq!(backend.tracks_missing_loudness().unwrap(), vec![id]);

    let loudness_report = measure_loudness_track(&backend, id).unwrap();
    assert!(loudness_report.integrated_lufs.is_some());
    assert!(backend.tracks_missing_loudness().unwrap().is_empty());

    let after_loudness = backend.analysis(id).unwrap();
    assert_eq!(after_loudness.beats.len(), 1);
    assert_eq!(after_loudness.beats[0].bpm, 140.0);
    assert_eq!(after_loudness.phrases[0].label, "Chorus");
    assert_eq!(after_loudness.keys[0].key, "9A");
    assert_eq!(after_loudness.bands.as_ref().unwrap().rate, 150.0);

    let full_report = analyze_track(&backend, id).unwrap();
    assert_eq!(full_report.engine, Some(BeatEngine::Dsp));
    let after_dsp = backend.analysis(id).unwrap();
    assert_eq!(after_dsp.beats.len(), 1);
    assert_eq!(after_dsp.beats[0].bpm, 140.0);
    assert_eq!(after_dsp.phrases[0].label, "Chorus");
    assert_eq!(after_dsp.keys[0].key, "9A");
    assert_eq!(after_dsp.bands.as_ref().unwrap().rate, 150.0);
    assert!(after_dsp.loudness.is_some());

    let mut beat_this_payload = AnalysisPayload {
        bpm: Some(128.0),
        key: Some("4B".into()),
        beats: vec![AnalysisBeat {
            time: 0.08,
            beat: 1,
            bpm: 128.0,
        }],
        phrases: vec![AnalysisPhrase {
            start: 0.0,
            end: 12.0,
            label: "Intro".into(),
            kind: 1,
            mood: 1,
        }],
        keys: vec![KeySegment {
            start: 0.0,
            end: Some(12.0),
            key: "4B".into(),
        }],
        curves: vec![
            CurvePayload {
                kind: "low",
                rate: Some(25.0),
                data: vec![1, 2],
            },
            CurvePayload {
                kind: "energy",
                rate: Some(1.0),
                data: vec![50],
            },
        ],
        ..Default::default()
    };
    preserve_rekordbox_layers(
        &mut beat_this_payload,
        BeatEngine::BeatThis,
        backend.rekordbox_layers(id).unwrap(),
    );
    assert_eq!(beat_this_payload.beats.len(), 1);
    assert_eq!(beat_this_payload.bpm, Some(128.0));
    assert!(beat_this_payload.phrases.is_empty());
    assert!(beat_this_payload.keys.is_empty());
    assert!(beat_this_payload.key.is_none());
    assert_eq!(beat_this_payload.curves.len(), 1);
    assert_eq!(beat_this_payload.curves[0].kind, "energy");
}

#[test]
fn lesson_at_a_saved_moment_uses_the_adjacent_tracks_and_survives_reopen() -> Result<()> {
    use backend::{LearnChapter, LearnKind};
    let fixture = Fixture::new();
    let b = Backend::open_in(fixture.0.clone())?;
    let a = b.register_audio_file(&fixture.wav("La Noche.wav", 2, 1, kick))?;
    let c = b.register_audio_file(&fixture.wav("Click.wav", 2, 1, kick))?;
    let chapters = [(0,"Artist - La Noche"),(164,"Other - Click"),(245,"Third - Unknown")]
        .map(|(start,title)|LearnChapter {start,title:title.into()});
    b.learn_add_manual("saved_mix","Set",None,Some(300),LearnKind::Set,"",&chapters)?;
    let passage = fixture.wav("transition.wav", 8, 2, |t| {
        if (1.0..2.0).contains(&t) { 0.0 } else { (TAU * 440.0 * t).sin() * 0.5 }
    });
    assert!(lesson::inspect(&b, "saved_mix", 170, Some((passage.clone(), 0)), false).is_err());
    let source=lesson::inspect(&b,"saved_mix",170,Some((passage,164)), false)?;
    let audio = source.audio.as_ref().unwrap();
    assert_eq!(audio.start_ms, 164000);
    assert_eq!(audio.timeline_100ms.len(), 80);
    assert_eq!(audio.timeline_100ms[15][0], -100);
    let tone = audio.timeline_100ms[5];
    assert!(tone[4] > tone[2] + 40 && tone[4] > tone[6] + 40);
    assert_eq!(tone[8], 100);
    let lesson=lesson::save(&b,"saved_mix",source,lesson::Plan {
        exercise: backend::lessons::Exercise::Echo, title: "Hold the tail".into(),
        guide: vec![backend::lessons::GuideStep {
            title: "Start".into(), instruction: "Press PLAY on deck 1".into(), until: vec![backend::lessons::Signal::Hear1],
        }],
        pair: [a,c], listen_for: "Hear the gap.".into(), try_it: "Echo the last kick.".into(),
        reflect: "Was there room for the new kick?".into(), cue_points: None, leave_gap: None,
    })?;
    assert_eq!(lesson.exercise, backend::lessons::Exercise::Echo);
    assert_eq!(lesson.matches,[Some(a),Some(c)]);
    assert_eq!(lesson.pair,Some([a,c]));
    assert_eq!(lesson.source,"La Noche → Click");
    drop(b);
    let b=Backend::open_in(fixture.0.clone())?;
    assert_eq!(b.lessons()?[0].moment,170);
    Ok(())
}

#[test]
fn nano_spec_shape_and_a4_tuning_detection() {
    // 4 seconds of A4 = 440 Hz -> cents_offset == 0
    let sr = 24_000usize;
    let tone_440: Vec<f32> = (0..sr * 4)
        .map(|i| 0.3 * (TAU * 440.0 * i as f64 / sr as f64).sin() as f32)
        .collect();
    let spec_440 = nano_spec::compute_nano_spec(&tone_440);
    assert_eq!(spec_440.t50 % 8, 0);
    assert_eq!(spec_440.t6 * 8, spec_440.t50);
    assert_eq!(spec_440.data.len(), 2 * nano_spec::N_FREQ * spec_440.t50);
    assert!((spec_440.a4_hz - 440.0).abs() < 1.5, "got {}", spec_440.a4_hz);
    assert!(spec_440.cents_offset.abs() <= 5, "got {}", spec_440.cents_offset);

    // 4 seconds of A4 = 432 Hz -> cents_offset ≈ -32¢
    let tone_432: Vec<f32> = (0..sr * 4)
        .map(|i| 0.3 * (TAU * 432.0 * i as f64 / sr as f64).sin() as f32)
        .collect();
    let spec_432 = nano_spec::compute_nano_spec(&tone_432);
    assert!((spec_432.a4_hz - 432.0).abs() < 2.0, "got {}", spec_432.a4_hz);
    assert!(
        (-38..=-24).contains(&spec_432.cents_offset),
        "expected ~-32c, got {}",
        spec_432.cents_offset
    );
}

#[test]
fn preserve_rekordbox_layers_lets_trackbrain_nano_upgrade_beats_phrases_and_keys() {
    use backend::analysis::{AnalysisBeat, AnalysisPhrase, KeySegment};
    use backend::analysis_write::CurvePayload;
    let mut payload = AnalysisPayload {
        bpm: Some(128.0),
        key: Some("8A".into()),
        beats: vec![AnalysisBeat {
            time: 0.1,
            beat: 1,
            bpm: 128.0,
        }],
        phrases: vec![AnalysisPhrase {
            start: 0.0,
            end: 32.0,
            label: "Intro".into(),
            kind: 1,
            mood: 1,
        }],
        keys: vec![KeySegment {
            start: 0.0,
            end: Some(180.0),
            key: "8A".into(),
        }],
        curves: vec![
            CurvePayload {
                kind: "low",
                rate: Some(25.0),
                data: vec![1, 2],
            },
            CurvePayload {
                kind: "energy",
                rate: Some(1.0),
                data: vec![80],
            },
        ],
        ..Default::default()
    };
    preserve_rekordbox_layers(
        &mut payload,
        BeatEngine::TrackBrainNano,
        backend::analysis_write::RekordboxLayers {
            beats: true,
            phrases: true,
            key: true,
            curves: true,
        },
    );
    assert_eq!(payload.beats.len(), 1);
    assert_eq!(payload.phrases.len(), 1);
    assert_eq!(payload.keys.len(), 1);
    assert_eq!(payload.key.as_deref(), Some("8A"));
    assert_eq!(payload.curves.len(), 1);
    assert_eq!(payload.curves[0].kind, "energy");
}

#[test]
fn real_onnx_end_to_end_when_env_configured() -> Result<()> {
    if let (Ok(models_dir), Ok(audio_path)) = (
        std::env::var("HEADROOM_E2E_MODELS_DIR"),
        std::env::var("HEADROOM_E2E_AUDIO"),
    ) {
        let mdir = Path::new(&models_dir);
        let apath = Path::new(&audio_path);
        if mdir.join("trackbrain_nano_fp16.onnx").is_file() {
            let t0 = std::time::Instant::now();
            let res = analyze_file(apath, mdir)?;
            let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(res.engine, BeatEngine::TrackBrainNano);
            let tb = res.payload.track_brain.as_ref().expect("track_brain meta");
            assert!(!res.payload.beats.is_empty());
            assert!(!res.payload.phrases.is_empty());
            assert!((1.0..=10.0).contains(&tb.energy_1_10));
            assert_eq!(tb.match_out.len(), 256);
            assert_eq!(tb.match_in.len(), 256);
            eprintln!(
                "RUST TRACKBRAIN-NANO E2E: {:.1} ms | BPM={:.2} | Key={} (alt={:?}) | E={:.1}/10 | Phrases={} | Cues={}",
                dt_ms,
                res.payload.bpm.unwrap_or(0.0),
                tb.primary_camelot,
                tb.second_camelot,
                tb.energy_1_10,
                res.payload.phrases.len(),
                tb.magic_cues.len(),
            );
        }
        if mdir.join("neuralmix_dj_4stem_fp16.onnx").is_file()
            && std::env::var("HEADROOM_E2E_STEMS").as_deref() == Ok("1")
        {
            let t0 = std::time::Instant::now();
            let stems = stems::separate_file(apath, mdir, 0.25)?;
            let dt = t0.elapsed().as_secs_f64();
            assert_eq!(stems.sample_rate, 44_100);
            assert!(!stems.bass.is_empty());
            let rms = |buf: &[[f32; 2]]| -> f32 {
                let s: f64 = buf
                    .iter()
                    .map(|[l, r]| f64::from(*l) * f64::from(*l) + f64::from(*r) * f64::from(*r))
                    .sum();
                (s / (2.0 * buf.len().max(1) as f64)).sqrt() as f32
            };
            let bass_db = 20.0 * (rms(&stems.bass) + 1e-9).log10();
            let drums_db = 20.0 * (rms(&stems.drums) + 1e-9).log10();
            let harm_db = 20.0 * (rms(&stems.harmonic) + 1e-9).log10();
            let voc_db = 20.0 * (rms(&stems.vocals) + 1e-9).log10();
            eprintln!(
                "RUST NEURALMIX-4STEM E2E: {:.2}s | bass={:.1}dB drums={:.1}dB harm={:.1}dB voc={:.1}dB",
                dt, bass_db, drums_db, harm_db, voc_db
            );
            assert!(bass_db > -45.0, "bass collapsed: {bass_db} dB");
        }
    }
    Ok(())
}
