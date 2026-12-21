//! Optional coupled-length spacing rule. Bucket by face and primitive
//! direction and sweep the perpendicular projection before comparing spans.
use super::{
    Checks, Findings, Point, Value, end, inspect, json, layer, list, n, rows, settings, width, xy,
};
use std::collections::BTreeMap;

struct Segment<'a> {
    o: &'a Value,
    net: &'a str,
    offset: f64,
    low: f64,
    high: f64,
    width: f64,
}

fn projection(p: Point, dir: (f64, f64)) -> f64 {
    dir.0 * p[0] as f64 + dir.1 * p[1] as f64
}
fn direction(a: Point, b: Point) -> Option<(i64, i64)> {
    let (lo, hi) = (a.min(b), a.max(b));
    let dx = hi[0].checked_sub(lo[0])?;
    let dy = hi[1].checked_sub(lo[1])?;
    let (mut gcd, mut rem) = (dx, dy.checked_abs()?);
    while rem > 0 {
        (gcd, rem) = (rem, gcd % rem);
    }
    (gcd > 0).then(|| (dx / gcd, dy / gcd))
}
fn check(s: &Segment, t: &Segment, cfg: &Value, rules: &Value, results: &mut Findings) {
    let Some(factor) = cfg["parallel_gap_widths"].as_f64().filter(|v| *v > 0.) else {
        return;
    };
    let overlap = s.high.min(t.high) - s.low.max(t.low);
    if overlap < 1e-6 || overlap + 1e-6 < n(cfg, "parallel_min_overlap_nm", 0) as f64 {
        return;
    }
    let gap = (s.offset - t.offset).abs() - s.width.midpoint(t.width);
    let limit = s.width.max(t.width) * factor;
    if gap < limit - 1e-6 {
        let away = if s.offset < t.offset { -1 } else { 1 }
            * if xy(s.o)[0] == end(s.o)[0] { -1 } else { 1 };
        Checks{style:cfg,rules,results}.issue(s.o,"STYLE_PARALLEL","异网平行段铜边间距不足",
            json!({"away":away,"actual_nm":gap.round() as i64,"required_nm":limit.round() as i64,"overlap_nm":overlap.round() as i64,"related_id":t.o["id"]}));
    }
}

pub(super) fn audit(data: &Value, include: impl Fn(&str) -> bool, results: &mut Findings) {
    let rules = &data["rules"];
    let mut styles = BTreeMap::new();
    let mut groups = BTreeMap::new();
    let mut max_width = 0.0_f64;
    let mut max_factor = 0.0_f64;
    for o in rows(data).filter(|o| o["type"] == "track" && !inspect::curved(o)) {
        let Some(net) = o["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let (a, b) = (xy(o), end(o));
        let Some((dx, dy)) = direction(a, b) else {
            continue;
        };
        let norm = (dx as f64).hypot(dy as f64);
        let dir = (dx as f64 / norm, dy as f64 / norm);
        let factor =
            styles.entry(net).or_insert_with(|| settings(rules, net))["parallel_gap_widths"]
                .as_f64()
                .unwrap_or(0.);
        let width = width::width(o) as f64;
        max_factor = max_factor.max(factor);
        max_width = max_width.max(width);
        groups
            .entry((layer(o), dx, dy))
            .or_insert_with(Vec::new)
            .push(Segment {
                o,
                net,
                width,
                low: projection(a.min(b), dir),
                high: projection(a.max(b), dir),
                offset: projection(a, (-dir.1, dir.0)),
            });
    }
    if max_factor <= 0. {
        return;
    }
    for group in groups.values_mut() {
        group.sort_by(|a, b| a.offset.total_cmp(&b.offset));
        for (i, s) in group.iter().enumerate() {
            for t in &group[i + 1..] {
                if t.offset - s.offset > (max_factor + 1.) * max_width {
                    break;
                }
                if s.net == t.net || !include(s.net) && !include(t.net) {
                    continue;
                }
                if list(rules, "differential_pairs").any(|p| {
                    (p["positive"] == s.net && p["negative"] == t.net)
                        || (p["negative"] == s.net && p["positive"] == t.net)
                }) {
                    continue;
                }
                check(s, t, &styles[s.net], rules, results);
                check(t, s, &styles[t.net], rules, results);
            }
        }
    }
}
