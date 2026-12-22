use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::f32::consts::TAU;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

struct CountAlloc;

thread_local! {
    static ALLOCATION_COUNT: Cell<Option<usize>> = const { Cell::new(None) };
}

fn count_allocation() {
    let _ = ALLOCATION_COUNT.try_with(|count| {
        if let Some(value) = count.get() {
            count.set(Some(value + 1));
        }
    });
}

unsafe impl GlobalAlloc for CountAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        count_allocation();
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count_allocation();
        unsafe { System.realloc(ptr, layout, size) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count_allocation();
        unsafe { System.alloc_zeroed(layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAlloc = CountAlloc;

fn tone(hz: f32, frames: usize) -> Vec<[f32; 2]> {
    (0..frames)
        .map(|i| {
            let sample = 0.25 * (TAU * hz * i as f32 / DEFAULT_SAMPLE_RATE as f32).sin();
            [sample, -sample]
        })
        .collect()
}

fn amplitude(samples: &[[f32; 4]], channel: usize, hz: f32) -> f32 {
    let (sin, cos) = samples
        .iter()
        .enumerate()
        .fold((0.0, 0.0), |(sin, cos), (i, frame)| {
            let phase = TAU * hz * i as f32 / DEFAULT_SAMPLE_RATE as f32;
            (
                sin + frame[channel] * phase.sin(),
                cos + frame[channel] * phase.cos(),
            )
        });
    2.0 * sin.hypot(cos) / samples.len() as f32
}

#[test]
fn four_channel_output_isolates_master_and_pre_fader_cue() {
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    for (deck, hz) in [(Deck::One, 440.0), (Deck::Two, 1000.0)] {
        engine.load_pcm(deck, TrackId::default(), tone(hz, 48_000), 120.0);
        engine.set_playing(deck, true);
    }
    engine.set_fader(Deck::Two, 0.0);
    engine.set_headphone_cue(Deck::Two, true);
    engine.set_headphone_mix(0.0);

    let mut samples = vec![[0.0; 4]; 24_000];
    mixer.render_4ch(samples.as_flattened_mut());
    let steady = &samples[4800..];
    for channel in 0..4 {
        let (audible, muted) = if channel < 2 {
            (440.0, 1000.0)
        } else {
            (1000.0, 440.0)
        };
        assert!(amplitude(steady, channel, audible) > 0.12);
        assert!(amplitude(steady, channel, muted) < 0.001);
    }

    engine.set_headphone_mix(1.0);
    engine.apply_flx4(Flx4Event::HeadphoneLevel { value: 1.0 });
    mixer.render_4ch(samples.as_flattened_mut());
    assert!(samples.iter().all(|frame| frame[..2] == frame[2..]));
}

#[test]
fn jumping_back_eight_bars_uses_bpm_and_clamps_at_the_start() {
    let (mut engine, _) = LiveDeckEngine::offline();
    engine.load_pcm(
        Deck::One,
        TrackId::default(),
        vec![[0.0; 2]; 48_000 * 32],
        120.0,
    );
    engine.seek(Deck::One, 24.0);
    engine.jump_bars(Deck::One, -8);
    assert_eq!(engine.snapshot().decks[0].position_sec, 8.0);
    engine.jump_bars(Deck::One, -8);
    assert_eq!(engine.snapshot().decks[0].position_sec, 0.0);
}

#[test]
fn loop_wraps_during_render_and_mixer_controls_preserve_playhead() {
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    engine.load_pcm(
        Deck::One,
        TrackId::default(),
        tone(440.0, 48_000 * 4),
        120.0,
    );
    engine.seek(Deck::One, 0.25);
    engine.set_loop_bars(Deck::One, 1, true);
    engine.set_playing(Deck::One, true);
    let mut output = vec![0.0; 48_000 * 3 * 4];
    mixer.render_4ch(&mut output);
    let deck = engine.snapshot().decks[0];
    assert_eq!(deck.loop_range, Some((0.25, 2.25)));
    assert_eq!(deck.position_sec, 1.25);
    assert!(deck.playing);
    engine.set_crossfader(0.1);
    mixer.render_stereo(&mut [0.0; 48_000 * 2]);
    assert_eq!(engine.snapshot().decks[0].position_sec, 0.25);
}

#[test]
fn flx4_controls_change_the_engine_and_return_led_feedback() {
    let (mut engine, _) = LiveDeckEngine::offline();
    let deck = Deck::Two;
    engine.load_pcm(Deck::One, TrackId::default(), tone(440.0, 4800), 120.0);
    engine.load_pcm(deck, TrackId::default(), tone(1000.0, 4800), 100.0);
    assert_eq!(
        engine.apply_flx4(Flx4Event::PlayPause {
            deck,
            pressed: true
        }),
        [Flx4Led::Play { deck, on: true }]
    );
    assert!(
        engine
            .apply_flx4(Flx4Event::PlayPause {
                deck,
                pressed: false
            })
            .is_empty()
    );
    assert_eq!(
        engine.apply_flx4(Flx4Event::BeatSync {
            deck,
            pressed: true
        }),
        [Flx4Led::BeatSync { deck, on: true }]
    );
    assert_eq!(
        engine.apply_flx4(Flx4Event::HeadphoneCue {
            deck,
            pressed: true
        }),
        [Flx4Led::HeadphoneCue { deck, on: true }]
    );
    engine.apply_flx4(Flx4Event::Eq {
        deck,
        band: EqBand::Low,
        value: 0.8,
    });
    engine.apply_flx4(Flx4Event::ChannelFader { deck, value: 0.0 });
    let before_cue = engine.snapshot().decks[1];
    assert!(before_cue.playing && before_cue.sync_enabled && before_cue.headphone_cue);
    assert_eq!(before_cue.rate, 1.2);
    assert_eq!(before_cue.eq, [0.8, 0.5, 0.5]);
    assert_eq!(before_cue.fader, 0.0);
    assert_eq!(
        engine.apply_flx4(Flx4Event::Cue {
            deck,
            pressed: true
        }),
        [
            Flx4Led::Cue { deck, on: true },
            Flx4Led::Play { deck, on: false }
        ]
    );
    assert!(!engine.snapshot().decks[1].playing);
}

#[test]
fn capture_writes_48_khz_pcm_and_load_deck_decodes_it() {
    static SEQUENCE: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "headroom-live-capture-{}-{}.wav",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    engine.start_capture();
    mixer.render_stereo(&mut [0.0; 128]);
    assert!(engine.stop_capture_to_wav(&path).is_err());
    assert!(!path.exists());
    engine.load_pcm(Deck::One, TrackId::default(), tone(440.0, 4800), 120.0);
    engine.set_playing(Deck::One, true);
    engine.start_capture();
    let mut output = vec![0.0; 4800 * 2];
    mixer.render_stereo(&mut output);
    assert_eq!(engine.stop_capture_to_wav(&path).unwrap(), 0.1);
    let bytes = std::fs::read(&path).unwrap();
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..16], b"WAVEfmt ");
    assert_eq!(&bytes[20..24], &[1, 0, 2, 0]);
    assert_eq!(&bytes[24..28], &48_000_u32.to_le_bytes());
    assert_eq!(&bytes[34..36], &16_u16.to_le_bytes());
    assert_eq!(&bytes[36..40], b"data");
    assert_eq!(&bytes[40..44], &(4800_u32 * 4).to_le_bytes());
    assert_eq!(bytes.len(), 44 + 4800 * 4);
    assert!(bytes[44..].iter().any(|&byte| byte != 0));

    let deck = Deck::Two;
    engine
        .load_deck(
            deck,
            LiveTrackLoad {
                track_id: TrackId::default(),
                path: path.clone(),
                bpm: Some(120.0),
                duration_sec: 0.1,
                cue_sec: 0.01,
                gain_linear: 1.0,
            },
        )
        .unwrap();
    std::fs::remove_file(&path).unwrap();
    engine.set_crossfader(1.0);
    engine.set_playing(deck, true);
    mixer.render_stereo(&mut output);
    assert_eq!(
        (
            engine.snapshot().decks[1].duration_sec,
            engine.snapshot().decks[1].position_sec
        ),
        (0.1, 0.1)
    );
    assert!(output.iter().any(|sample| sample.abs() > 0.09));
}

#[test]
fn rendering_never_allocates_while_activating_decks_seek_sync_or_capture() {
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    engine.load_pcm(Deck::One, TrackId::default(), tone(440.0, 48_000), 120.0);
    engine.load_pcm(Deck::Two, TrackId::default(), tone(1000.0, 48_000), 110.0);
    engine.set_playing(Deck::One, true);
    engine.set_playing(Deck::Two, true);
    engine.set_sync(Deck::Two, true);
    engine.set_echo(Deck::Two, true);
    engine.set_cfx(Deck::One, 0.3);
    engine.start_capture();
    let mut output = [0.0; 2048 * 4];
    ALLOCATION_COUNT.set(Some(0));
    mixer.render_4ch(&mut output);
    let first = ALLOCATION_COUNT.replace(None);
    engine.seek(Deck::Two, 0.25);
    ALLOCATION_COUNT.set(Some(0));
    mixer.render_stereo(&mut output);
    let after_seek = ALLOCATION_COUNT.replace(None);
    assert_eq!((first, after_seek), (Some(0), Some(0)));
    assert!(output.iter().any(|sample| sample.abs() > 0.1));
}

#[test]
fn neural_mix_4stem_and_key_match_render_without_allocations() {
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    let n = 48_000;
    let bass = tone(110.0, n);
    let drums = vec![[0.0; 2]; n];
    let harmonic = tone(330.0, n);
    let vocals = tone(880.0, n);
    let mix_pcm: Vec<[f32; 2]> = (0..n)
        .map(|i| {
            [
                bass[i][0] + harmonic[i][0] + vocals[i][0],
                bass[i][1] + harmonic[i][1] + vocals[i][1],
            ]
        })
        .collect();
    engine.load_pcm(Deck::One, 42, mix_pcm, 128.0);
    engine.set_deck_stems(Deck::One, 42, DEFAULT_SAMPLE_RATE, [bass, drums, harmonic, vocals]);
    engine.set_playing(Deck::One, true);
    engine.set_crossfader(0.0);
    // Mute bass (0) and harmonic (2) -> only 880 Hz vocals remain!
    engine.toggle_stem_mute(Deck::One, 0);
    engine.toggle_stem_mute(Deck::One, 2);

    let mut samples = vec![[0.0; 4]; 24_000];
    ALLOCATION_COUNT.set(Some(0));
    mixer.render_4ch(samples.as_flattened_mut());
    let stem_allocs = ALLOCATION_COUNT.replace(None);
    assert_eq!(stem_allocs, Some(0));
    let steady = &samples[4800..];
    assert!(amplitude(steady, 0, 880.0) > 0.10, "vocals should survive");
    assert!(amplitude(steady, 0, 110.0) < 0.005, "muted bass should vanish");
    assert!(amplitude(steady, 0, 330.0) < 0.005, "muted harmonic should vanish");

    // Engage 1-click Key Match (+2 semitones) and prove zero render allocations!
    engine.set_key_shift(Deck::One, 2.0);
    let mut shifted = [0.0; 4096 * 2];
    ALLOCATION_COUNT.set(Some(0));
    mixer.render_stereo(&mut shifted);
    let shift_allocs = ALLOCATION_COUNT.replace(None);
    assert_eq!(shift_allocs, Some(0));
    assert!(shifted.iter().any(|s| s.abs() > 0.05));
}

#[test]
fn decks_redesign_dsp_controls_sync_loops_cues_and_echo_work_zero_alloc() {
    let (mut engine, mut mixer) = LiveDeckEngine::offline();
    engine.load_pcm(Deck::One, 1, tone(440.0, 48_000 * 4), 150.0);
    engine.load_pcm(Deck::Two, 2, tone(880.0, 48_000 * 4), 75.0);

    // Half/double tempo sync: 75 BPM synced to 150 BPM folds to 1.0x (not 2.0x)
    engine.set_sync(Deck::Two, true);
    assert!((engine.snapshot().decks[1].rate - 1.0).abs() < 1e-4);

    // Tempo range auto-widens when syncing 128 -> 150 (+17.2% exceeds default ±10%)
    engine.set_deck_bpm(Deck::Two, 128.0);
    let d2 = engine.snapshot().decks[1];
    assert!((d2.rate - 150.0 / 128.0).abs() < 1e-4);
    assert!(d2.tempo_range >= 25.0);

    // Manual pitch disables sync and respects tempo range
    engine.set_tempo_range(Deck::Two, 16.0);
    engine.set_pitch(Deck::Two, 0.5);
    let d2 = engine.snapshot().decks[1];
    assert!(!d2.sync_enabled);
    assert!((d2.pitch_percent - 8.0).abs() < 1e-3);

    // Key lock toggle & ±12 semitone clamp
    engine.set_key_lock(Deck::One, false);
    assert!(!engine.snapshot().decks[0].key_lock);
    engine.set_key_shift(Deck::One, 14.0);
    assert_eq!(engine.snapshot().decks[0].key_shift_semitones, 12.0);
    engine.set_key_shift(Deck::One, -12.0);
    assert_eq!(engine.snapshot().decks[0].key_shift_semitones, -12.0);

    // Fractional loops (0.5 beat) + halve/double + pending loop-in/out
    engine.seek(Deck::One, 0.5);
    engine.set_loop_beats(Deck::One, 0.5, true);
    let d1 = engine.snapshot().decks[0];
    assert_eq!(d1.loop_beats, 0.5);
    assert!(d1.loop_active);
    let expected_end = 0.5 + 0.5 * 60.0 / 150.0;
    assert!((d1.loop_range.unwrap().1 - expected_end).abs() < 1e-6);
    engine.halve_loop(Deck::One);
    assert_eq!(engine.snapshot().decks[0].loop_beats, 0.25);
    engine.double_loop(Deck::One);
    assert_eq!(engine.snapshot().decks[0].loop_beats, 0.5);
    engine.set_loop_in(Deck::One);
    assert!(engine.snapshot().decks[0].loop_pending_in.is_some());
    engine.seek(Deck::One, 1.5);
    engine.set_loop_out(Deck::One);
    assert!(engine.snapshot().decks[0].loop_pending_in.is_none());
    assert!(engine.snapshot().decks[0].loop_active);

    // Cue set / jump / cdj_cue / hot-cue clear
    engine.seek(Deck::Two, 1.25);
    engine.cdj_cue(Deck::Two); // paused -> sets cue
    assert!((engine.snapshot().decks[1].cue_sec - 1.25).abs() < 1e-6);
    engine.set_hot_cue(Deck::Two, 3, 2.0);
    assert_eq!(engine.snapshot().decks[1].hot_cues[3], Some(2.0));
    engine.clear_hot_cue(Deck::Two, 3);
    assert_eq!(engine.snapshot().decks[1].hot_cues[3], None);

    // Continuous echo_level + trim render with 0 allocations
    engine.set_trim(Deck::One, 0.6);
    engine.set_echo_level(Deck::One, 0.45);
    engine.set_playing(Deck::One, true);
    engine.set_playing(Deck::Two, true);
    let mut buf = [0.0; 2048 * 4];
    ALLOCATION_COUNT.set(Some(0));
    mixer.render_4ch(&mut buf);
    assert_eq!(ALLOCATION_COUNT.replace(None), Some(0));
}
