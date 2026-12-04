
use crate::{Backend, Outcome, Req};

pub(crate) fn handle(_b: &Backend, req: &Req) -> Option<Outcome> {
    let first = *req.segs.first()?;
    if !(first == "stores" || first == "plan" || first == "changes" || first == "changes.txt" || first == "apply" || first == "export" || (first == "prep" && req.segs.get(1) == Some(&"analysis"))) {
        return None;
    }
    Some(Err(format!("rekordbox: not ported yet: {} {}", req.method, req.path)))
}
