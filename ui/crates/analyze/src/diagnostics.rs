use backend::practice::{AttemptDiagnostics, AttemptEvent, AttemptRating};

struct Deck {
    playing: bool,
    fader: f64,
    low: f64,
    gain: Average,
}

impl Default for Deck {
    fn default() -> Self {
        Self {
            playing: false,
            fader: 1.0,
            low: 0.5,
            gain: Average::default(),
        }
    }
}

#[derive(Default)]
struct Average {
    sum: f64,
    count: usize,
}

impl Average {
    fn add(&mut self, value: f64) {
        self.sum += value;
        self.count += 1;
    }

    fn value(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum / self.count as f64)
    }
}

pub fn analyze_attempt_events(
    events: &[AttemptEvent],
    bpm: f64,
    planned_bars: u8,
) -> AttemptDiagnostics {
    let bar_seconds = 240.0 / bpm;
    let origin = if events.iter().all(|event| event.bar.is_none())
        || events
            .iter()
            .any(|event| event.bar.is_some_and(|bar| bar < 1.0))
    {
        0.0
    } else {
        1.0
    };
    let mut timeline: Vec<_> = events
        .iter()
        .map(|event| {
            let bar = event
                .bar
                .or_else(|| (bpm > 0.0).then(|| origin + event.time_sec / bar_seconds));
            (bar, event)
        })
        .collect();
    let position = |(bar, event): &(Option<f64>, &AttemptEvent)| bar.unwrap_or(event.time_sec);
    timeline.sort_by(|left, right| position(left).total_cmp(&position(right)));

    let mut decks = [Deck::default(), Deck::default()];
    let mut crossfader = 0.5;
    let mut phase = Average::default();
    let mut entry = None;
    let mut clash_start = None;
    let mut primary_clash: Option<(f64, f64)> = None;
    let mut low_clash_bars = 0.0;
    let mut end_bar = origin + f64::from(planned_bars);
    let mut close_clash = |start: f64, end: f64| {
        let duration = end - start;
        if duration > 0.0 {
            low_clash_bars += duration;
            let replace = match primary_clash {
                None => true,
                Some((prev_start, prev_end)) => {
                    let prev_dur = prev_end - prev_start;
                    (prev_dur < 0.5 && duration >= 0.5) || duration > prev_dur
                }
            };
            if replace {
                primary_clash = Some((start, end));
            }
        }
    };

    for group in
        timeline.chunk_by(|left, right| left.0 == right.0 && position(left) == position(right))
    {
        for &(_, event) in group {
            let value = event.value;
            if matches!(event.kind.as_str(), "crossfader" | "xfade") {
                crossfader = value;
            }
            if matches!(event.kind.as_str(), "beat_phase_ms" | "phase_error_ms") {
                phase.add(value.abs());
            }
            if let 1..=2 = event.deck {
                let deck = &mut decks[usize::from(event.deck - 1)];
                match event.kind.as_str() {
                    "play" => deck.playing = true,
                    "pause" | "stop" => deck.playing = false,
                    "playing" => deck.playing = value > 0.0,
                    "fader" | "channel_fader" => deck.fader = value,
                    "eq_low" => deck.low = value,
                    _ => {}
                }
            }
        }
        let [left, right] = &decks;
        let xfade_left = ((1.0 - crossfader) * 2.0).clamp(0.0, 1.0);
        let xfade_right = (crossfader * 2.0).clamp(0.0, 1.0);
        let audible = [
            left.playing && left.fader * xfade_left > 0.25,
            right.playing && right.fader * xfade_right > 0.25,
        ];
        for &(_, event) in group {
            if matches!(event.kind.as_str(), "gain_db" | "peak_db")
                && let 1..=2 = event.deck
            {
                let index = usize::from(event.deck - 1);
                if audible[index] {
                    decks[index].gain.add(event.value);
                }
            }
        }
        if let Some(bar) = group[0].0 {
            end_bar = end_bar.max(bar);
            if audible[1] {
                entry.get_or_insert(bar);
            }
            if audible == [true, true] && decks.iter().all(|deck| deck.low > 0.35) {
                clash_start.get_or_insert(bar);
            } else if let Some(start) = clash_start.take() {
                close_clash(start, bar);
            }
        }
    }
    if let Some(start) = clash_start {
        close_clash(start, end_bar);
    }

    let beat_phase_error_ms = phase.value();
    let entry_bar_offset = entry.map(|bar| {
        let phrase = origin + 4.0 * ((bar - origin) / 4.0).round().max(0.0);
        bar - phrase
    });
    let gain_delta_db = decks[1]
        .gain
        .value()
        .zip(decks[0].gain.value())
        .map(|(right, left)| right - left);

    let (rating, summary) =
        if let Some((start, end)) = primary_clash.filter(|_| low_clash_bars >= 1.5) {
            let start = start.floor() + 1.0 - origin;
            let end = end.ceil() - origin;
            (
                AttemptRating::Clash,
                format!("Low clash on bars {start}–{end}. Cut Deck 1 Low at bar {start}."),
            )
        } else if let Some(error) = beat_phase_error_ms.filter(|error| *error > 25.0) {
            (
                AttemptRating::NeedsWork,
                format!("Beats drifted by {error:.0} ms. Nudge Deck 2 into time."),
            )
        } else if let Some(offset) = entry_bar_offset.filter(|offset| offset.abs() >= 1.0) {
            let direction = if offset > 0.0 { "late" } else { "early" };
            (
                AttemptRating::NeedsWork,
                format!(
                    "Entry {:.1} bars {direction}. Bring Deck 2 in on the phrase.",
                    offset.abs()
                ),
            )
        } else if let Some(delta) = gain_delta_db.filter(|delta| delta.abs() >= 3.0) {
            let direction = if delta > 0.0 { "louder" } else { "quieter" };
            (
                AttemptRating::NeedsWork,
                format!(
                    "Deck 2 is {:.1} dB {direction}. Match the trims before the swap.",
                    delta.abs()
                ),
            )
        } else {
            (
                AttemptRating::Landed,
                format!("Clean {planned_bars}-bar swap."),
            )
        };
    AttemptDiagnostics {
        rating,
        summary,
        low_clash_bars,
        beat_phase_error_ms,
        entry_bar_offset,
        gain_delta_db,
    }
}
