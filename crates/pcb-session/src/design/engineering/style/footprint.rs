//! Optional footprint-relative checks. Only the tested trace's settings
//! apply. A pad which belongs to a different net is a landmark, not a
//! second offender. Centers are in board coordinates, even on the back.
use super::{
    Checks, Findings, Point, Value, end, geometry, inspect, json, layer, n, routing, rows,
    settings, width, xy,
};
use std::collections::BTreeMap;

// A footprint and its children can be rounded to integer nm separately.
const TOL: i64 = 2;

struct Frame<'a> {
    part: &'a Value,
    origin: Point,
    rotation: i64,
}
impl Frame<'_> {
    fn local(&self, p: Point) -> Point {
        let (x, y) = geometry::rotate(
            (
                i128::from(p[0]) - i128::from(self.origin[0]),
                i128::from(p[1]) - i128::from(self.origin[1]),
            ),
            -self.rotation,
        );
        [x as i64, y as i64]
    }
}

struct Gap<'a> {
    pads: [&'a Value; 2],
    axis: usize,
    row: i64,
    start: i64,
    stop: i64,
}

fn gaps<'a>(frame: &Frame<'_>, pads: &[&'a Value]) -> Vec<Gap<'a>> {
    let mut points: Vec<_> = pads
        .iter()
        .map(|&pad| (frame.local(xy(pad)), pad))
        .collect();
    let mut gaps = vec![];
    for axis in [0, 1] {
        let cross = 1 - axis;
        points.sort_by_key(|(p, _)| p[cross]);
        let mut remaining = points.as_mut_slice();
        while let Some((origin, _)) = remaining.first() {
            let count = remaining.partition_point(|(p, _)| p[cross] - origin[cross] <= TOL);
            let (group, rest) = remaining.split_at_mut(count);
            remaining = rest;
            group.sort_by_key(|(p, _)| p[axis]);
            for pair in group.windows(2) {
                let (left, first) = pair[0];
                let (right, second) = pair[1];
                if right[axis] - left[axis] > TOL {
                    gaps.push(Gap {
                        pads: [first, second],
                        axis,
                        row: (left[cross] + right[cross]) / 2,
                        start: left[axis],
                        stop: right[axis],
                    });
                }
            }
        }
    }
    gaps
}

struct Line<'a> {
    obj: &'a Value,
    start: Point,
    stop: Point,
}
impl Line<'_> {
    fn crossing(&self, gap: &Gap<'_>) -> Option<Point> {
        let axis = gap.axis;
        let cross = 1 - axis;
        let (a, b) = (self.start[cross], self.stop[cross]);
        if a.abs_diff(b) <= TOL as u64 || gap.row < a.min(b) || gap.row > a.max(b) {
            return None;
        }
        let t = (gap.row - a) as f64 / (b - a) as f64;
        let cut = self.start[axis] as f64 + t * (self.stop[axis] - self.start[axis]) as f64;
        if cut <= gap.start as f64 || cut >= gap.stop as f64 {
            return None;
        }
        let (from, to) = (xy(self.obj), end(self.obj));
        let at = [0, 1].map(|i| (from[i] as f64 + t * (to[i] - from[i]) as f64).round() as i64);
        if gap.pads.iter().any(|pad| geometry::covers(pad, at)) {
            return None;
        }
        Some(at)
    }

    // Test the outside strip only. Compare doubled distances to preserve
    // half-nm copper and rectangular extents. Ignore corner-only contact.
    fn edge(&self, center: Point, dims: Point, limit: i64) -> Option<(f64, f64)> {
        let axis = usize::from(self.start[0].abs_diff(self.stop[0]) <= TOL as u64);
        let cross = 1 - axis;
        if self.start[cross].abs_diff(self.stop[cross]) > TOL as u64 {
            return None;
        }
        let lo = 2 * self.start[axis].min(self.stop[axis]);
        let hi = 2 * self.start[axis].max(self.stop[axis]);
        let overlap = hi.min(2 * center[axis] + dims[axis]) - lo.max(2 * center[axis] - dims[axis]);
        if overlap <= 0 {
            return None;
        }
        let dist = (self.start[cross] + self.stop[cross] - 2 * center[cross]).abs() - dims[cross];
        if dist < 0 {
            return None;
        }
        let clearance = dist - width::width(self.obj);
        (clearance < 2 * limit).then_some((clearance as f64 / 2., overlap as f64 / 2.))
    }
}

