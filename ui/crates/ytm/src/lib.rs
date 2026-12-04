pub mod download;
pub mod model;
pub mod playlists;
pub mod staging;
pub mod upstream;

use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}
