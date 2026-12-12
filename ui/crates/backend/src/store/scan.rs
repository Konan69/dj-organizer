use crate::Backend;
use crate::paths::library_dir;
use crate::paths::wsl_to_windows;
use crate::rekordbox::path_key;
use crate::store::{Store, now, set_meta};
use anyhow::Context;
use lofty::file::{AudioFile, TaggedFileExt};
use lofty::tag::Accessor;
use regex::Regex;
use rusqlite::params;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::Command;
use std::sync::LazyLock;
use xxhash_rust::xxh64::xxh64;

static YOUTUBE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:youtube\.com/watch\?v=|youtu\.be/)([A-Za-z0-9_-]{11})").unwrap()
});
static VIDEO_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s*\[[A-Za-z0-9_-]{11}\]$").unwrap());
static FILENAME_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\s*[(\[]\s*(official\s*(music\s*)?(video|audio|visualizer)|lyrics?(\s*video)?|4k|hd|hq|free\s*download|out\s*now|extended\s*mix|radio\s*edit)\s*[)\]]").unwrap()
});

struct Known {
    id: i64,
    size: Option<i64>,
    hashed: bool,
}

#[derive(Serialize)]
pub struct ScanSummary {
    pub added: usize,
    pub missing: usize,
    pub total: i64,
    pub hashed: usize,
}

impl Store {
    pub fn scan(&mut self, root: &Path) -> anyhow::Result<ScanSummary> {
        self.rescan(root, false)
    }

