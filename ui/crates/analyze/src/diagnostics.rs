use backend::practice::{AttemptDiagnostics, AttemptEvent};

pub fn analyze_attempt_events(
    _events: &[AttemptEvent],
    _bpm: f64,
    _planned_bars: u8,
) -> AttemptDiagnostics {
    AttemptDiagnostics::default()
}
