
use crate::{Backend, Outcome, Req};

pub(crate) fn handle(_b: &Backend, req: &Req) -> Option<Outcome> {
    let first = *req.segs.first()?;
    if !((first == "prep" && req.segs.get(1) != Some(&"analysis")) || first == "suggestions") {
        return None;
    }
    Some(Err(format!("prep: not ported yet: {} {}", req.method, req.path)))
}
