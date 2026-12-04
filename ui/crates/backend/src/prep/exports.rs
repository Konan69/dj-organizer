use super::Registry;
use crate::Backend;
use crate::paths::{local_path, wsl_to_windows};
use anyhow::{Result, anyhow, ensure};
use std::fmt::Write;
use std::path::Path;

use crate::prep::{Transition, filename};

impl Backend {
    pub fn export_m3u8(&self, set_id: Option<&str>) -> Result<String> {
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        ensure!(
            !draft.track_ids.is_empty(),
            "Add tracks to your set before exporting."
        );
        let mut content = String::from("#EXTM3U\n");
        for &id in &draft.track_ids {
            let track = store
                .track(id)?
                .filter(|track| {
                    !track.missing
                        && Path::new(&local_path(&track.path))
                            .metadata()
                            .is_ok_and(|meta| meta.is_file() && meta.len() > 0)
                })
                .ok_or_else(|| anyhow!("A set track is missing. Resolve it before exporting."))?;
            let native_path = wsl_to_windows(&track.path);
            let path = if native_path.as_bytes().get(1) == Some(&b':') {
                native_path.replace('\\', "/")
            } else {
                native_path
            };
            ensure!(
                !path.contains(['\r', '\n']),
                "A track path contains a line break and cannot be exported."
            );
            content.push_str(&path);
            content.push('\n');
        }

        Ok(content)
    }

    pub fn run_sheet(&self, set_id: Option<&str>) -> Result<String> {
        let store = self.store.lock().unwrap();
        let draft = Registry::load(&store)?.draft(set_id)?;
        let mut tracks = Vec::new();
        for &id in &draft.track_ids {
            tracks.push(store.track(id)?);
        }
        let title = escape(&draft.name);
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
            if let Some(note) = draft.track_notes.get(&id)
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
                let pair = draft.transitions.get(&key);
                let rehearsal = match pair.and_then(|pair| pair.rehearsal) {
                    Some(crate::prep::Rehearsal::NotTried) => "not tried",
                    Some(crate::prep::Rehearsal::NeedsWork) => "needs work",
                    Some(crate::prep::Rehearsal::Works) => "works",
                    None if pair.is_some_and(|pair| pair.practiced) => "Practiced on decks",
                    None => "Still to practice",
                };
                let shape = pair.map(transition_shape).unwrap_or_default();
                write!(
                    rows,
                    "<div class=\"pair\"><strong>Into {}</strong>",
                    escape(next_title.unwrap_or("next track"))
                )?;
                if !shape.is_empty() {
                    write!(rows, "<p class=\"transition\">{}</p>", escape(&shape))?;
                }
                write!(rows, "<p>Rehearsal: {}</p>", escape(rehearsal))?;
                if let Some(pair) = pair {
                    for (name, anchor) in [("Mix out", &pair.mix_out), ("Mix in", &pair.mix_in)] {
                        if let Some(anchor) = anchor {
                            let kind = match anchor.kind {
                                crate::prep::PointKind::Cue => "cue",
                                crate::prep::PointKind::Phrase => "phrase",
                            };
                            write!(
                                rows,
                                "<p>{}</p>",
                                escape(&format!(
                                    "{name}: {} at {:.1}s ({kind})",
                                    anchor.label, anchor.time
                                ))
                            )?;
                        }
                    }
                }
                let note = pair
                    .map(|pair| pair.notes.as_str())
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
        Ok(html)
    }
}

fn transition_shape(pair: &Transition) -> String {
    let preset = pair
        .preset
        .map(crate::prep::Preset::label)
        .unwrap_or_default();
    match pair.bars {
        Some(bars) => {
            let unit = if bars == 1 { "bar" } else { "bars" };
            let separator = if preset.is_empty() { "" } else { " · " };
            format!("{preset}{separator}{bars} {unit}")
        }
        None => preset.to_owned(),
    }
}

fn escape(text: &str) -> String {
    html_escape::encode_quoted_attribute(text).replace("&#x27;", "&#39;")
}
