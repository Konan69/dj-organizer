use anyhow::{Context, Result, ensure};
use dj_backend::{Backend, StagedDecision, StagedFlag, StagedStatus};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::process::Command;

fn live(path: &str) -> Result<Value> {
    let out = Command::new("curl")
        .args([
            "-fsS",
            "--max-time",
            "95",
            &format!("http://localhost:8765/api{path}"),
        ])
        .output()?;
    ensure!(out.status.success(), "Bun GET {path} failed");
    Ok(serde_json::from_slice(&out.stdout)?)
}

fn compare(path: &str, native: Value, bun: Value) {
    println!(
        "GET {path}: {}",
        if native == bun { "match" } else { "differs" }
    );
}

fn rows(value: &Value, project: impl FnMut(&Value) -> Value) -> Vec<Value> {
    value.as_array().unwrap().iter().map(project).collect()
}

fn playlist(p: &dj_backend::YtmPlaylist) -> Value {
    json!([p.ytm_id, p.title, p.count, p.fetched_at])
}

fn bun_playlist(p: &Value) -> Value {
    json!([p["ytmId"], p["title"], p["count"], p["fetchedAt"]])
}

fn reads(backend: &Backend) -> Result<()> {
    let status = backend.ytm_status()?;
    compare(
        "/ytm/status",
        json!({
            "reachable": status.reachable, "reason": status.reason, "owner": status.owner,
            "lastSync": status.last_sync, "discovered": status.discovered,
            "linked": status.linked, "fetched": status.fetched
        }),
        live("/ytm/status")?,
    );

    let native: Vec<_> = backend
        .ytm_candidates()?
        .iter()
        .map(|p| json!([playlist(p), p.local_playlist_id]))
        .collect();
    let bun = rows(&live("/ytm/candidates")?, |p| {
        json!([bun_playlist(p), p["localPlaylistId"]])
    });
    compare("/ytm/candidates", json!(native), json!(bun));

    let native = backend.ytm_classify()?;
    let bun = live("/ytm/classify")?;
    let upstream: Vec<_> = native.upstream_only.iter().map(playlist).collect();
    let locals: Vec<_> = native
        .local_only
        .iter()
        .map(|p| json!([p.name, p.local_count]))
        .collect();
    compare(
        "/ytm/classify",
        json!([upstream, locals]),
        json!([
            rows(&bun["upstreamOnly"], bun_playlist),
            rows(&bun["localOnly"], |p| json!([p["name"], p["localCount"]]))
        ]),
    );

    let native: Vec<_> = backend
        .ytm_diff()?
        .into_iter()
        .map(|p| {
            let missing: Vec<_> = p
                .missing_locally
                .iter()
                .map(|t| json!([t.video_id, t.title, t.artist]))
                .collect();
            let extra: Vec<_> = p
                .extra_locally
                .iter()
                .map(|t| json!([t.title, t.artist]))
                .collect();
            json!([
                p.playlist,
                p.local_playlist_id,
                p.source_count,
                p.ytm_count,
                p.local_count,
                p.matched,
                missing,
                extra
            ])
        })
        .collect();
    let bun = rows(&live("/ytm/diff")?, |p| {
        let missing = rows(&p["missingLocally"], |t| {
            json!([t["videoId"], t["title"], t["artist"]])
        });
        let extra = rows(&p["extraLocally"], |t| json!([t["title"], t["artist"]]));
        json!([
            p["playlist"],
            p["localPlaylistId"],
            p["sources"].as_array().unwrap().len(),
            p["ytmCount"],
            p["localCount"],
            p["matched"],
            missing,
            extra
        ])
    });
    compare("/ytm/diff", json!(native), json!(bun));

    let native: Vec<_> = backend
        .staged()?
        .into_iter()
        .map(|g| {
            let tracks: Vec<_> = g
                .rows
                .into_iter()
                .map(|t| {
                    let status = match t.status {
                        StagedStatus::Pending => "pending",
                        StagedStatus::Approved => "approved",
                        StagedStatus::Rejected => "rejected",
                        StagedStatus::Downloaded => "downloaded",
                    };
                    json!([
                        t.video_id,
                        t.title,
                        t.artist,
                        status,
                        t.flags.unwrap_or_default()
                    ])
                })
                .collect();
            json!([g.local_playlist, tracks])
        })
        .collect();
    let bun = rows(&live("/ytm/staged")?, |g| {
        let tracks = rows(&g["rows"], |t| {
            json!([
                t["videoId"],
                t["title"],
                t["artist"],
                t["status"],
                t["flags"]
            ])
        });
        json!([g["localPlaylist"], tracks])
    });
    compare("/ytm/staged", json!(native), json!(bun));

    let jobs: Vec<_> = backend
        .download_jobs()?
        .into_iter()
        .map(|job| job.job_id)
        .collect();
    let bun = rows(&live("/download")?, |job| job["jobId"].clone());
    compare("/download", json!(jobs), json!(bun));
    let path = "/download/parity-missing-job";
    let missing = Command::new("curl")
        .args([
            "-sS",
            "-o",
            "/dev/null",
            "-w",
            "%{http_code}",
            &format!("http://localhost:8765/api{path}"),
        ])
        .output()?;
    compare(
        path,
        json!(backend.download_job("parity-missing-job").is_err()),
        json!(missing.stdout == b"404"),
    );
    Ok(())
}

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
        return reads(&backend);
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
