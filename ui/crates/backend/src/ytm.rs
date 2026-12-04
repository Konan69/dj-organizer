
use crate::{Backend, Outcome, Req};

pub(crate) fn handle(_b: &Backend, req: &Req) -> Option<Outcome> {
    let first = *req.segs.first()?;
    if !(first == "ytm" || first == "download") {
        return None;
    }
    Some(Err(format!("ytm: not ported yet: {} {}", req.method, req.path)))
}
