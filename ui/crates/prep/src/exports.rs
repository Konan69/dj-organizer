use anyhow::{Result, anyhow, ensure};
use dj_core::paths::wsl_to_windows;
use dj_store::Store;
use serde_json::{Value, json};
use std::fmt::Write;
use std::path::Path;

use crate::{filename, sets::SavedSet};

pub(crate) fn m3u8(store: &Store, set: &SavedSet) -> Result<Value> {
    ensure!(
        !set.draft.track_ids.is_empty(),
        "Add tracks to your set before exporting."
    );
    let mut content = String::from("#EXTM3U\n");
    for &id in &set.draft.track_ids {
        let track = store
            .track(id)?
            .filter(|track| !track.missing && has_audio(&track.path))
            .ok_or_else(|| anyhow!("A set track is missing. Resolve it before exporting."))?;
        let path = wsl_to_windows(&track.path).replace('\\', "/");
        ensure!(
            !path.contains(['\r', '\n']),
            "A track path contains a line break and cannot be exported."
        );
        content.push_str(&path);
        content.push('\n');
    }

    let name = set
        .name
        .split(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\r', '\n'])
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let name = name.trim();
    let name = if name.is_empty() { "My DJ set" } else { name };
    Ok(json!({"filename": format!("{name}.m3u8"), "content": content}))
}

fn has_audio(path: &str) -> bool {
    let present = |path: &Path| {
        path.metadata()
            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
    };
    if present(Path::new(path)) {
        return true;
    }
    #[cfg(not(windows))]
    if let Some((drive, rest)) = path.split_once(':')
        && drive.len() == 1
        && drive.as_bytes()[0].is_ascii_alphabetic()
    {
        let rest = rest.trim_start_matches(['/', '\\']).replace('\\', "/");
        return present(Path::new(&format!(
            "/mnt/{}/{rest}",
            drive.to_ascii_lowercase()
        )));
    }
    false
}

pub(crate) fn run_sheet(store: &Store, set: &SavedSet) -> Result<Value> {
    let draft = &set.draft;
    let mut tracks = Vec::new();
    for &id in &draft.track_ids {
        tracks.push(store.track(id)?);
    }
    let title = escape(&set.name);
    let notes = escape(&draft.notes);
    let mut rows = String::new();
    for (index, track) in tracks.iter().enumerate() {
        let id = draft.track_ids[index];
        let track_title = track.as_ref().map(|track| {
            track
                .title
                .as_deref()
                .unwrap_or_else(|| filename(&track.path))
        });
        let artist = track
            .as_ref()
            .and_then(|track| track.artist.as_deref())
            .unwrap_or_default();
        let unavailable = if track.as_ref().is_none_or(|track| track.missing) {
            " — file unavailable"
        } else {
            ""
        };
        write!(
            rows,
            "<li><h2>{}</h2><p>{}{unavailable}</p>",
            escape(track_title.unwrap_or("Unavailable track")),
            escape(artist)
        )?;
        if let Some(note) = draft
            .track_notes
            .as_ref()
            .and_then(|notes| notes.get(&id.to_string()))
            && !note.is_empty()
        {
            write!(rows, "<pre class=\"track-note\">{}</pre>", escape(note))?;
        }
        if let Some(next) = tracks.get(index + 1) {
            let next_title = next.as_ref().map(|track| {
                track
                    .title
                    .as_deref()
                    .unwrap_or_else(|| filename(&track.path))
            });
            let key = format!("{id}:{}", draft.track_ids[index + 1]);
            let pair = draft
                .transitions
                .as_ref()
                .and_then(|pairs| pairs.get(&key))
                .unwrap_or(&Value::Null);
            let rehearsal = match pair["rehearsal"].as_str() {
                Some(status) => status.replace('-', " "),
                None if pair["practiced"] == true => "Practiced on decks".into(),
                None => "Still to practice".into(),
            };
            let shape = transition_shape(pair);
            write!(
                rows,
                "<div class=\"pair\"><strong>Into {}</strong>",
                escape(next_title.unwrap_or("next track"))
            )?;
            if !shape.is_empty() {
                write!(rows, "<p class=\"transition\">{}</p>", escape(&shape))?;
            }
            write!(rows, "<p>Rehearsal: {}</p>", escape(&rehearsal))?;
            for (name, field) in [("Mix out", "mixOut"), ("Mix in", "mixIn")] {
                let anchor = &pair[field];
                if let (Some(label), Some(time), Some(kind)) = (
                    anchor["label"].as_str(),
                    anchor["time"].as_f64(),
                    anchor["kind"].as_str(),
                ) {
                    write!(
                        rows,
                        "<p>{}</p>",
                        escape(&format!("{name}: {label} at {time:.1}s ({kind})"))
                    )?;
                }
            }
            let note = pair["notes"]
                .as_str()
                .filter(|note| !note.is_empty())
                .unwrap_or("No transition notes yet");
            write!(rows, "<pre>{}</pre></div>", escape(note))?;
        }
        rows.push_str("</li>");
    }
    let count = tracks.len();
    let revision = draft.revision;
    let html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{title} — practice sheet</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:800px;margin:40px auto;padding:0 24px;color:#17212b}}h1{{font-size:30px}}h2{{font-size:20px;margin-bottom:0}}li{{padding:12px 0;break-inside:avoid}}pre{{white-space:pre-wrap;font:inherit}}.pair{{border-left:3px solid #777;padding-left:16px}}button{{padding:10px 16px;cursor:pointer}}@media print{{button{{display:none}}body{{margin:0}}}}</style></head><body><button onclick="window.print()">Print / save PDF</button><h1>{title} — practice sheet</h1><p>{count} tracks · Saved version {revision}</p><pre>{notes}</pre><ol>{rows}</ol><p>Playlist export carries track order. Keep this sheet for your notes and practice checks.</p></body></html>"#
    );
    Ok(json!(html))
}

fn transition_shape(pair: &Value) -> String {
    let preset = match pair["preset"].as_str() {
        Some("bass-swap") => "Bass swap",
        Some("crossfade") => "Crossfade",
        Some("high-to-low") => "High to low",
        Some("low-to-high") => "Low to high",
        Some("echo-out") => "Echo out",
        Some("cut") => "Cut",
        Some("custom") => "Custom",
        _ => "",
    };
    match pair["bars"].as_u64() {
        Some(bars) => {
            let unit = if bars == 1 { "bar" } else { "bars" };
            let separator = if preset.is_empty() { "" } else { " · " };
            format!("{preset}{separator}{bars} {unit}")
        }
        None => preset.to_owned(),
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
