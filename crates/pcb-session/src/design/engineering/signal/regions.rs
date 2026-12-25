//! Partition raw missing intervals. Pad copper has priority over a repeated
//! pin link, then the local escape envelope, then the rest of the route.
//! No region is subtracted from a rule measurement.
use super::{P, Span, Trace, Value, dot, end, json, layer, n, pos, rows, sub, xy};
use crate::design::{geometry, routing};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

pub(super) const NAMES: [&str; 4] = ["trunk", "breakout", "branch", "pad"];
type Node = usize;
type Section = (usize, Point, Point);
type Graph = Vec<Vec<(Node, Section, u64)>>;
type Point = [i64; 2];

pub(super) struct Map<'a> {
    pads: Vec<&'a Value>,
    branch: BTreeSet<Section>,
}

fn between(p: Point, a: Point, b: Point) -> bool {
    let delta = |v: Point, i: usize| i128::from(v[i]) - i128::from(a[i]);
    (0..2).all(|k| (a[k].min(b[k])..=a[k].max(b[k])).contains(&p[k]))
        && delta(p, 0) * delta(b, 1) == delta(p, 1) * delta(b, 0)
}

// A node represents a contacted land, barrel, or same-layer junction.
// Split T junctions before looking for the path joining duplicated pins.
fn graph(lines: &[Trace<'_>], terminals: &[&Value]) -> Graph {
    let mut nodes = BTreeMap::new();
    for t in lines {
        let face = layer(t.object);
        for p in [xy(t.object), end(t.object)] {
            let next = nodes.len() + terminals.len();
            nodes.entry((face, p)).or_insert_with(|| {
                terminals
                    .iter()
                    .position(|o| routing::on_layer(o, face) && geometry::covers(o, p))
                    .unwrap_or(next)
            });
        }
    }
    let mut edges = vec![vec![]; nodes.len() + terminals.len()];
    for (id, line) in lines.iter().enumerate() {
        let o = line.object;
        let (a, b) = (xy(o), end(o));
        let mut prev: Option<(usize, Point)> = None;
        for (&(_, p), &v) in nodes.range((layer(o), a.min(b))..=(layer(o), a.max(b))) {
            if !between(p, a, b) {
                continue;
            }
            if let Some((u, q)) = prev
                && u != v
            {
                let cost = super::length(sub(pos(p), pos(q))).round() as u64;
                let section = (id, q, p);
                edges[u].push((v, section, cost));
                edges[v].push((u, section, cost));
            }
            prev = Some((v, p));
        }
    }
    edges
}

fn mark_link(edges: &Graph, pads: usize, src: Node, dst: Node, result: &mut BTreeSet<Section>) {
    let mut cost = vec![u64::MAX; edges.len()];
    let mut previous = vec![None; edges.len()];
    let mut queue = BinaryHeap::from([Reverse((0, src))]);
    cost[src] = 0;
    while let Some(Reverse((at, u))) = queue.pop() {
        if u == dst {
            let mut end = dst;
            while let Some((prior, i)) = previous[end] {
                result.insert(i);
                end = prior;
            }
            break;
        }
        if cost[u] != at || (u < pads && u != src) {
            continue;
        }
        for &(v, id, len) in &edges[u] {
            let next = at.saturating_add(len);
            if next < cost[v] {
                cost[v] = next;
                previous[v] = Some((u, id));
                queue.push(Reverse((next, v)));
            }
        }
    }
}

impl<'a> Map<'a> {
    pub(super) fn new(data: &'a Value, pair: &Value, net: &str, lines: &[Trace<'_>]) -> Self {
        let mate = if pair["positive"] == net {
            &pair["negative"]
        } else {
            &pair["positive"]
        };
        let pads: Vec<_> = rows(data)
            .filter(|o| o["net"] == net && o["type"] == "pad")
            .collect();
        let mut branch = BTreeSet::new();
        // Ambiguous, very large and custom topologies remain in the general
        // measurement. Do not guess a link between unrelated package pins.
        if (3..=64).contains(&pads.len()) && lines.len() <= 512 {
            let mut terminals = pads.clone();
            terminals.extend(rows(data).filter(|o| o["net"] == net && o["type"] == "via"));
            let others: Vec<_> = rows(data)
                .filter(|o| o["net"] == *mate && o["type"] == "pad")
                .collect();
            let mut edges = None;
            for (i, a) in pads.iter().enumerate() {
                for (j, b) in pads.iter().enumerate().skip(i + 1) {
                    if a["parent"].is_string()
                        && a["parent"] == b["parent"]
                        && layer(a) == layer(b)
                        && others.iter().any(|p| {
                            p["parent"] == a["parent"]
                                && layer(p) == layer(a)
                                && between(xy(p), xy(a), xy(b))
                        })
                    {
                        mark_link(
                            edges.get_or_insert_with(|| graph(lines, &terminals)),
                            pads.len(),
                            i,
                            j,
                            &mut branch,
                        );
                    }
                }
            }
        }
        Self { pads, branch }
    }

    pub(super) fn bands(&self, t: &Trace<'_>, index: usize) -> Bands {
        let mut result = Bands::default();
        // A tee can fall in the middle of an unsplit trace. Only the
        // subinterval used by the pin-to-pin path belongs to the branch.
        for &(_, a, b) in self
            .branch
            .range((index, [i64::MIN; 2], [i64::MIN; 2])..=(index, [i64::MAX; 2], [i64::MAX; 2]))
        {
            let project = |p| dot(sub(pos(p), t.a), t.dir).clamp(0., t.len);
            let (a, b) = (project(a), project(b));
            result.0.push((a.min(b), a.max(b), 2));
        }
        for pad in &self.pads {
            if !routing::on_layer(pad, layer(t.object)) || pad.get("contours").is_some() {
                continue;
            }
            let (sin, cos) = (n(pad, "rotation", 0) as f64).to_radians().sin_cos();
            let rotate = |[x, y]: P| [x * cos + y * sin, -x * sin + y * cos];
            let origin = rotate(sub(t.a, pos(xy(pad))));
            let direction = rotate(t.dir);
            let [w, h] = ["w", "h"].map(|k| n(pad, k, 0) as f64 / 2.);
            if w.min(h) <= 0. {
                continue;
            }
            let extra = 2. * w.max(h);
            if let Some((lo, hi)) = rect(origin, direction, [w + extra, h + extra], t.len) {
                result.0.push((lo, hi, 1));
            }
            let hit = match pad["shape"].as_str().unwrap_or("rect") {
                "polygon" => {
                    if let Some(path) = geometry::pad_polygon(pad) {
                        for interval in
                            geometry::polygon_crossings(path, t.a, t.dir).chunks_exact(2)
                        {
                            let (lo, hi) = (interval[0].max(0.), interval[1].min(t.len));
                            if hi > lo {
                                result.0.push((lo, hi, 3));
                            }
                        }
                    }
                    continue;
                }
                "rect" => rect(origin, direction, [w, h], t.len),
                "round" | "circle" if n(pad, "w", 0) == n(pad, "h", 0) => {
                    let mid = -dot(origin, direction);
                    let r = w * w - dot(origin, origin) + mid * mid;
                    (r > 0.).then(|| ((mid - r.sqrt()).max(0.), (mid + r.sqrt()).min(t.len)))
                }
                _ => None,
            };
            if let Some((lo, hi)) = hit
                && hi > lo
            {
                result.0.push((lo, hi, 3));
            }
        }
        result
    }
}

