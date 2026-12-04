use anyhow::Result;
use dj_core::paths::data_dir;
use std::{fs, path::PathBuf};

pub fn get(video_id: &str) -> Result<Option<PathBuf>> {
    super::validate_video_id(video_id)?;
    let dir = data_dir().join("art");
    let jpg = dir.join(format!("{video_id}.jpg"));
    if jpg.is_file() {
        return Ok(Some(jpg));
    }
    let miss = dir.join(format!("{video_id}.miss"));
    if miss.is_file() {
        return Ok(None);
    }

    fs::create_dir_all(dir)?;
    let client = super::http()?;
    for quality in ["maxresdefault", "hqdefault", "mqdefault"] {
        let url = format!("https://i.ytimg.com/vi/{video_id}/{quality}.jpg");
        if let Ok(bytes) = client
            .get(url)
            .send()
            .and_then(|response| response.error_for_status())
            .and_then(|response| response.bytes())
            && bytes.len() >= 2000
        {
            fs::write(&jpg, bytes)?;
            return Ok(Some(jpg));
        }
    }
    fs::write(miss, [])?;
    Ok(None)
}
