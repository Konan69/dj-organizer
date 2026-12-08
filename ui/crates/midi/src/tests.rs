use super::*;

#[test]
fn buttons_and_pad_leds_roundtrip_on_both_decks() {
    let mut parser = Flx4Parser::new();
    for (deck, status, pad_status) in [(Deck::One, 0x90, 0x97), (Deck::Two, 0x91, 0x99)] {
        for (on, velocity) in [(true, 0x7f), (false, 0)] {
            for (note, led, event) in [
                (
                    0x0b,
                    Flx4Led::Play { deck, on },
                    Flx4Event::PlayPause { deck, pressed: on },
                ),
                (
                    0x0c,
                    Flx4Led::Cue { deck, on },
                    Flx4Event::Cue { deck, pressed: on },
                ),
                (
                    0x58,
                    Flx4Led::BeatSync { deck, on },
                    Flx4Event::BeatSync { deck, pressed: on },
                ),
                (
                    0x54,
                    Flx4Led::HeadphoneCue { deck, on },
                    Flx4Event::HeadphoneCue { deck, pressed: on },
                ),
                (
                    0x14,
                    Flx4Led::LoopActive { deck, on },
                    Flx4Event::LoopToggle { deck, pressed: on },
                ),
            ] {
                let packet = Flx4Parser::encode_led(led);
                assert_eq!(packet, [status, note, velocity]);
                assert_eq!(parser.parse(&packet), Some(event));
                if !on {
                    assert_eq!(parser.parse(&[status - 0x10, note, 0x7f]), Some(event));
                }
            }
            for (mode, base) in [
                (PadMode::HotCue, 0),
                (PadMode::BeatLoop, 0x60),
                (PadMode::BeatJump, 0x20),
                (PadMode::Sampler, 0x30),
            ] {
                for index in 0..8 {
                    let packet = Flx4Parser::encode_led(Flx4Led::Pad {
                        deck,
                        mode,
                        index,
                        on,
                    });
                    assert_eq!(packet, [pad_status, base + index, velocity]);
                    assert_eq!(
                        parser.parse(&packet),
                        Some(Flx4Event::Pad {
                            deck,
                            mode,
                            index,
                            pressed: on
                        })
                    );
                }
            }
        }
    }
    assert_eq!(
        Flx4Parser::encode_led(Flx4Led::MasterCue { on: true }),
        [0x96, 0x63, 0x7f]
    );
    assert_eq!(
        Flx4Parser::encode_led(Flx4Led::BeatFx { on: false }),
        [0x94, 0x47, 0]
    );
}

#[test]
fn continuous_controls_combine_both_bytes_and_jog_is_centered() {
    let mut parser = Flx4Parser::new();
    let value = 8193.0 / 16383.0;
    for (status, cc, event) in [
        (
            0xb0,
            0x07,
            Flx4Event::Eq {
                deck: Deck::One,
                band: EqBand::High,
                value,
            },
        ),
        (
            0xb1,
            0x0b,
            Flx4Event::Eq {
                deck: Deck::Two,
                band: EqBand::Mid,
                value,
            },
        ),
        (
            0xb1,
            0x0f,
            Flx4Event::Eq {
                deck: Deck::Two,
                band: EqBand::Low,
                value,
            },
        ),
        (
            0xb1,
            0x13,
            Flx4Event::ChannelFader {
                deck: Deck::Two,
                value,
            },
        ),
        (0xb6, 0x1f, Flx4Event::Crossfader { value }),
        (
            0xb1,
            0x00,
            Flx4Event::TempoFader {
                deck: Deck::Two,
                value: 2.0 * value - 1.0,
            },
        ),
        (
            0xb6,
            0x18,
            Flx4Event::Cfx {
                deck: Deck::Two,
                value,
            },
        ),
        (0xb4, 0x02, Flx4Event::BeatFxLevel { value }),
    ] {
        assert!(parser.parse(&[status, cc, 64]).is_some());
        assert_eq!(parser.parse(&[status, cc + 0x20, 1]), Some(event));
    }
    assert_eq!(
        parser.parse(&[0xb0, 0x00, 127]),
        Some(Flx4Event::TempoFader {
            deck: Deck::One,
            value: 1.0
        })
    );
    assert_eq!(
        parser.parse(&[0x90, 0x36, 0x7f]),
        Some(Flx4Event::JogTouch {
            deck: Deck::One,
            touched: true
        })
    );
    assert_eq!(
        parser.parse(&[0xb0, 0x21, 0x41]),
        Some(Flx4Event::JogTurn {
            deck: Deck::One,
            delta: 1,
            touched: true
        })
    );
    assert_eq!(
        parser.parse(&[0xb1, 0x23, 0x3f]),
        Some(Flx4Event::JogTurn {
            deck: Deck::Two,
            delta: -1,
            touched: false
        })
    );
    assert_eq!(parser.parse(&[0xb0, 0x22, 0x40]), None);
    assert_eq!(
        parser.parse(&[0xb6, 0x40, 0x01]),
        Some(Flx4Event::BrowseEncoder { delta: 1 })
    );
    assert_eq!(
        parser.parse(&[0xb6, 0x40, 0x7f]),
        Some(Flx4Event::BrowseEncoder { delta: -1 })
    );
}

#[test]
fn bridge_delivers_injected_events_and_records_led_feedback() {
    let mut bridge = Flx4Bridge::new();
    let play = Flx4Event::PlayPause {
        deck: Deck::Two,
        pressed: true,
    };
    let cue = Flx4Event::MasterCue { pressed: true };
    let led = Flx4Led::Play {
        deck: Deck::Two,
        on: true,
    };
    assert_eq!(bridge.inject_raw_midi(&[0x91, 0x0b, 0x7f]), Some(play));
    bridge.inject_event(cue);
    assert_eq!(bridge.poll_events(), [play, cue]);
    assert!(bridge.poll_events().is_empty());
    assert_eq!(bridge.send_led(led), cfg!(target_os = "linux"));
    assert_eq!(bridge.sent_leds(), [led]);
    #[cfg(target_os = "linux")]
    {
        let status = bridge.connect_auto().unwrap();
        assert_eq!(status.backend, "virtual");
        assert!(!status.connected);
    }
}