    pub fn rescan(&mut self, root: &Path, full: bool) -> anyhow::Result<ScanSummary> {
        let root = std::path::absolute(root)?;
        let prefix = format!(
            "{}/",
            path_key(&root.to_string_lossy()).trim_end_matches('/')
        );
        let files = fs::read_dir(&root).with_context(|| format!("open {}", root.display()))?;
        let tx = self.conn.transaction()?;
        let mut known = HashMap::new();
        {
            let mut query = tx.prepare(
                "SELECT id,path,CASE WHEN bitrate IS NOT NULL THEN size END,content_hash IS NOT NULL AND hashed_at IS NOT NULL
                 FROM tracks ORDER BY missing,id",
            )?;
            let mut rows = query.query([])?;
            while let Some(row) = rows.next()? {
                let path: String = row.get(1)?;
                known.entry(path_key(&path)).or_insert(Known {
                    id: row.get(0)?,
                    size: row.get(2)?,
                    hashed: row.get(3)?,
                });
            }
        }
        let mut seen = HashSet::new();
        let (mut added, mut hashed, mut missing) = (0, 0, 0);
        let mut hash_buffer = vec![0; 1 << 20];
        let at = now();

        let mut dirs = vec![files];
        while let Some(entries) = dirs.pop() {
            for entry in entries {
                let entry = entry?;
                let file_type = entry.file_type()?;
                let name = entry.file_name();
                let filename = name.to_string_lossy();
                if file_type.is_dir() {
                    if !filename.starts_with('.')
                        && !matches!(filename.as_ref(), "_TRASH" | "PioneerDJ" | "rekordbox")
                    {
                        dirs.push(fs::read_dir(entry.path())?);
                    }
                    continue;
                }
                let path = entry.path();
                let ext = path
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                if !matches!(
                    ext.as_str(),
                    "m4a" | "webm" | "mp3" | "wav" | "aiff" | "flac"
                ) {
                    continue;
                }
                let stored_path = wsl_to_windows(&path.to_string_lossy());
                let key = path_key(&stored_path);
                if !seen.insert(key.clone()) {
                    continue;
                }
                let folder = path
                    .parent()
                    .unwrap()
                    .strip_prefix(&root)?
                    .to_string_lossy()
                    .replace('\\', "/");
                let existing = known.get(&key);
                let Ok(metadata) = fs::metadata(&path) else {
                    continue;
                };
                let size = metadata.len() as i64;
                let same_size = existing.is_some_and(|track| track.size == Some(size));
                let unchanged = !full && same_size;
                let id = if let Some(track) = existing.filter(|_| unchanged) {
                    tx.execute(
                        "UPDATE tracks SET path=?,filename=?,folder=?,missing=0 WHERE id=?
                         AND (path<>? OR missing<>0 OR folder IS NOT ? OR filename<>?)",
                        params![
                            stored_path,
                            filename,
                            folder,
                            track.id,
                            stored_path,
                            folder,
                            filename
                        ],
                    )?;
                    track.id
                } else {
                    let audio = lofty::read_from_path(&path).ok();
                    let tags = audio
                        .as_ref()
                        .and_then(|audio| audio.primary_tag().or_else(|| audio.first_tag()));
                    let comment = tags.and_then(|tag| tag.comment());
                    let video_id = comment.as_deref().and_then(youtube_id);
                    let fallback = match ext.as_str() {
                        "webm" => probe_tags(&path),
                        "flac" if video_id.is_none() => probe_tags(&path),
                        _ => ProbeTags::default(),
                    };
                    let (guess_artist, guess_title) = filename_tags(&path);
                    let title = tags
                        .and_then(|tag| tag.title())
                        .map(|value| value.into_owned())
                        .or(fallback.title)
                        .unwrap_or(guess_title);
                    let artist = tags
                        .and_then(|tag| tag.artist())
                        .map(|value| value.into_owned())
                        .or(fallback.artist)
                        .or(guess_artist);
                    let album = tags.and_then(|tag| tag.album());
                    let genre = tags.and_then(|tag| tag.genre());
                    let duration = audio
                        .as_ref()
                        .map(|file| file.properties().duration().as_secs_f64())
                        .filter(|seconds| *seconds > 0.0)
                        .or(fallback.duration)
                        .map(|seconds| (seconds * 100.0).round() / 100.0);
                    let bitrate = audio
                        .as_ref()
                        .and_then(|file| file.properties().audio_bitrate())
                        .filter(|&kbps| kbps > 0)
                        .map(i64::from)
                        .or_else(|| {
                            duration.filter(|&s| s > 0.0).map(|s| (size as f64 * 8.0 / s / 1000.0).round() as i64)
                        });
                    let video_id = video_id.or(fallback.video_id);
                    let id = tx.query_row(
                        "INSERT INTO tracks(id,path,filename,folder,ext,title,artist,album,genre,duration,
                                            bitrate,size,video_id,added_at)
                         VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?)
                         ON CONFLICT(id) DO UPDATE SET path=excluded.path,filename=excluded.filename,
                         folder=excluded.folder,ext=excluded.ext,title=excluded.title,artist=excluded.artist,
                         album=excluded.album,genre=excluded.genre,duration=excluded.duration,bitrate=excluded.bitrate,
                         size=excluded.size,video_id=excluded.video_id,missing=0,
                         content_hash=CASE WHEN tracks.size=excluded.size THEN tracks.content_hash END,
                         hash_scope=CASE WHEN tracks.size=excluded.size THEN tracks.hash_scope END,
                         hashed_at=CASE WHEN tracks.size=excluded.size THEN tracks.hashed_at END RETURNING id",
                        params![existing.map(|t| t.id), stored_path, filename, folder, ext, title, artist,
                            album, genre, duration, bitrate, size, video_id, at],
                        |row| row.get::<_, i64>(0),
                    )?;
                    if existing.is_none() {
                        added += 1;
                    }
                    id
                };
                if (!same_size || !existing.is_some_and(|track| track.hashed))
                    && let Ok((hash, scope)) = content_hash(&path, metadata.len(), &mut hash_buffer)
                {
                    tx.execute(
                        "UPDATE tracks SET content_hash=?,hash_scope=?,hashed_at=? WHERE id=?",
                        params![hash, scope, at, id],
                    )?;
                    hashed += 1;
                }
            }
        }

        for (path, track) in known {
            if path.starts_with(&prefix) && !seen.contains(&path) {
                tx.execute("UPDATE tracks SET missing=1 WHERE id=?", [track.id])?;
                missing += 1;
            }
        }
        set_meta(&tx, "last_scan", &at.to_string())?;
        let total: i64 =
            tx.query_row("SELECT COUNT(*) FROM tracks WHERE missing=0", [], |row| {
                row.get(0)
            })?;
        tx.commit()?;
        Ok(ScanSummary {
            added,
            missing,
            total,
            hashed,
        })
    }
}

fn youtube_id(value: &str) -> Option<String> {
    YOUTUBE.captures(value).map(|matches| matches[1].to_owned())
}

#[derive(Default)]
struct ProbeTags {
    title: Option<String>,
    artist: Option<String>,
    duration: Option<f64>,
    video_id: Option<String>,
}

