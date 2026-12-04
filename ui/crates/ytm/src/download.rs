use anyhow::{Context, Result, bail, ensure};
use dj_core::paths::{data_dir, wsl_to_windows};
use dj_store::Store;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
};

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    downloaded: usize,
    memberships_added: usize,
    skipped: Vec<Skipped>,
    failed: Vec<Failed>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Skipped {
    video_id: String,
    reason: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Failed {
    video_id: String,
    error: String,
}

struct Downloaded {
    video_id: String,
    playlist: String,
    title: String,
    path: PathBuf,
}

pub fn approved(store: &mut Store) -> Result<Report> {
    let mut by_playlist: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut report = Report::default();
    for row in store
        .staged()?
        .into_iter()
        .filter(|r| r.status == "approved")
    {
        if let Some(playlist) = row.local_playlist {
            by_playlist.entry(playlist).or_default().push(row.video_id);
        } else {
            report.failed.push(Failed {
                video_id: row.video_id,
                error: "missing local playlist".into(),
            });
        }
    }
    if by_playlist.is_empty() {
        return Ok(report);
    }
    let root = if cfg!(windows) {
        PathBuf::from(std::env::var_os("USERPROFILE").context("USERPROFILE missing")?)
            .join("Music/tracks")
    } else {
        PathBuf::from("/mnt/c/Users/kixey/Music/tracks")
    };
    let cookies = data_dir().join("cookies/ytm-premium.txt");

    let mut files = Vec::new();
    for (playlist, ids) in by_playlist {
        for id in ids {
            match download_one(store, &id, &playlist, &root, &cookies) {
                Ok(Ok(file)) => files.push(file),
                Ok(Err(reason)) => {
                    super::staging::add_flag(&store.conn, &id, "in-library")?;
                    report.skipped.push(Skipped {
                        video_id: id,
                        reason,
                    });
                }
                Err(error) => {
                    let error = format!("{error:#}");
                    let lower = error.to_ascii_lowercase();
                    if lower.contains("video unavailable") || lower.contains("private video") {
                        super::staging::add_flag(&store.conn, &id, "unavailable")?;
                    } else if lower.contains("premium members") {
                        super::staging::add_flag(&store.conn, &id, "premium")?;
                    }
                    report.failed.push(Failed {
                        video_id: id,
                        error,
                    });
                }
            }
        }
    }
    if !files.is_empty() {
        store.scan(&root)?;
        let tx = store.conn.transaction()?;
        for file in files {
            let path = wsl_to_windows(&file.path.to_string_lossy());
            let indexed: Option<(i64, String, String)> = tx
                .query_row(
                    "SELECT id,path,content_hash FROM tracks
                 WHERE missing=0 AND content_hash IS NOT NULL
                   AND lower(replace(path,char(92),'/'))=lower(replace(?1,char(92),'/'))
                 ORDER BY id LIMIT 1",
                    [&path],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((track_id, path, hash)) = indexed else {
                report.failed.push(Failed {
                    video_id: file.video_id,
                    error: format!("download was not indexed: {path}"),
                });
                continue;
            };
            let now = super::now();
            tx.execute(
                "UPDATE tracks SET video_id=? WHERE id=?",
                params![file.video_id, track_id],
            )?;
            tx.execute(
                "INSERT INTO ops(at,kind,playlist,track_hash,track_path,track_label,payload,
                    applied_rekordbox,applied_fs)
                 VALUES(?1,'download_track',?2,?3,?4,?5,?6,?1,?1)",
                params![
                    now,
                    file.playlist,
                    hash,
                    path,
                    file.title,
                    serde_json::json!({ "videoId": file.video_id }).to_string()
                ],
            )?;
            report.memberships_added += super::staging::add_download_memberships(
                &tx,
                &file.playlist,
                &file.video_id,
                track_id,
            )?;
            report.downloaded += tx.execute(
                "UPDATE ytm_staged SET status='downloaded' WHERE video_id=? AND status='approved'",
                [&file.video_id],
            )?;
        }
        tx.commit()?;
    }
    Ok(report)
}

fn download_one(
    store: &Store,
    id: &str,
    playlist: &str,
    root: &Path,
    cookies: &Path,
) -> Result<Result<Downloaded, &'static str>> {
    super::validate_video_id(id)?;
    let exists: bool = store.conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM tracks WHERE video_id=?)",
        [id],
        |r| r.get(0),
    )?;
    if exists {
        return Ok(Err("already in library"));
    }

    let name = Path::new(playlist.trim());
    ensure!(
        name.components().count() > 0
            && name.components().all(|p| matches!(p, Component::Normal(_))),
        "download folder must be inside the tracks directory"
    );
    let dir = root.join(name);
    ensure!(
        cookies.is_file(),
        "YouTube Premium cookies missing: {}",
        cookies.display()
    );
    let url = format!("https://www.youtube.com/watch?v={id}");
    #[derive(Deserialize)]
    struct Probe {
        filename: PathBuf,
    }
    #[derive(Deserialize)]
    struct FileInfo {
        title: String,
        filepath: PathBuf,
    }

    let probe: Probe = yt_dlp(
        &dir,
        cookies,
        &url,
        &["--skip-download", "--print", "%(.{filename})j"],
    )?;
    if probe.filename.with_extension("m4a").exists() {
        return Ok(Err("target exists"));
    }

    fs::create_dir_all(&dir)?;
    let file: FileInfo = yt_dlp(
        &dir,
        cookies,
        &url,
        &[
            "--no-overwrites",
            "--audio-quality",
            "0",
            "--embed-metadata",
            "--parse-metadata",
            "webpage_url:%(meta_comment)s",
            "--print",
            "after_move:%(.{title,filepath})j",
        ],
    )?;
    let path = file.filepath.canonicalize()?;
    ensure!(
        path.starts_with(dir.canonicalize()?) && path.is_file(),
        "yt-dlp produced a path outside the destination"
    );
    Ok(Ok(Downloaded {
        video_id: id.into(),
        playlist: playlist.into(),
        title: file.title,
        path: file.filepath,
    }))
}

fn yt_dlp<T: DeserializeOwned>(dir: &Path, cookies: &Path, url: &str, args: &[&str]) -> Result<T> {
    let output = Command::new("yt-dlp")
        .args(["--no-playlist", "--js-runtimes", "node", "--cookies"])
        .arg(cookies)
        .args([
            "--extractor-args",
            "youtube:player_client=web_music",
            "--format",
            "141/bestaudio[ext=m4a]/bestaudio",
            "--windows-filenames",
            "--extract-audio",
            "--audio-format",
            "m4a",
            "--paths",
        ])
        .arg(dir)
        .args(["--output", "%(artist,uploader).60s - %(title).80s.%(ext)s"])
        .args(args)
        .arg(url)
        .output()
        .context("run yt-dlp with FFmpeg on PATH")?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!("{}", stderr.trim());
    }
    let stdout = String::from_utf8(output.stdout)?;
    let line = stdout
        .lines()
        .rev()
        .find(|line| line.trim_start().starts_with('{'))
        .context("yt-dlp returned no file details")?;
    Ok(serde_json::from_str(line)?)
}
