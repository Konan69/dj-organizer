use std::path::PathBuf;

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

pub fn wsl_to_windows(path: &str) -> String {
    match path.strip_prefix("/mnt/") {
        Some(rest)
            if rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && rest.as_bytes().get(1) == Some(&b'/') =>
        {
            let drive = rest[..1].to_ascii_uppercase();
            format!("{drive}:\\{}", rest[2..].replace('/', "\\"))
        }
        _ => path.to_string(),
    }
}

pub fn library_dir() -> anyhow::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("DJ_LIBRARY_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .ok_or_else(|| anyhow::anyhow!("Set DJ_LIBRARY_DIR to the music library folder"))?;
    Ok(PathBuf::from(home).join("Music").join("tracks"))
}

pub fn local_path(path: &str) -> String {
    if cfg!(target_os = "linux") {
        windows_to_wsl(path)
    } else {
        path.to_owned()
    }
}

pub fn windows_to_wsl(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/')
    {
        let drive = char::from(bytes[0].to_ascii_lowercase());
        return format!("/mnt/{drive}/{}", path[3..].replace('\\', "/"));
    }
    path.to_owned()
}
