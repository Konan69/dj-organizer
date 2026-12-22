use anyhow::{Context, ensure};
use reqwest::Url;
use serde::Deserialize;
use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn valid_video_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub fn video_id(input: &str) -> anyhow::Result<String> {
    let raw = input.trim();
    if valid_video_id(raw) {
        return Ok(raw.into());
    }
    let label: String = raw.chars().take(80).collect();
    let url = if raw.starts_with("http") {
        Url::parse(raw)
    } else {
        Url::parse(&format!("https://{raw}"))
    }
    .with_context(|| format!("Not a YouTube link: {label}"))?;
    let id = if matches!(url.host_str(), Some("youtu.be" | "www.youtu.be")) {
        Some(url.path().trim_start_matches('/').to_owned())
    } else {
        url.query_pairs()
            .find(|(key, _)| key == "v")
            .map(|(_, id)| id.into_owned())
            .or_else(|| {
                let mut segs = url.path_segments()?;
                matches!(segs.next()?, "shorts" | "embed" | "live" | "v")
                    .then(|| segs.next().map(str::to_owned))
                    .flatten()
            })
    };
    id.filter(|id| valid_video_id(id))
        .with_context(|| format!("No video id in {label}"))
}

#[derive(Deserialize)]
struct Chapter {
    start_time: Option<f64>,
    title: Option<String>,
}

#[derive(Deserialize)]
struct Probe {
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    duration: Option<f64>,
    chapters: Option<Vec<Chapter>>,
}

pub(crate) struct Details {
    pub title: String,
    pub channel: Option<String>,
    pub duration: Option<i64>,
    pub chapters: String,
}

pub(crate) fn probe(id: &str) -> anyhow::Result<Details> {
    let ytdlp = std::env::var_os("DJ_YTDLP").unwrap_or_else(|| "yt-dlp".into());
    let output = Command::new(ytdlp)
        .args([
            "--no-warnings",
            "--skip-download",
            "--no-playlist",
            "--dump-single-json",
            &format!("https://www.youtube.com/watch?v={id}"),
        ])
        .output()
        .context("run yt-dlp from PATH")?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    ensure!(
        output.status.success(),
        "{}",
        stderr.trim().lines().last().unwrap_or("yt-dlp failed")
    );
    let Probe {
        title,
        channel,
        uploader,
        duration,
        chapters,
    } = serde_json::from_slice(&output.stdout)?;
    let chapters: Vec<_> = chapters
        .unwrap_or_default()
        .into_iter()
        .filter_map(|c| {
            let title = c.title.filter(|title| !title.is_empty())?;
            Some(json!({"start":c.start_time.unwrap_or_default().round() as i64,"title":title}))
        })
        .collect();
    Ok(Details {
        title: title.unwrap_or_else(|| id.into()),
        channel: channel.or(uploader),
        duration: duration.map(|n| n.round() as i64),
        chapters: serde_json::to_string(&chapters)?,
    })
}

pub struct ArtStats {
    pub have: usize,
    pub unavailable: usize,
}

pub struct WarmedArt {
    pub requested: usize,
    pub fetched: usize,
    pub already_had: usize,
}

pub struct Art {
    dir: PathBuf,
}

impl Art {
    pub fn new(data: &Path) -> Self {
        Self {
            dir: data.join("art"),
        }
    }

    pub(crate) fn cached(&self, id: &str) -> Option<Vec<u8>> {
        if !valid_video_id(id) { return None; }
        fs::read(self.dir.join(format!("{id}.jpg"))).ok()
    }

    pub fn get(&self, id: &str) -> anyhow::Result<Vec<u8>> {
        ensure!(valid_video_id(id), "no art");
        let jpg = self.dir.join(format!("{id}.jpg"));
        let miss = self.dir.join(format!("{id}.miss"));
        match fs::read(&jpg) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        ensure!(!miss.is_file(), "no art");
        static CLIENT: std::sync::LazyLock<reqwest::Result<reqwest::blocking::Client>> =
            std::sync::LazyLock::new(|| reqwest::blocking::Client::builder().build());
        let client = CLIENT.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
        fs::create_dir_all(&self.dir)?;
        for quality in ["maxresdefault", "hqdefault", "mqdefault"] {
            if let Ok(response) = client
                .get(format!("https://i.ytimg.com/vi/{id}/{quality}.jpg"))
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                && let Ok(bytes) = response.bytes()
                && bytes.len() >= 2000
            {
                fs::write(jpg, &bytes)?;
                return Ok(bytes.to_vec());
            }
        }
        fs::write(miss, [])?;
        anyhow::bail!("no art")
    }

    pub fn stats(&self) -> anyhow::Result<ArtStats> {
        let entries = match fs::read_dir(&self.dir) {
            Ok(entries) => Some(entries),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let mut have = 0;
        let mut unavailable = 0;
        for entry in entries.into_iter().flatten() {
            match entry?.path().extension().and_then(|s| s.to_str()) {
                Some("jpg") => have += 1,
                Some("miss") => unavailable += 1,
                _ => {}
            }
        }
        Ok(ArtStats { have, unavailable })
    }

    pub fn warm(&self, ids: &[String]) -> WarmedArt {
        let mut already_had = 0;
        let mut fetched = 0;
        for id in ids {
            if !valid_video_id(id) {
                continue;
            }
            if self.dir.join(format!("{id}.jpg")).is_file()
                || self.dir.join(format!("{id}.miss")).is_file()
            {
                already_had += 1;
            } else if self.get(id).is_ok() {
                fetched += 1;
            }
        }
        WarmedArt {
            requested: ids.len(),
            fetched,
            already_had,
        }
    }
}
