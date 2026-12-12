use std::{io::Write, path::Path, process::Command};

use anyhow::{Context, Result, ensure};
use backend::{Backend, DownloadJob, Id};
use serde_json::{Value, json};

pub(super) fn quality(backend: &Backend, below_kbps: u32) -> Result<Value> {
    let mut tracks = backend.state()?.tracks;
    tracks.retain(|t| t.bitrate.is_none_or(|kbps| kbps < i64::from(below_kbps)));
    tracks.sort_by_key(|t| t.bitrate);
    let tracks: Vec<_> = tracks
        .iter()
        .map(|t| {
            json!({
                "id": t.id, "title": t.name(), "artist": t.artist, "ext": t.ext, "kbps": t.bitrate,
                "pending_delete": t.pending_delete
            })
        })
        .collect();
    Ok(json!({"tracks": tracks, "duplicates": backend.duplicates()?}))
}

pub(super) fn discover(query: &str) -> Result<Value> {
    ensure!(!query.trim().is_empty(), "Enter a song or artist");
    let mut cmd = Command::new(std::env::var_os("DJ_YTDLP").unwrap_or_else(|| "yt-dlp".into()));
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x08000000);
    let output = cmd
        .args([
            "--ignore-config",
            "--flat-playlist",
            "--skip-download",
            "--print",
            "%(.{id,title,channel,duration})j",
        ])
        .arg(format!("ytsearch5:{query}"))
        .output()
        .context("Search YouTube with yt-dlp")?;
    ensure!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let rows = serde_json::Deserializer::from_slice(&output.stdout)
        .into_iter::<Value>()
        .collect::<serde_json::Result<Vec<_>>>()?;
    Ok(Value::Array(rows))
}

pub(super) fn sync(backend: &Backend, discover: bool) -> Result<Value> {
    let discovery = if discover {
        let report = backend.discover()?;
        json!({"found": report.found, "linked": report.linked, "ambiguous": report.ambiguous})
    } else {
        Value::Null
    };
    let report = backend.ytm_refresh(None, false)?;
    let refreshed: Vec<_> = report
        .refreshed
        .iter()
        .map(|r| json!({"playlist": r.playlist, "count": r.count}))
        .collect();
    let errors: Vec<_> = report
        .errors
        .iter()
        .map(|r| json!({"playlist": r.playlist, "error": r.error}))
        .collect();
    Ok(json!({"discovery": discovery, "refreshed": refreshed, "errors": errors}))
}

pub(super) fn gaps(backend: &Backend, playlist_id: Option<Id>) -> Result<Value> {
    let mut results = Vec::new();
    for diff in backend.ytm_diff()? {
        if playlist_id.is_some_and(|id| id != diff.local_playlist_id) {
            continue;
        }
        let missing: Vec<_> = diff
            .missing_locally
            .iter()
            .map(|t| {
                json!({
                    "video_id": t.video_id, "title": t.title, "artist": t.artist
                })
            })
            .collect();
        results.push(json!({"playlist": diff.playlist, "playlist_id": diff.local_playlist_id, "missing": missing}));
    }
    Ok(Value::Array(results))
}

pub(super) fn status(job: DownloadJob) -> Value {
    let files: Vec<_> = job
        .files
        .iter()
        .map(|f| json!({"video_id": f.video_id, "title": f.title, "path": f.path}))
        .collect();
    let skipped: Vec<_> = job
        .skipped
        .iter()
        .map(|f| json!({"video_id": f.video_id, "reason": f.reason}))
        .collect();
    let failed: Vec<_> = job
        .failed
        .iter()
        .map(|f| json!({"video_id": f.video_id, "error": f.error}))
        .collect();
    json!({
        "state": format!("{:?}", job.state), "completed": job.completed, "total": job.total,
        "files": files, "skipped": skipped, "failed": failed, "error": job.error
    })
}

pub(super) fn export(backend: &Backend, set_id: Option<&str>, path: &str) -> Result<Value> {
    ensure!(
        Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u8")),
        "Choose a .m3u8 playlist path"
    );
    let content = backend.export_m3u8(set_id)?;
    std::fs::File::create_new(path)?.write_all(content.as_bytes())?;
    Ok(json!({"path": path, "tracks": content.lines().skip(1).count()}))
}

#[cfg(test)]
#[test]
fn export_preserves_set_order_and_existing_file() -> Result<()> {
    let backend = Backend::open_in_memory()?;
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let first = backend.register_audio_file(&root.join("src/music.rs"))?;
    let second = backend.register_audio_file(&root.join("Cargo.toml"))?;
    let mut draft = backend.draft(None)?;
    draft.track_ids = vec![second, first];
    backend.save_draft(draft)?;
    let path = std::env::temp_dir().join(format!("headroom-{}.m3u8", std::process::id()));
    let name = path.to_str().unwrap();
    export(&backend, None, name)?;
    let retry = export(&backend, None, name);
    let data = std::fs::read_to_string(&path)?;
    std::fs::remove_file(path)?;
    assert!(retry.is_err());
    let names: Vec<_> = data
        .lines()
        .map(|line| line.rsplit(['/', '\\']).next().unwrap())
        .collect();
    assert_eq!(names, ["#EXTM3U", "Cargo.toml", "music.rs"]);
    Ok(())
}
