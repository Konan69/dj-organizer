use std::path::PathBuf;

/// App data dir: `%APPDATA%\dj-organizer` on Windows, `~/.local/share/dj-organizer` elsewhere.
/// `DJ_DATA_DIR` overrides it.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("DJ_DATA_DIR") {
        return PathBuf::from(dir);
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));
    base.join("dj-organizer")
}

pub fn library_db() -> PathBuf {
    data_dir().join("library.db")
}

/// `/mnt/c/Users/x/a.mp3` to `C:\Users\x\a.mp3`. Other paths pass through unchanged.
pub fn wsl_to_windows(path: &str) -> String {
    match path.strip_prefix("/mnt/") {
        Some(rest) if rest.len() >= 2 && rest.as_bytes()[1] == b'/' => {
            let drive = rest[..1].to_ascii_uppercase();
            format!("{drive}:\\{}", rest[2..].replace('/', "\\"))
        }
        _ => path.to_string(),
    }
}
