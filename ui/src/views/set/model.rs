use dj_backend::prep::{Point, PointKind};

pub(super) fn choices(duration: f64, mut anchors: Vec<Point>, incoming: bool) -> Vec<Point> {
    if !duration.is_finite() || duration <= 0.0 {
        return Vec::new();
    }
    anchors.retain(|a| {
        (0.0..duration).contains(&a.time)
            && if incoming {
                a.time <= duration / 3.0
            } else {
                a.time >= duration * 2.0 / 3.0
            }
    });
    let preferred = if incoming { "intro" } else { "outro" };
    let priority = |a: &Point| {
        if a.kind == PointKind::Cue {
            0
        } else if a
            .label
            .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
            .next()
            .is_some_and(|word| word.eq_ignore_ascii_case(preferred))
        {
            1
        } else {
            2
        }
    };
    anchors.sort_by(|a, b| {
        priority(a).cmp(&priority(b)).then_with(|| {
            if incoming {
                a.time.total_cmp(&b.time)
            } else {
                b.time.total_cmp(&a.time)
            }
        })
    });
    let mut chosen: Vec<Point> = Vec::new();
    for anchor in anchors {
        if chosen.iter().all(|a| (a.time - anchor.time).abs() >= 1.0) {
            chosen.push(anchor);
            if chosen.len() == 3 {
                break;
            }
        }
    }
    chosen.sort_by(|a, b| a.time.total_cmp(&b.time));
    chosen
}
