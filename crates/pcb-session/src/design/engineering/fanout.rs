//! Matched breakouts between rows of different pitch, with a bounded
//! search over shared lanes. Both members are validated as one transaction.
use super::{HashSet, Result, Value, geometry, items, json, n, routing, rows, text, traces, xy};
type P = [i64; 2];

fn length(path: &[P]) -> f64 {
    path.windows(2)
        .map(|s| (s[1][0].abs_diff(s[0][0]) as f64).hypot(s[1][1].abs_diff(s[0][1]) as f64))
        .sum()
}
pub(super) fn extent(p: &Value, axis: usize) -> i64 {
    if let Some(path) = geometry::pad_polygon(p) {
        let center = xy(p)[axis];
        return path
            .iter()
            .map(|v| (v[axis] - center).abs())
            .max()
            .unwrap_or(0);
    }
    let swap = usize::from(n(p, "rotation", 0).rem_euclid(180) == 90);
    n(p, ["w", "h"][swap ^ axis], n(p, "diameter", 0)) / 2
}
fn escape(from: P, to: P, axis: usize, lane: i64, leads: [i64; 2]) -> Option<Vec<P>> {
    let transverse = 1 - axis;
    let sign = (to[axis] - from[axis]).signum();
    let mut start = from;
    let mut end = to;
    start[axis] += sign * leads[0];
    end[axis] -= sign * leads[1];
    let mut entry = start;
    entry[axis] += sign * (start[transverse] - lane).abs();
    entry[transverse] = lane;
    let mut exit = end;
    exit[axis] -= sign * (end[transverse] - lane).abs();
    exit[transverse] = lane;
    if sign * (exit[axis] - entry[axis]) <= 0 {
        return None;
    }
    let mut points = vec![from];
    if start[transverse] != lane {
        points.extend([start, entry]);
    }
    if end[transverse] != lane {
        points.extend([exit, end]);
    }
    points.push(to);
    points.dedup();
    Some(points)
}
fn candidate_lanes(points: &[P], k: usize, offset: i64) -> Vec<i64> {
    let start = points[0][k];
    let end = points[1][k];
    let paired_start = points[2][k] - offset;
    let paired_end = points[3][k] - offset;
    let center = (start + end + paired_start + paired_end) / 4;
    let mut lanes = vec![
        start,
        end,
        paired_start,
        paired_end,
        center,
        (start + paired_start) / 2,
        (end + paired_end) / 2,
    ];
    for j in -12..=12 {
        lanes.push(center + j * 100_000);
    }
    lanes.sort_unstable();
    lanes.dedup();
    lanes
}

pub(super) fn route(data: &mut Value, p: &Value) -> Result<Value> {
    traces::safe_coords(data)?;
    let ids = p["ids"]
        .as_array()
        .filter(|v| v.len() == 4)
        .ok_or("按正负网络分别选择起止焊盘")?;
    let pads: Vec<_> = ids
        .iter()
        .map(|id| {
            rows(data)
                .find(|o| o["type"] == "pad" && o["id"] == *id)
                .ok_or("差分端点必须是焊盘")
        })
        .collect::<std::result::Result<_, _>>()?;
    let face = traces::pair_layer(data, p, &pads)?;
    let nets = [text(pads[0], "net")?, text(pads[2], "net")?];
    if nets[0] == nets[1] || pads[1]["net"] != nets[0] || pads[3]["net"] != nets[1] {
        return Err("差分焊盘与网络不匹配".into());
    }
    let (width, gap) = traces::pair_dimensions(&data["rules"], p, nets[0], nets[1], &face)?;
    let points = pads.iter().map(|v| xy(v)).collect::<Vec<_>>();
    let axis = if points[0][0] == points[2][0] && points[1][0] == points[3][0] {
        0
    } else if points[0][1] == points[2][1] && points[1][1] == points[3][1] {
        1
    } else {
        return Err("每端两焊盘须位于同一行或同一列".into());
    };
    let k = 1 - axis;
    let dir = (points[2][k] - points[0][k]).signum();
    let pitch = width + gap;
    let mut leads = [0; 2];
    for i in 0..2 {
        if dir * (points[i + 2][k] - points[i][k]) < pitch {
            return Err("焊盘间距不足或差分线需交叉".into());
        }
        leads[i] = extent(pads[i], axis).max(extent(pads[i + 2], axis)) + gap;
    }
    let mut choices = Vec::new();
    for lane in candidate_lanes(&points, k, dir * pitch) {
        let Some(upper) = escape(points[0], points[1], axis, lane, leads) else {
            continue;
        };
        let Some(lower) = escape(points[2], points[3], axis, lane + dir * pitch, leads) else {
            continue;
        };
        let lengths = [length(&upper), length(&lower)];
        let skew = (lengths[0] - lengths[1]).abs();
        let cost =
            (lengths[0] + lengths[1] + 2. * skew + 10_000. * (upper.len() + lower.len()) as f64)
                as i64;
        choices.push((cost, skew, [upper, lower]));
    }
    choices.sort_by_key(|c| c.0);
    let raw = routing::actual_layer(data, &face);
    let scene = super::detours::scene(data, nets, &face);
    let ignore = HashSet::new();
    let clear = super::detours::check(&scene, &ignore, 0);
    // Preserve established direct/fanout routes when possible. Defer
    // the cost of the obstacle graph until all single lanes have failed.
    let detour = std::iter::once_with(|| {
        let lines = super::detours::paths(
            &scene,
            [[pads[0], pads[1]], [pads[2], pads[3]]],
            &face,
            width,
            gap,
            &ignore,
        )?;
        let skew = (length(&lines[0]) - length(&lines[1])).abs();
        Some(("coupled_detour", skew, lines))
    })
    .flatten();
    let lanes = choices
        .into_iter()
        .map(|(_, skew, lines)| ("coupled_fanout", skew, lines));
    for (strategy, skew, lines) in lanes.chain(detour) {
        let mut segments = vec![];
        for (path, net) in lines.iter().zip(nets) {
            segments.extend(
                path.windows(2)
                    .map(|w| traces::track(w[0], w[1], net, &raw, width)),
            );
        }
        if !clear(&segments) {
            continue;
        }
        // The static scene does not contain either of the new legs.
        // Check the requested gap between every pair of segments, including
        // transitions between the diagonal and the horizontal sections.
        let (first, second) = segments.split_at(lines[0].len() - 1);
        if !geometry::route_check(&json!({"objects":first}), &ignore, gap)(second) {
            continue;
        }
        let mut candidate = scene.clone();
        candidate["rules"] = data["rules"].clone();
        items(&mut candidate)?.extend(segments.iter().cloned());
        if super::route_violation(&scene, &candidate).is_some() {
            continue;
        }
        items(data)?.extend(segments.iter().cloned());
        return Ok(
            json!({"segments":segments,"skew_nm":skew.round() as i64,"gap":gap,"strategy":strategy}),
        );
    }
    Err("未找到可用的成对通道。请调整端点或周边铜线后重试。".into())
}
