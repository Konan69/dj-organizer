use std::{fs, path::Path};

pub(super) struct Line {
    pub start: f32,
    pub end: f32,
    pub glyphs: Vec<[f32; 4]>,
}

fn seconds(stamp: &str) -> Option<f32> {
    let (min, sec) = stamp.split_once(':')?;
    let time = 60. * min.parse::<u32>().ok()? as f32 + sec.parse::<f32>().ok()?;
    time.is_finite().then_some(time)
}

// Enhanced LRC places the exact word entrances between angle brackets.
// A plain line shares one entrance, so we never invent syllable timings.
pub(super) fn read(path: &Path, key: Option<&str>, models: &Path, duration: f32) -> Vec<Line> {
    let data = fs::read_to_string(path.with_extension("lrc"))
        .ok()
        .or_else(|| {
            fs::read_to_string(
                models
                    .parent()?
                    .join("av-scores")
                    .join(format!("{}.lrc", key?)),
            )
            .ok()
        });
    data.map_or_else(Vec::new, |text| parse(&text, duration))
}

pub(super) fn parse(data: &str, duration: f32) -> Vec<Line> {
    let mut entries = Vec::new();
    let mut offset = 0.;
    for s in data.trim_start_matches('\u{feff}').lines() {
        let mut rest = s.trim();
        let mut starts = Vec::new();
        while let Some((tag, after)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(t) = seconds(tag) {
                starts.push(t);
            }
            if let Some(value) = tag
                .strip_prefix("offset:")
                .and_then(|s| s.parse::<i32>().ok())
            {
                offset = value as f32 / 1000.;
            }
            rest = after;
        }
        for start in starts {
            entries.push((start, rest.trim()));
        }
    }
    entries.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut lines = Vec::new();
    for (i, &(t, s)) in entries.iter().enumerate() {
        let start = t - offset;
        if s.is_empty() || start >= duration {
            continue;
        }
        let stop = entries
            .get(i + 1)
            .map_or(duration, |next| next.0 - offset)
            .min(duration);
        if stop <= start {
            continue;
        }
        let mut end = stop.min(start + 6.);
        let mut pieces = Vec::new();
        let mut begin = start;
        for part in s.split('<') {
            let mut text = part;
            if let Some((stamp, after)) = part.split_once('>')
                && let Some(at) = seconds(stamp)
            {
                begin = (at - offset).clamp(begin, stop);
                text = after;
                end = if after.is_empty() {
                    begin
                } else {
                    stop.min(begin + 6.)
                };
            }
            if !text.is_empty() {
                pieces.push((begin, text));
            }
        }
        let mut glyphs = Vec::new();
        for (j, &(time, text)) in pieces.iter().enumerate() {
            let release = pieces.get(j + 1).map_or(end, |p| p.0);
            for ch in text.chars().filter(|ch| !ch.is_control()) {
                glyphs.push([ch as u32 as f32, time - start, release - start, j as f32]);
            }
        }
        if !glyphs.is_empty() && end > start {
            lines.push(Line { start, end, glyphs });
        }
    }
    lines
}
