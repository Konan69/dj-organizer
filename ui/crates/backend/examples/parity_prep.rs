use anyhow::{Context, Result, ensure};
use dj_backend::Backend;
use dj_backend::prep::{Point, PointKind, Preset, Rehearsal, SuggestionRequest, Transition};
use std::{env, path::Path};

fn main() -> Result<()> {
    let legacy = env::args_os()
        .nth(1)
        .context("Pass a copy of the legacy library.db")?;
    let data = env::var_os("DJ_DATA_DIR").context("Set DJ_DATA_DIR to a scratch directory")?;
    let data = Path::new(&data);
    ensure!(
        !data.join("library.db").exists(),
        "Choose a scratch data directory without library.db"
    );
    let backend = Backend::open()?;
    backend.import_legacy(Path::new(&legacy))?;

    let original = backend.draft(None)?;
    let sets = backend.sets()?;
    let seed = original
        .seed()
        .context("The copied draft needs a local seed track")?;
    let model = backend.suggestion_model()?;
    let matched = model
        .tracks
        .iter()
        .filter(|track| track.source_id.is_some())
        .count();
    let analysed = model
        .tracks
        .iter()
        .filter(|track| track.analysis_available == Some(true))
        .count();
    let cues = model
        .tracks
        .iter()
        .filter_map(|track| track.cue_count)
        .sum::<usize>();
    ensure!(
        matched > 0,
        "{}",
        model
            .reason
            .as_deref()
            .unwrap_or("No tracks matched Rekordbox")
    );
    println!(
        "{} sets, {} draft tracks, {} local facts, {matched} matched, {analysed} analysed, {cues} cues, {} native playlists",
        sets.len(),
        original.track_ids.len(),
        model.tracks.len(),
        model.playlists.len()
    );
    let picks = backend.suggestions(
        None,
        SuggestionRequest {
            seed: Some(seed),
            limit: Some(6),
            ..Default::default()
        },
    )?;
    ensure!(!picks.is_empty(), "No candidates for seed {seed}");
    let gaps = backend.gaps(None)?;
    println!(
        "Seed {seed}, {} candidates {:?}, {} gaps",
        picks.len(),
        picks
            .iter()
            .map(|candidate| candidate.track_id)
            .collect::<Vec<_>>(),
        gaps.len()
    );
    let playlist = backend.prep_playlist(1)?;
    println!(
        "Playlist {} has {} available and {} unavailable tracks",
        playlist.name,
        playlist.track_ids.len(),
        playlist.unavailable.len()
    );

    let m3u8 = backend.export_m3u8(None)?;
    ensure!(m3u8.starts_with("#EXTM3U\n") && m3u8.lines().count() == original.track_ids.len() + 1);
    let html = backend.run_sheet(None)?;
    ensure!(html.contains(&format!(
        "{} tracks · Saved version {}",
        original.track_ids.len(),
        original.revision
    )));
    println!("Run sheet {} bytes, M3U8 {} bytes", html.len(), m3u8.len());

    let source = (original.set_id.as_str(), original.revision);
    ensure!(
        backend
            .create_set("Stale copy", true, (source.0, source.1 + 1))
            .is_err()
    );
    let mut draft = backend.create_set("Parity copy", true, source)?.draft;
    ensure!(draft.revision == 0 && draft.track_ids == original.track_ids);
    draft.notes = "Wait for the & downbeat".into();
    draft.track_notes.insert(seed, "Listen for drums".into());
    let pair = format!("{}:{}", draft.track_ids[0], draft.track_ids[1]);
    draft.transitions.insert(
        pair.clone(),
        Transition {
            notes: "Check bass".into(),
            practiced: true,
            rehearsal: Some(Rehearsal::Works),
            bars: Some(16),
            preset: Some(Preset::BassSwap),
            mix_out: Some(Point {
                time: 12.5,
                label: "Final phrase".into(),
                kind: PointKind::Phrase,
            }),
            ..Default::default()
        },
    );
    let saved = backend.save_draft(draft.clone())?;
    ensure!(saved.revision == 1 && saved.transitions[&pair].notes == "Check bass");
    ensure!(backend.save_draft(draft).is_err());
    let sheet = backend.run_sheet(None)?;
    for text in [
        "Wait for the &amp; downbeat",
        "Listen for drums",
        "Bass swap · 16 bars",
        "Final phrase at 12.5s",
    ] {
        ensure!(sheet.contains(text), "The saved run sheet lacks {text}");
    }
    let renamed = backend.rename_set(&saved.set_id, "Renamed copy")?;
    ensure!(renamed.name == "Renamed copy");
    ensure!(backend.open_set(source.0, (&saved.set_id, 0)).is_err());
    ensure!(backend.draft(None)?.set_id == saved.set_id);
    let opened = backend.open_set(source.0, (&saved.set_id, saved.revision))?;
    ensure!(opened.draft.set_id == source.0);
    let deleted = backend.delete_set(&saved.set_id)?;
    ensure!(
        deleted.draft.set_id == source.0
            && deleted.draft.revision == source.1
            && deleted.draft.track_ids == original.track_ids
            && deleted.sets.as_ref() == Some(&sets)
    );
    println!(
        "Set clone, save, transition export, rename, reopen, delete, and stale revisions verified"
    );

    Ok(())
}