struct Package<'a> {
    pads: Vec<&'a Value>,
    gaps: Vec<Gap<'a>>,
    body: Option<(Point, Point)>,
}
impl Package<'_> {
    fn extent(&self, frame: &Frame<'_>) -> i64 {
        let mut extent = self
            .body
            .map_or(0, |(c, size)| c[0].abs() + c[1].abs() + size[0] + size[1]);
        for o in &self.pads {
            let p = xy(o);
            extent = extent.max(
                (p[0] - frame.origin[0])
                    .abs()
                    .max((p[1] - frame.origin[1]).abs()),
            );
        }
        extent
    }
    fn inspect(&self, frame: &Frame<'_>, line: &Line<'_>, checks: &mut Checks<'_>) {
        let track = line.obj;
        let direct = std::cell::LazyCell::new(|| {
            self.pads.iter().any(|p| {
                p["net"] == track["net"]
                    && (geometry::covers(p, xy(track)) || geometry::covers(p, end(track)))
            })
        });
        let part = frame.part;
        if checks.style["avoid_pad_rows"] == true {
            for gap in &self.gaps {
                if let Some(at) = line.crossing(gap) {
                    if *direct {
                        return;
                    }
                    checks.issue(
                        track,
                        "STYLE_PAD_ROW",
                        "走线从同一封装的相邻焊盘之间穿过",
                        json!({
                        "related_id":part["id"],"reference":part["name"],
                        "pad_ids":[gap.pads[0]["id"],gap.pads[1]["id"]],"locations_nm":[at],
                        "axis":if gap.axis==0{"x"}else{"y"}}),
                    );
                }
            }
        }
        let limit = n(checks.style, "body_edge_nm", 0);
        if limit > 0
            && let Some((center, size)) = self.body
            && let Some((gap, len)) = line.edge(center, size, limit)
            && !*direct
        {
            checks.issue(track,"STYLE_BODY_EDGE","走线沿封装本体外缘平行经过，铜边距不足",json!({
                "related_id":part["id"],"reference":part["name"],"required_nm":limit,"actual_nm":gap,
                "overlap_nm":len,"estimated":part["body_size_nm"].is_null()}));
        }
    }
}

// Expand once per trace instead of repeatedly fetching JSON attributes
// for each footprint. Sort on the lower bound to prune distant candidates.
struct Candidate<'a> {
    net: &'a str,
    track: &'a Value,
    low: Point,
    high: Point,
}

#[derive(Default)]
struct Face<'a> {
    tracks: Vec<Candidate<'a>>,
    edges: bool,
    rows: bool,
}

fn bounded(p: Point) -> bool {
    p.iter().all(|v| v.unsigned_abs() <= 2_000_000_000)
}

pub(super) fn audit(data: &Value, include: impl Fn(&str) -> bool, results: &mut Findings) {
    let rules = &data["rules"];
    let mut pads = BTreeMap::<_, Vec<_>>::new();
    let mut styles = BTreeMap::new();
    let mut faces = BTreeMap::<_, Face>::new();
    for o in rows(data).filter(|o| bounded(xy(o))) {
        if o["type"] == "pad"
            && o["mount"] != "np_thru_hole"
            && (o["plated"] != false || n(o, "drill", 0) == 0)
            && let Some(parent) = o["parent"].as_str()
        {
            pads.entry(parent).or_default().push(o);
        }
        if o["type"] != "track" || !bounded(end(o)) || inspect::curved(o) {
            continue;
        }
        let Some(net) = o["net"].as_str().filter(|v| !v.is_empty() && include(v)) else {
            continue;
        };
        let cfg = styles.entry(net).or_insert_with(|| settings(rules, net));
        let margin = n(cfg, "body_edge_nm", 0);
        if cfg["avoid_pad_rows"] == true || margin > 0 {
            let face = faces.entry(layer(o)).or_default();
            let distance = margin + TOL + width::width(o) / 2;
            let (a, b) = (xy(o), end(o));
            face.rows |= cfg["avoid_pad_rows"] == true;
            face.edges |= margin > 0;
            face.tracks.push(Candidate {
                net,
                track: o,
                low: [0, 1].map(|i| a[i].min(b[i]) - distance),
                high: [0, 1].map(|i| a[i].max(b[i]) + distance),
            });
        }
    }
    for plane in faces.values_mut() {
        plane.tracks.sort_by_key(|track| track.low[0]);
    }
    for part in rows(data).filter(|o| o["type"] == "footprint" && bounded(xy(o))) {
        let frame = Frame {
            part,
            origin: xy(part),
            rotation: n(part, "rotation", 0).rem_euclid(360),
        };
        let contacts = pads
            .get(part["id"].as_str().unwrap_or_default())
            .map_or(&[][..], Vec::as_slice);
        for (&face, plane) in &faces {
            let lands: Vec<_> = contacts
                .iter()
                .copied()
                .filter(|p| routing::on_layer(p, face))
                .collect();
            let body = (plane.edges && layer(part) == face)
                .then(|| geometry::local_body(part))
                .flatten();
            if (!plane.rows || lands.len() < 2) && body.is_none() {
                continue;
            }
            let package = Package {
                gaps: if plane.rows {
                    gaps(&frame, &lands)
                } else {
                    Vec::new()
                },
                pads: lands,
                body,
            };
            let extent = package.extent(&frame);
            for candidate in &plane.tracks {
                if candidate.low[0] > frame.origin[0] + extent {
                    break;
                }
                if candidate.high[0] < frame.origin[0] - extent
                    || candidate.high[1] < frame.origin[1] - extent
                    || candidate.low[1] > frame.origin[1] + extent
                {
                    continue;
                }
                let track = candidate.track;
                let (start, stop) = (xy(track), end(track));
                let line = Line {
                    obj: track,
                    start: frame.local(start),
                    stop: frame.local(stop),
                };
                package.inspect(
                    &frame,
                    &line,
                    &mut Checks {
                        style: &styles[candidate.net],
                        rules,
                        results,
                    },
                );
            }
        }
    }
}
