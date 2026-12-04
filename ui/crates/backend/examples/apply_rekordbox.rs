use std::path::Path;

use anyhow::{Context, ensure};
use dj_backend::Backend;
use dj_backend::rekordbox::StoreName;

fn main() -> anyhow::Result<()> {
    let legacy = std::env::args_os()
        .nth(1)
        .context("pass a copy of the legacy database")?;
    ensure!(
        std::env::var_os("DJ_DATA_DIR").is_some(),
        "set DJ_DATA_DIR to the scratch directory"
    );
    let master = std::env::var_os("DJ_RB_MASTER_DB")
        .context("set DJ_RB_MASTER_DB to a scratch copy of master.db")?;
    ensure!(
        Path::new(&master).starts_with("/tmp"),
        "apply runs only against a copy under /tmp"
    );
    let backend = Backend::open()?;
    backend.import_legacy(Path::new(&legacy))?;

    let state = backend.state()?;
    let playable: Vec<_> = state
        .tracks
        .iter()
        .filter(|t| backend.audio_path(t.id).is_some())
        .take(3)
        .collect();
    ensure!(playable.len() == 3, "need three tracks on disk");
    let moved = state
        .tracks
        .iter()
        .find(|t| {
            !t.playlists.is_empty()
                && backend.audio_path(t.id).is_some()
                && !playable.iter().any(|p| p.id == t.id)
        })
        .context("need a filed track")?;
    let source = state
        .playlists
        .iter()
        .find(|p| p.id == moved.playlists[0])
        .context("source playlist")?;
    let probe = backend.create_playlist("dj-be apply probe")?;
    backend.move_tracks(
        None,
        probe,
        &playable.iter().map(|t| t.id).collect::<Vec<_>>(),
    )?;
    backend.rename_playlist(probe, "dj-be apply probe renamed")?;
    backend.edit_track(
        playable[0].id,
        Some(Some("dj-be edited title".into())),
        None,
    )?;
    let dropped = moved.id;
    backend.move_tracks(Some(source.id), probe, &[dropped])?;
    println!(
        "staged: probe playlist with tracks {:?}, edited title on {}, moved {dropped} out of {}",
        playable.iter().map(|t| t.id).collect::<Vec<_>>(),
        playable[0].id,
        source.name
    );

    let before = backend.plan(StoreName::Rekordbox)?;
    let changes = backend.changes()?.summary;
    println!(
        "before: plan {} pending / {} satisfied; changes {changes:?}",
        before.pending, before.satisfied
    );
    let applied = backend.apply()?;
    println!(
        "applied: ok {} nothing_to_do {} backup {:?}",
        applied.ok, applied.nothing_to_do, applied.backup
    );
    println!(
        "  content rows {:?}, duplicate paths {}, /mnt paths {}, ops marked {}",
        applied.content_rows,
        applied.duplicate_paths,
        applied.bad_mnt_paths,
        applied.ops_marked_applied
    );
    println!("  playlist counts {:?}", applied.playlist_counts);
    let report = &applied.report;
    println!(
        "  created {:?} renamed {:?} deleted {:?} content +{} reused {} links +{} -{} dropped {} recycled {} edited {}",
        report.playlists_created,
        report.playlists_renamed,
        report.playlists_deleted,
        report.content_created,
        report.content_reused,
        report.links_added,
        report.links_removed,
        report.content_dropped,
        report.recycled,
        report.edited
    );
    for failure in &report.failed {
        println!("  failed: {failure}");
    }
    let dump = backend.rekordbox_dump()?;
    let edited: Vec<_> = dump
        .tracks
        .iter()
        .filter(|t| t.title.as_deref() == Some("dj-be edited title"))
        .map(|t| &t.path)
        .collect();
    let probe = dump
        .playlist_records
        .iter()
        .find(|p| p.name == "dj-be apply probe renamed")
        .map(|p| p.members.len());
    let stale = dump
        .playlist_records
        .iter()
        .any(|p| p.name == "dj-be apply probe");
    println!(
        "re-read copy: edited title on {edited:?}, renamed probe members {probe:?}, old name still present {stale}"
    );
    let after = backend.plan(StoreName::Rekordbox)?;
    let changes = backend.changes()?.summary;
    println!(
        "after: plan {} pending / {} satisfied; changes {changes:?}",
        after.pending, after.satisfied
    );
    Ok(())
}
