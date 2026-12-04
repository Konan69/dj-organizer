use anyhow::{Context, ensure};
use dj_backend::{Backend, LearnKind, LearnPatch, LearnStatus, OpTarget};
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let legacy = args.next().context("pass a copy of the legacy database")?;
    let mutate = args.next().is_some_and(|arg| arg == "--mutate");
    ensure!(
        std::env::var_os("DJ_DATA_DIR").is_some(),
        "set DJ_DATA_DIR to the scratch directory"
    );
    let backend = Backend::open()?;
    backend.import_legacy(Path::new(&legacy))?;
    let state = backend.state()?;
    println!(
        "Rekordbox: {} pending, stale {}",
        state.pending_rekordbox, state.rekordbox_stale
    );
    let totals = state.counts;
    let queue = backend.learn_queue()?;
    let duplicates = backend.duplicates()?;
    let ops = backend.ops_stats()?;
    println!(
        "Library: {} tracks, {} playlists, {} favorites, {} unfiled, {} pending deletes",
        totals.tracks,
        state.playlists.len(),
        totals.favorites,
        totals.unfiled,
        totals.pending_deletes
    );
    println!(
        "Learn: {} videos, {} open",
        queue.videos.len(),
        totals.learn_open
    );
    println!(
        "Duplicates: {} copies across {} groups, {} bytes reclaimable",
        duplicates.count,
        duplicates.groups.len(),
        duplicates.reclaim
    );
    let art = backend.art_stats()?;
    println!("Ops: {} total, {} open", ops.total, ops.open);
    println!("Art: {} cached, {} unavailable", art.have, art.unavailable);
    ensure!(totals.tracks == state.tracks.len());
    ensure!(
        totals.learn_open
            == queue
                .videos
                .iter()
                .filter(|video| video.status.is_open())
                .count()
    );
    ensure!(totals.duplicates == duplicates.redundant_ids.len());

    let track = state
        .tracks
        .iter()
        .find(|track| backend.audio_path(track.id).is_some())
        .context("no indexed track resolves to a local audio file")?;
    let path = backend.audio_path(track.id).context("audio file missing")?;
    println!(
        "Audio: track {} resolves to a {}-byte file",
        track.id,
        path.metadata()?.len()
    );
    let cache = backend.data_dir.join("art");
    let art_id = backend
        .store
        .lock()
        .unwrap()
        .tracks()?
        .into_iter()
        .find(|t| {
            t.video_id
                .as_ref()
                .is_some_and(|id| cache.join(format!("{id}.jpg")).is_file())
        })
        .context("copy legacy artwork cache into the scratch directory")?
        .id;
    let learn_id = queue
        .videos
        .iter()
        .map(|v| v.video_id.as_str())
        .find(|id| cache.join(format!("{id}.jpg")).is_file())
        .context("no cached Learn thumbnail")?;
    println!(
        "Cached bytes: cover {}, Learn thumbnail {}",
        backend.art(art_id)?.len(),
        backend.learn_thumbnail(learn_id)?.len()
    );
    if mutate {
        let destination = state
            .playlists
            .iter()
            .find(|p| !p.is_manual && !track.playlists.contains(&p.id))
            .context("no available playlist")?
            .id;
        ensure!(backend.membership(destination, &[track.id], true)? == 1);
        ensure!(
            backend
                .state()?
                .tracks
                .iter()
                .find(|t| t.id == track.id)
                .is_some_and(|t| t.playlists.contains(&destination))
        );
        ensure!(backend.membership(destination, &[track.id], false)? == 1);
        println!("Membership: add read back, then removed");
        ensure!(backend.queue_delete(&[track.id], "parity")? == 1);
        ensure!(backend.state()?.counts.pending_deletes == totals.pending_deletes + 1);
        let added = backend.stage_deletes(Some(&[track.id, track.id]))?;
        ensure!(added.staged == 1 && added.skipped == 1);
        let op = backend
            .track_history(track.id)?
            .into_iter()
            .find(|op| op.kind == "delete_track" && !op.undone)
            .context("new delete intent missing")?;
        ensure!(backend.mark_ops_applied(&[op.id], OpTarget::Filesystem)? == 1);
        ensure!(backend.undo_ops(&[op.id])? == 1);
        ensure!(backend.track_history(track.id)?.into_iter().any(|row| {
            row.id == op.id && row.undone && row.applied_fs.is_some_and(|at| at > 0)
        }));
        backend.unqueue_delete(&[track.id])?;
        ensure!(backend.state()?.counts.pending_deletes == totals.pending_deletes);
        println!(
            "Pending deletes: staged one intent, marked applied, undid it, and cleared the queue"
        );
        ensure!(
            backend
                .learn_add(learn_id, LearnKind::Set, None)?
                .already_had
        );
        let updated = backend.learn_update(
            learn_id,
            LearnPatch {
                status: Some(LearnStatus::Done),
                position: Some(42),
                notes: Some("parity".into()),
                ..LearnPatch::default()
            },
        )?;
        ensure!(
            updated.status == LearnStatus::Done
                && updated.position == 42
                && updated.notes == "parity"
        );
        println!("Learn: status, position and notes read back");
        let resolved = backend.resolve_duplicates()?;
        ensure!(backend.state()?.counts.pending_deletes >= resolved.staged);
        println!(
            "Duplicate resolution: {} staged, {} memberships merged",
            resolved.staged, resolved.memberships_merged
        );
    }
    Ok(())
}
