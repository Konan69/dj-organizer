
use crate::{Backend, Outcome, Req};

pub(crate) fn handle(_b: &Backend, req: &Req) -> Option<Outcome> {
    let first = *req.segs.first()?;
    if !(first == "state" || first == "track" || first == "playlist" || first == "playlists" || first == "membership" || first == "move" || first == "delete" || first == "duplicates" || first == "ops" || first == "rescan" || first == "learn" || first == "snapshots" || first == "art" || first == "audio") {
        return None;
    }
    Some(Err(format!("library: not ported yet: {} {}", req.method, req.path)))
}

pub(crate) fn audio_path(_b: &Backend, _track: i64) -> Option<String> { todo!("library worker") }
