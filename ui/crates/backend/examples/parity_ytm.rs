use anyhow::{Context, Result, ensure};
use dj_backend::{Backend, StagedDecision, StagedFlag, StagedStatus};
use std::path::PathBuf;

fn main() -> Result<()> {
    let data_dir = PathBuf::from(
        std::env::var_os("DJ_DATA_DIR").context("set DJ_DATA_DIR to the verification directory")?,
    );
    let legacy = data_dir.join("legacy.db");
    ensure!(
        legacy.is_file(),
        "copy the legacy database as legacy.db first"
    );
    let fresh = !data_dir.join("library.db").exists();
    let backend = Backend::open()?;
    if fresh {
        backend.import_legacy(&legacy)?;
    }

    let groups = backend.staged()?;
    let tracks: usize = groups.iter().map(|group| group.rows.len()).sum();
    let approved = groups
        .iter()
        .flat_map(|group| &group.rows)
        .filter(|row| row.status == StagedStatus::Approved)
        .count();
    let all_playlists = backend.ytm_candidates()?.len();
    let diff_playlists = backend.ytm_diff()?.len();
    println!(
        "Before mutations: {tracks} staged tracks across {} groups, {approved} approved, {all_playlists} upstream playlists, {diff_playlists} playlist diffs",
        groups.len()
    );

    if std::env::args().nth(1).as_deref() != Some("--mutate") {
        return Ok(());
    }
    let pull = backend.pull()?;
    ensure!(pull.worker_error.is_none(), "Worker request failed");
    println!(
        "Pull: {} refreshed, {} errors, {} pending, {} tracks",
        pull.refresh.refreshed.len(),
        pull.refresh.errors.len(),
        pull.pending.len(),
        pull.refresh
            .refreshed
            .iter()
            .map(|item| item.count)
            .sum::<usize>(),
    );
    let stage = backend.stage()?;
    println!(
        "Stage: {} staged, {} skipped, {:?}",
        stage.staged, stage.skipped, stage.by_playlist
    );
    let groups = backend.staged()?;
    let count: usize = groups.iter().map(|group| group.rows.len()).sum();
    ensure!(
        count == tracks + stage.staged,
        "staged count changed unexpectedly"
    );
    let id = &groups
        .iter()
        .flat_map(|group| &group.rows)
        .find(|row| row.status == StagedStatus::Pending)
        .context("no pending staged row")?
        .video_id;
    let ids = [id.clone(), id.clone()];
    ensure!(
        backend.set_staged(&ids, StagedDecision::Approve)? == 1
            && contains_status(&backend, id, StagedStatus::Approved)?,
        "approve did not update one track"
    );
    ensure!(
        backend.flag_staged(&ids, StagedFlag::Premium)? == 1
            && contains_status(&backend, id, StagedStatus::Pending)?,
        "flag did not return the approved track to pending"
    );
    ensure!(
        backend.set_staged(&ids, StagedDecision::Reject)? == 1
            && contains_status(&backend, id, StagedStatus::Rejected)?,
        "reject did not update one track"
    );
    println!("Staging decisions: approved, flagged to pending, then rejected one copied track");
    Ok(())
}

fn contains_status(backend: &Backend, id: &str, status: StagedStatus) -> Result<bool> {
    Ok(backend
        .staged()?
        .into_iter()
        .flat_map(|group| group.rows)
        .any(|row| row.video_id == id && row.status == status))
}