fn probe_tags(path: &Path) -> ProbeTags {
    let mut tags = ProbeTags::default();
    let Ok(output) = Command::new("ffprobe")
        .args([
            "-v",
            "quiet",
            "-show_entries",
            "format=duration:format_tags=title,artist,comment,PURL",
            "-of",
            "default=nw=1",
        ])
        .arg(path)
        .output()
    else {
        return tags;
    };
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.to_ascii_lowercase().as_str() {
            "tag:title" => tags.title = Some(value.to_owned()),
            "tag:artist" => tags.artist = Some(value.to_owned()),
            "duration" => {
                tags.duration = value
                    .parse::<f64>()
                    .ok()
                    .filter(|n| n.is_finite() && *n > 0.0)
            }
            "tag:comment" | "tag:purl" => {
                if let Some(id) = youtube_id(value) {
                    tags.video_id = Some(id);
                }
            }
            _ => {}
        }
    }
    tags
}

fn filename_tags(path: &Path) -> (Option<String>, String) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let stem = VIDEO_SUFFIX.replace(&stem, "");
    let stem = FILENAME_NOISE.replace_all(&stem, "");
    let stem = stem.trim_matches(|ch: char| ch.is_whitespace() || matches!(ch, '-' | '–' | '—'));
    if let Some((artist, title)) = stem.split_once(" - ") {
        let (artist, title) = (artist.trim(), title.trim());
        if !artist.is_empty() && artist.encode_utf16().count() <= 45 && !title.is_empty() {
            return (Some(artist.to_owned()), title.to_owned());
        }
    }
    (None, stem.to_owned())
}

fn content_hash(path: &Path, size: u64, buffer: &mut [u8]) -> io::Result<(String, &'static str)> {
    let mut file = File::open(path)?;
    let (start, end, scope) = match mdat_range(&mut file, size)? {
        Some((start, end)) => (start, end, "mdat"),
        None => (0, size, "file"),
    };
    file.seek(SeekFrom::Start(start))?;
    let mut remaining = end - start;
    let mut hash = 0;
    while remaining != 0 {
        let length = remaining.min(buffer.len() as u64) as usize;
        file.read_exact(&mut buffer[..length])?;
        hash = xxh64(&buffer[..length], hash);
        remaining -= length as u64;
    }
    Ok((format!("{hash:016x}"), scope))
}

fn mdat_range(file: &mut File, size: u64) -> io::Result<Option<(u64, u64)>> {
    let mut header = [0; 8];
    if size < 8 {
        return Ok(None);
    }
    file.read_exact(&mut header)?;
    if &header[4..] != b"ftyp" {
        return Ok(None);
    }

    let mut offset = 0;
    while size - offset >= 8 {
        file.seek(SeekFrom::Start(offset))?;
        file.read_exact(&mut header)?;
        let kind = &header[4..];
        let len = u32::from_be_bytes(header[..4].try_into().unwrap());
        let (length, header_size) = match len {
            0 => (size - offset, 8),
            1 if size - offset >= 16 => {
                let mut extended = [0; 8];
                file.read_exact(&mut extended)?;
                (u64::from_be_bytes(extended), 16)
            }
            1 => return Ok(None),
            len => (u64::from(len), 8),
        };
        if length < header_size {
            return Ok(None);
        }
        let end = offset + length.min(size - offset);
        if kind == b"mdat" {
            return Ok(Some((offset + header_size, end)));
        }
        offset = end;
    }
    Ok(None)
}

impl Backend {
    pub fn rescan(&self, full: bool) -> anyhow::Result<ScanSummary> {
        let mut store = self.store.lock().unwrap();
        let last_id: i64 = store.conn.query_row("SELECT COALESCE(MAX(id),0) FROM tracks", [], |r| r.get(0))?;
        let summary = store.rescan(&library_dir()?, full)?;
        if summary.added > 0 {
            store.conn.execute(
                "INSERT INTO memberships(playlist_id,track_id,sort)
                 SELECT p.id,t.id,COALESCE((SELECT MAX(sort) FROM memberships WHERE playlist_id=p.id),0)
                        + ROW_NUMBER() OVER (PARTITION BY p.id ORDER BY t.id)
                 FROM tracks t JOIN playlists p ON p.name=t.folder
                 WHERE t.id>? AND t.video_id IS NOT NULL
                   AND p.id IN (SELECT local_playlist_id FROM ytm_playlists)",
                [last_id],
            )?;
        }
        Ok(summary)
    }
}
