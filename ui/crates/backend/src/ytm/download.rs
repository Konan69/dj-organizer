use crate::Backend;
use crate::paths::{data_dir, library_dir, wsl_to_windows};
use crate::store::Store;
use crate::ytm::model::{
    DownloadFailure, DownloadFile, DownloadJob, DownloadSkip, DownloadSource, JobState,
};
use anyhow::{Context, Result, bail, ensure};
use indexmap::IndexMap;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
    process::Command,
    sync::{Arc, LazyLock, Mutex, mpsc},
    time::Duration,
};

fn destination(root: &Path, folder: &str) -> Result<PathBuf> {
    ensure!(!folder.is_empty(), "folder required");
    ensure!(
        !folder
            .split(['/', '\\'])
            .any(|part| matches!(part, "." | "..")),
        "folder must not contain . or .. path segments"
    );
    let name = Path::new(folder);
    ensure!(
        name.components()
            .all(|part| matches!(part, Component::Normal(_))),
        "download folder must be inside the tracks directory"
    );
    let mut path = root.to_owned();
    for requested in name.iter() {
        let matching = fs::read_dir(&path)
            .ok()
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok())
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.file_name())
            .filter(|name| {
                name.to_string_lossy().to_lowercase() == requested.to_string_lossy().to_lowercase()
            })
            .min_by_key(|name| name != requested);
        path.push(matching.as_deref().unwrap_or(requested));
    }
    Ok(path)
}

