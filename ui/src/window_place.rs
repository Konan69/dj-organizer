use std::path::{Path, PathBuf};

use rune::WindowPlacement;
use serde::{Deserialize, Serialize};

type Frame = ((i32, i32), (u32, u32));

#[derive(Serialize, Deserialize)]
struct Saved {
    position: (i32, i32),
    content_position: (i32, i32),
    content_size: (u32, u32),
    scale: f64,
    maximized: bool,
    full_screen: bool,
    restore: Option<Frame>,
    display: Option<Frame>,
    work_area: Option<Frame>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("window.json")
}

pub fn load(data_dir: &Path) -> Option<WindowPlacement> {
    let saved: Saved = serde_json::from_slice(&std::fs::read(file(data_dir)).ok()?).ok()?;
    Some(WindowPlacement {
        position: saved.position,
        content_position: saved.content_position,
        content_size: saved.content_size,
        scale: saved.scale,
        maximized: saved.maximized,
        minimized: false,
        full_screen: saved.full_screen,
        restore: saved.restore,
        display: saved.display,
        work_area: saved.work_area,
    })
}

pub fn save(data_dir: &Path, placement: &WindowPlacement) -> anyhow::Result<()> {
    let saved = Saved {
        position: placement.position,
        content_position: placement.content_position,
        content_size: placement.content_size,
        scale: placement.scale,
        maximized: placement.maximized,
        full_screen: placement.full_screen,
        restore: placement.restore,
        display: placement.display,
        work_area: placement.work_area,
    };
    std::fs::write(file(data_dir), serde_json::to_vec(&saved)?)?;
    Ok(())
}