fn rect(a: P, d: P, half: P, len: f64) -> Option<Span> {
    let (mut lo, mut hi) = (0.0_f64, len);
    for k in 0..2 {
        if d[k].abs() < 1e-10 {
            if a[k].abs() > half[k] {
                return None;
            }
        } else {
            let [p, q] = [-half[k], half[k]].map(|x| (x - a[k]) / d[k]);
            lo = lo.max(p.min(q));
            hi = hi.min(p.max(q));
        }
    }
    (hi > lo).then_some((lo, hi))
}

#[derive(Default)]
pub(super) struct Bands(Vec<(f64, f64, usize)>);
impl Bands {
    pub(super) fn split(&self, lo: f64, hi: f64) -> Vec<(f64, f64, usize)> {
        let mut cuts = vec![lo, hi];
        for &(a, b, _) in &self.0 {
            cuts.extend([a, b].into_iter().filter(|&x| lo < x && x < hi));
        }
        cuts.sort_unstable_by(f64::total_cmp);
        let mut result = Vec::new();
        for ab in cuts.windows(2).filter(|s| s[1] > s[0]) {
            let kind = self
                .0
                .iter()
                .filter(|&&(a, b, _)| a <= ab[0] && b >= ab[1])
                .map(|s| s.2)
                .max()
                .unwrap_or(0);
            if let Some((_, stop, k)) = result.last_mut()
                && *k == kind
            {
                *stop = ab[1];
            } else {
                result.push((ab[0], ab[1], kind));
            }
        }
        result
    }
}