fn download_one(
    id: &str,
    dir: &Path,
    cookies: &Path,
) -> Result<Result<DownloadFile, (&'static str, Option<String>)>> {
    ensure!(
        id.len() == 11
            && id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_'),
        "invalid YouTube video ID"
    );
    ensure!(
        cookies.is_file(),
        "YouTube Premium cookies missing: {}",
        cookies.display()
    );
    let url = format!("https://www.youtube.com/watch?v={id}");
    #[derive(Deserialize)]
    struct Probe {
        filename: PathBuf,
        title: String,
    }
    #[derive(Deserialize)]
    struct FileInfo {
        title: String,
        filepath: PathBuf,
    }

    let probe: Probe = yt_dlp(
        dir,
        cookies,
        &url,
        &["--skip-download", "--print", "%(.{filename,title})j"],
    )?;
    if probe.filename.with_extension("m4a").exists() {
        return Ok(Err(("target exists", Some(probe.title))));
    }

    fs::create_dir_all(&dir)?;
    let file: FileInfo = yt_dlp(
        dir,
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
    Ok(Ok(DownloadFile {
        video_id: id.into(),
        title: file.title,
        path: file.filepath,
    }))
}

fn yt_dlp<T: DeserializeOwned>(dir: &Path, cookies: &Path, url: &str, args: &[&str]) -> Result<T> {
    let executable = std::env::var_os("DJ_YTDLP").unwrap_or_else(|| "yt-dlp".into());
    let node = std::env::var("DJ_NODE").unwrap_or_else(|_| "node".into());
    let output = Command::new(executable)
        .args([
            "--no-playlist",
            "--js-runtimes",
            &format!("node:{node}"),
            "--cookies",
        ])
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

type JobRef = Arc<Mutex<DownloadJob>>;
type JobKey = (PathBuf, String);
static JOBS: LazyLock<Mutex<IndexMap<JobKey, JobRef>>> = LazyLock::new(Mutex::default);

struct Work {
    job: JobRef,
    database: PathBuf,
    source: DownloadSource,
    folder: String,
    root: PathBuf,
    dir: PathBuf,
    staged: bool,
}

static QUEUE: LazyLock<mpsc::Sender<Work>> = LazyLock::new(|| {
    let (sender, receiver) = mpsc::channel::<Work>();
    std::thread::spawn(move || {
        for work in receiver {
            let result = run(&work);
            let mut job = work.job.lock().unwrap();
            job.finished_at = Some(super::now());
            job.state = match result {
                Ok(()) if !work.staged && !job.failed.is_empty() => {
                    job.error = Some(job.failed[0].error.clone());
                    JobState::Error
                }
                Ok(()) => JobState::Done,
                Err(error) => {
                    job.error = Some(error.to_string());
                    JobState::Error
                }
            };
        }
    });
    sender
});

impl Backend {
    pub fn download_jobs(&self) -> Result<Vec<DownloadJob>> {
        let database = self.data_dir.join("library.db");
        Ok(JOBS
            .lock()
            .unwrap()
            .iter()
            .rev()
            .filter(|((path, _), _)| path == &database)
            .map(|(_, job)| job.lock().unwrap().clone())
            .collect())
    }
}

impl Backend {
    pub fn download_job(&self, id: &str) -> Result<DownloadJob> {
        let database = self.data_dir.join("library.db");
        let jobs = JOBS.lock().unwrap();
        let job = jobs
            .get(&(database, id.to_owned()))
            .context("download job not found")?;
        Ok(job.lock().unwrap().clone())
    }
}

impl Backend {
    pub fn download_approved(&self, folder: String) -> Result<DownloadJob> {
        let store = self.store.lock().unwrap();
        let mut query = store.conn.prepare(
            "SELECT video_id FROM ytm_staged WHERE status='approved' AND local_playlist=?
             ORDER BY title,artist,video_id",
        )?;
        let ids: Vec<String> = query
            .query_map([&folder], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        ensure!(!ids.is_empty(), "no approved staged tracks");
        self.enqueue(folder, DownloadSource::Videos(ids), true)
    }
}

impl Backend {
    fn enqueue(&self, folder: String, source: DownloadSource, staged: bool) -> Result<DownloadJob> {
        let database = self.data_dir.join("library.db");
        let total = match &source {
            DownloadSource::Playlist(id) => {
                ensure!(!id.trim().is_empty(), "upstream playlist required");
                0
            }
            DownloadSource::Videos(ids) => {
                ensure!(!ids.is_empty(), "at least one video required");
                ids.len()
            }
        };
        let folder = folder.trim().to_owned();
        let root = std::path::absolute(library_dir()?)?;
        let dir = destination(&root, &folder)?;
        let id = uuid::Uuid::new_v4().to_string();
        let initial = DownloadJob {
            job_id: id.clone(),
            folder: folder.clone(),
            state: JobState::Running,
            total,
            completed: 0,
            skipped: Vec::new(),
            failed: Vec::new(),
            files: Vec::new(),
            started_at: super::now(),
            finished_at: None,
            error: None,
        };
        let job = Arc::new(Mutex::new(initial.clone()));
        let mut jobs = JOBS.lock().unwrap();
        let key = (database.clone(), id);
        QUEUE
            .send(Work {
                job: Arc::clone(&job),
                database,
                source,
                folder,
                root,
                dir,
                staged,
            })
            .map_err(|_| anyhow::anyhow!("download queue stopped"))?;
        jobs.insert(key, job);
        if jobs.len() > 50 {
            jobs.shift_remove_index(0);
        }
        Ok(initial)
    }
}

fn source(conn: &mut Connection, source: &DownloadSource) -> Result<Vec<(String, Option<String>)>> {
    let id = match source {
        DownloadSource::Playlist(id) => id,
        DownloadSource::Videos(ids) => {
            return Ok(ids.iter().cloned().map(|id| (id, None)).collect());
        }
    };
    let fetched: Option<Option<i64>> = conn
        .query_row(
            "SELECT fetched_at FROM ytm_playlists WHERE ytm_id=?",
            [id],
            |row| row.get(0),
        )
        .optional()?;
    if fetched
        .context(format!("unknown upstream playlist {id}"))?
        .unwrap_or_default()
        == 0
    {
        let reply = super::upstream::refresh_playlist(conn, id)?;
        if let Some(error) = reply.errors.first() {
            bail!("{}", error.error);
        }
    }
    let mut query =
        conn.prepare("SELECT video_id,title FROM ytm_tracks WHERE ytm_id=? ORDER BY sort")?;
    Ok(query
        .query_map([id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

fn run(work: &Work) -> Result<()> {
    let mut store = Store::open(&work.database)?;
    let tracks = source(&mut store.conn, &work.source)?;
    work.job.lock().unwrap().total = tracks.len();
    fs::create_dir_all(&work.dir)?;
    let mut seen = HashSet::new();
    let mut attempted = false;
    let cookies = std::env::var_os("DJ_YTM_COOKIES")
        .map(PathBuf::from)
        .unwrap_or_else(|| data_dir().join("cookies/ytm-premium.txt"));
    for (id, title) in tracks {
        let result = if !seen.insert(id.clone()) {
            Ok(Err(("duplicate request", title)))
        } else if let Some(title) = store.conn.query_row(
            "SELECT COALESCE(title,filename) FROM tracks WHERE video_id=? ORDER BY missing,id LIMIT 1",
            [&id],
            |row| row.get(0),
        ).optional()? {
            Ok(Err(("already in library", Some(title))))
        } else {
            if attempted {
                std::thread::sleep(Duration::from_secs(1));
            }
            attempted = true;
            download_one(&id, &work.dir, &cookies)
        };
        let mut job = work.job.lock().unwrap();
        match result {
            Ok(Ok(file)) => job.files.push(file),
            Ok(Err((reason, title))) => job.skipped.push(DownloadSkip {
                video_id: id,
                title,
                reason,
            }),
            Err(error) => job.failed.push(DownloadFailure {
                video_id: id,
                error: error.to_string(),
            }),
        }
        job.completed += 1;
    }
    let has_files = !work.job.lock().unwrap().files.is_empty();
    if has_files {
        store.scan(&work.root)?;
    }
    if has_files || work.staged {
        let folder = &work.folder;
        let tx = store.conn.transaction()?;
        let playlist_id: Option<i64> = tx
            .query_row("SELECT id FROM playlists WHERE name=?", [folder], |row| {
                row.get(0)
            })
            .optional()?;
        for file in &mut work.job.lock().unwrap().files {
            let downloaded_path = wsl_to_windows(&file.path.to_string_lossy());
            let (track_id, path, hash): (i64, String, String) = tx
                .query_row(
                    "SELECT id,path,content_hash FROM tracks
                     WHERE missing=0 AND content_hash IS NOT NULL
                       AND lower(replace(path,char(92),'/'))=lower(replace(?1,char(92),'/'))
                     ORDER BY id LIMIT 1",
                    [&downloaded_path],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?
                .with_context(|| format!("download was not indexed: {}", file.path.display()))?;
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
                    folder,
                    hash,
                    path,
                    file.title,
                    json!({ "videoId": file.video_id }).to_string()
                ],
            )?;
            file.path = PathBuf::from(path);
            if let Some(playlist_id) = playlist_id {
                super::staging::add_membership(&tx, playlist_id, track_id)?;
            }
        }
        if work.staged
            && let DownloadSource::Videos(ids) = &work.source
        {
            ensure!(playlist_id.is_some(), "unknown local playlist {folder}");
            for id in ids {
                let track_id: Option<i64> = tx
                    .query_row(
                        "SELECT id FROM tracks WHERE video_id=? AND missing=0 ORDER BY id LIMIT 1",
                        [id],
                        |row| row.get(0),
                    )
                    .optional()?;
                if let Some(track_id) = track_id {
                    let updated = tx.execute(
                        "UPDATE ytm_staged SET status='downloaded' WHERE video_id=? AND local_playlist=? AND status='approved'",
                        params![id, folder],
                    )?;
                    if updated > 0 {
                        super::staging::add_download_memberships(&tx, folder, id, track_id)?;
                    }
                }
            }
        }
        tx.commit()?;
    }
    Ok(())
}

impl Backend {
    pub fn download(&self, folder: String, source: DownloadSource) -> Result<DownloadJob> {
        self.enqueue(folder, source, false)
    }
}
