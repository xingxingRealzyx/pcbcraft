use super::{Evidence, Value, face, objects, point};

pub(super) fn assess(data: &Value) -> Evidence {
    let mut joints = std::collections::BTreeMap::new();
    let mut straight = 0.0;
    let mut total = 0.0;
    for track in objects(data).filter(|o| o["type"] == "track") {
        if ["mid_x", "mid_y", "points", "pts"]
            .iter()
            .any(|key| track.get(*key).is_some())
        {
            continue;
        }
        let (Some(net), Some(from), Some(to)) = (
            track["net"].as_str().filter(|net| !net.is_empty()),
            point(track, ["x", "y"]),
            point(track, ["x2", "y2"]),
        ) else {
            continue;
        };
        let dx = (to[0] - from[0]) as f64;
        let dy = (to[1] - from[1]) as f64;
        let length = dx.hypot(dy);
        if length == 0.0 {
            continue;
        }
        total += length;
        straight += length * (1.0 + (8.0 * dy.atan2(dx)).cos()) / 2.0;
        for (end, sign) in [(from, 1.0), (to, -1.0)] {
            joints
                .entry((net, face(track), end))
                .or_insert_with(Vec::new)
                .push([sign * dx / length, sign * dy / length]);
        }
    }
    if total == 0.0 {
        return Evidence::default();
    }
    let mut ends = 0usize;
    let mut bends = 0.0;
    for directions in joints.values() {
        if let [a, b] = directions.as_slice() {
            let cosine = -(a[0] * b[0] + a[1] * b[1]);
            let angle = cosine.clamp(-1.0, 1.0).acos();
            bends += (angle / std::f64::consts::FRAC_PI_4).powi(2);
        } else {
            ends += directions.len();
        }
    }
    // Splitting a straight trace must not improve the grade. Count runs
    // between ends and branch points, not raw segment records.
    let runs = (ends / 2).max(1);
    let score =
        (0.35 * straight / total + 0.65 / (1.0 + bends / (4.0 * runs as f64))).clamp(0.0, 1.0);
    Evidence {
        count: runs,
        sum: score * runs as f64,
    }
}