pub(super) fn totals(lengths: [f64; 4], total: i64) -> Value {
    let mut result = json!({});
    let mut sum = 0.;
    let mut prev = 0;
    for (name, value) in NAMES.iter().zip(lengths) {
        sum += value;
        let next = (sum.round() as i64).min(total);
        result[*name] = json!(next - prev);
        prev = next;
    }
    // Fractions below half a nanometre can be present in the raw union.
    result["trunk"] = json!(result["trunk"].as_i64().unwrap_or(0) + total - prev);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pad(x: i64, y: i64, net: &str, part: &str) -> Value {
        json!({"type":"pad","id":format!("pad{x}/{y}"),"parent":part,"net":net,"layer":"F.Cu","x":x,"y":y,"w":200_000,"h":200_000})
    }
    fn track(a: Point, b: Point) -> Value {
        json!({"type":"track","id":format!("line{a:?}"),"net":"leg","layer":"F.Cu","x":a[0],"y":a[1],"x2":b[0],"y2":b[1],"width":150_000})
    }
    fn inspect(mut objects: Vec<Value>) -> Value {
        objects.push(
            json!({"type":"track","id":"mate","net":"other","layer":"F.Cu",
            "x":0,"x2":90_000_000,"y":8_000_000,"y2":8_000_000,"width":150_000}),
        );
        let data = json!({"objects":objects,"rules":{"differential_pairs":[{"name":"q","positive":"leg","negative":"other","max_gap":200_000}]}});
        let mut issues = vec![];
        let pairs = super::super::inspect(&data, &serde_json::Value::Null, &mut issues);
        let result = &pairs[0]["nets"][0];
        assert!(
            issues
                .iter()
                .any(|d| d["code"] == "PAIR_UNCOUPLED" && d["actual_nm"] == result["uncoupled_nm"])
        );
        result.clone()
    }
    #[test]
    fn duplicate_pin_path_stops_at_tee_on_unsplit_reversed_trace() {
        let result = inspect(vec![
            pad(0, 0, "leg", "J"),
            pad(1_000_000, 0, "other", "J"),
            pad(2_000_000, 0, "leg", "J"),
            pad(0, 5_000_000, "leg", "K"),
            track([0, 5_000_000], [0, 0]),
            track([0, 1_000_000], [2_000_000, 1_000_000]),
            track([2_000_000, 1_000_000], [2_000_000, 0]),
        ]);
        assert_eq!(result["uncoupled_nm"], 8_000_000);
        assert_eq!(
            result["uncoupled_by_region_nm"],
            json!({"pad":300_000,"trunk":3_700_000,"branch":3_800_000,"breakout":200_000})
        );
    }
    #[test]
    fn detail_limit_does_not_clip_any_totals() {
        let objects = (0..80)
            .map(|i| track([i * 1_000_000, 0], [(i + 1) * 1_000_000, 0]))
            .collect();
        let result = inspect(objects);
        assert_eq!(result["uncoupled_spans"].as_array().unwrap().len(), 64);
        assert_eq!(result["uncoupled_span_count"], 80);
        assert_eq!(result["uncoupled_by_region_nm"]["trunk"], 80_000_000);
        assert_eq!(result["uncoupled_nm"], 80_000_000);
    }
}

#[cfg(test)]
mod polygon_tests {
    use super::*;

    #[test]
    fn polygon_signal_measurement_keeps_breakout_between_two_copper_intervals() {
        let pad = json!({"type":"pad","layer":"F.Cu","x":0,"y":0,"shape":"polygon",
             "w":200,"h":200,"polygon_nm":[[-100,-100],[100,-100],[100,-40],[20,-40],[20,40],[100,40],[100,100],[-100,100]]});
        let map = Map {
            pads: vec![&pad],
            branch: BTreeSet::new(),
        };
        let wire = json!({"type":"track","layer":"F.Cu","x":60,"y":-120,"x2":60,"y2":120});
        let trace = Trace::from(&wire).unwrap();
        assert_eq!(
            map.bands(&trace, 0).split(0., 240.),
            vec![
                (0., 20., 1),
                (20., 80., 3),
                (80., 160., 1),
                (160., 220., 3),
                (220., 240., 1)
            ]
        );
    }
}
