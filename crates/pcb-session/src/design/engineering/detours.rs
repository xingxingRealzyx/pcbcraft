//! Single-layer paired routing in a local frame. Obstacles propose stations,
//! never authorize an edge. Both tracks advance together at every station.
use super::{Value, geometry, json, n, routing, xy};
use std::collections::HashSet;

type P = [i64; 2];
type Paths = [Vec<P>; 2];
const LIMIT: i64 = 2_000_000_000;
const MAX_BOXES: usize = 24;
const MAX_TRIALS: usize = 8_192;

struct Frame {
    axis: usize,
    origin: P,
    signs: P,
}
impl Frame {
    fn local(&self, p: P) -> P {
        [0, 1].map(|i| {
            let k = self.axis ^ i;
            // Bounds may include arbitrarily distant artwork. Clamp only
            // candidate coordinates, never the geometry used for acceptance.
            (p[k].clamp(-3 * LIMIT, 3 * LIMIT) - self.origin[k]) * self.signs[i]
        })
    }
    fn world(&self, [u, v]: P) -> P {
        let mut p = self.origin;
        p[self.axis] += self.signs[0] * u;
        p[1 - self.axis] += self.signs[1] * v;
        p
    }
}

fn push(path: &mut Vec<P>, point: P) {
    let count = path.len();
    if path.last() == Some(&point) {
        return;
    }
    if count >= 2 && path[count - 2][1] == point[1] && path[count - 1][1] == point[1] {
        path.pop();
    }
    path.push(point);
}

#[derive(Clone, Copy)]
struct Step {
    previous: usize,
    // Cost of departures from a straight pair. Every possible route has
    // identical longitudinal travel. Prefer fewer, shorter lane changes.
    cost: i64,
    start: i64,
}

// A translated 45° diagonal at vertical offset p would compress the gap
// to p/√2 centre-to-centre. Stagger its two joins by ceil(p√2) - p nm.
// The shifts cancel over each step, so neither leg accrues extra skew.
pub(super) fn stagger_nm(pitch: i64) -> i64 {
    let square = 2 * i128::from(pitch).pow(2);
    ((square - 1).isqrt() + 1) as i64 - pitch
}

pub(super) fn advance(
    source: P,
    target: P,
    start: i64,
    pitch: i64,
    stagger: i64,
    leg: i64,
) -> [P; 4] {
    let [x, y] = source;
    let [u, v] = target;
    let rise = v - y;
    let first = start + (rise.signum() * (1 - 2 * leg)).max(0) * stagger;
    let left = y + leg * pitch;
    let right = v + leg * pitch;
    [
        [x, left],
        [first, left],
        [first + rise.abs(), right],
        [u, right],
    ]
}

// The graph is acyclic in the longitudinal direction. Consecutive stations
// allow horizontal steps. Each other lane gets its earliest reachable
// station with a horizontal tangent on either side of the diagonal.
fn search(
    start: P,
    end: P,
    boxes: &[[i64; 4]],
    pitch: i64,
    width: i64,
    clear: impl Fn(usize, P, P) -> bool,
    trials: &mut usize,
) -> Option<Paths> {
    let mut xs = vec![start[0], end[0]];
    let mut ys = vec![start[1], end[1]];
    for &[left, low, right, high] in boxes {
        xs.extend(
            [left, right]
                .into_iter()
                .filter(|&x| start[0] < x && x < end[0]),
        );
        ys.extend([low - pitch, high]);
    }
    xs.sort_unstable();
    xs.dedup();
    ys.sort_unstable();
    ys.dedup();
    let m = ys.len();
    let first = ys.binary_search(&start[1]).ok()?;
    let last = (xs.len() - 1) * m + ys.binary_search(&end[1]).ok()?;
    let at = |i: usize| [xs[i / m], ys[i % m]];
    let mut best = vec![None; xs.len() * m];
    best[first] = Some(Step {
        previous: first,
        cost: 0,
        start: start[0],
    });
    let stagger = stagger_nm(pitch);
    'columns: for i in 0..(xs.len() - 1) * m {
        let Some(step) = best[i] else { continue };
        let a = at(i);
        for (j, &v) in ys.iter().enumerate() {
            let turn = (v - a[1]).abs();
            let span = if turn == 0 {
                1
            } else {
                turn + stagger + width * 2
            };
            let col = xs.partition_point(|&x| x < a[0] + span);
            if col == xs.len() {
                continue;
            }
            let next = col * m + j;
            let b = at(next);
            let cost = step.cost + if turn == 0 { 0 } else { turn + 2 * pitch };
            if best[next].is_some_and(|old| old.cost <= cost) {
                continue;
            }
            let lo = a[0] + width;
            let hi = b[0] - width - turn - stagger;
            let mid = (lo + hi) / 2;
            for depart in [mid, lo, hi]
                .into_iter()
                .take(if turn == 0 || lo == hi { 1 } else { 3 })
            {
                *trials += 1;
                if *trials > MAX_TRIALS {
                    break 'columns;
                }
                let legal = (0..2).all(|leg| {
                    if turn == 0 {
                        let y = v + i64::from(leg == 1) * pitch;
                        return clear(leg, [a[0], y], [b[0], y]);
                    }
                    advance(a, b, depart, pitch, stagger, i64::from(leg == 1))
                        .windows(2)
                        .all(|s| clear(leg, s[0], s[1]))
                });
                if legal {
                    best[next] = Some(Step {
                        previous: i,
                        cost,
                        start: depart,
                    });
                    break;
                }
            }
        }
    }
    let mut steps = Vec::new();
    let mut i = last;
    while i != first {
        let step = best[i]?;
        steps.push((at(step.previous), at(i), step.start));
        i = step.previous;
    }
    Some([0, 1].map(|leg| {
        let mut path = Vec::new();
        for &(a, b, x) in steps.iter().rev() {
            if a[1] == b[1] {
                push(&mut path, [a[0], a[1] + leg * pitch]);
                push(&mut path, [b[0], b[1] + leg * pitch]);
            } else {
                for p in advance(a, b, x, pitch, stagger, leg) {
                    push(&mut path, p);
                }
            }
        }
        path
    }))
}

/// For automatic requests only. Independent lexicographic sorts can
/// reverse just one net when a vertical pair changes pitch. Never reorder
/// the user's explicit start and end selections in `board.route_pair`.
pub(in crate::design) fn auto_order(mut pads: [[&Value; 2]; 2]) -> [[&Value; 2]; 2] {
    let aligned = |flip: usize| {
        ["x", "y"].iter().any(|&k| {
            pads[0][0][k] != pads[0][1][k] && (0..2).all(|i| pads[0][i][k] == pads[1][i ^ flip][k])
        })
    };
    if !aligned(0) && aligned(1) {
        pads[1].swap(0, 1);
    }
    pads
}

// Apply the same spacing matrix before ranking both ordinary lanes and
// detours. A cheap but non-compliant path must not hide a legal alternative.
pub(in crate::design) fn scene(data: &Value, nets: [&str; 2], face: &str) -> Value {
    let mut board = super::traces::copper(data);
    let tracks = nets.map(|net| json!({"net":net,"layer":face}));
    routing::set_obstacle_gaps(&mut board, &tracks);
    board
}

pub(in crate::design) fn check<'a>(
    scene: &'a Value,
    omit: &'a HashSet<String>,
    clearance: i64,
) -> impl Fn(&[Value]) -> bool + 'a {
    geometry::route_check_with_edge(
        scene,
        omit,
        clearance,
        n(&scene["rules"], "board_edge_clearance", 0),
    )
}

type Endpoints = [[P; 2]; 2];

/// Reserve a straight lead from each pad and symmetric 45° transitions
/// to the common trunk. Odd excess pitches split at most one nm apart.
fn launches(
    pads: [[&Value; 2]; 2],
    ends: Endpoints,
    axis: usize,
    pitch: i64,
    gap: i64,
) -> Option<([P; 2], Endpoints)> {
    let mut stations = [[0; 2]; 2];
    let mut launch = [[[0; 2]; 2]; 2];
    for i in 0..2 {
        let span = ends[1][i][1] - ends[0][i][1];
        if span < pitch {
            return None;
        }
        let lead = pads
            .iter()
            .map(|side| super::fanout::extent(side[i], axis))
            .max()?
            .clamp(0, LIMIT)
            + gap;
        let dir = if i == 0 { 1 } else { -1 };
        let u = ends[0][i][0] + dir * lead;
        for leg in 0..2 {
            launch[leg][i] = [u, ends[leg][i][1]];
        }
        stations[i] = [
            u + dir * ((span - pitch + 1) / 2),
            ends[0][i][1] + (span - pitch) / 2,
        ];
    }
    Some((stations, launch))
}

/// The same path generator is used by direct edits and by isolated rip-up
/// proposals. The caller always checks the complete candidate afterwards.
pub(in crate::design) fn paths(
    scene: &Value,
    pads: [[&Value; 2]; 2],
    face: &str,
    width: i64,
    gap: i64,
    omit: &HashSet<String>,
) -> Option<Paths> {
    let points = pads.map(|ends| ends.map(xy));
    let axis = (0..2).find(|&k| {
        (0..2).all(|i| points[0][i][k] == points[1][i][k]) && points[0][0][k] != points[0][1][k]
    })?;
    let k = 1 - axis;
    let origin = points[0][0];
    let frame = Frame {
        axis,
        origin,
        signs: [
            (points[0][1][axis] - origin[axis]).signum(),
            (points[1][0][k] - origin[k]).signum(),
        ],
    };
    if !(1..=LIMIT).contains(&width) || !(0..=LIMIT).contains(&gap) {
        return None;
    }
    let pitch = width + gap;
    let ends = points.map(|side| side.map(|p| frame.local(p)));
    let (stations, launch) = launches(pads, ends, axis, pitch, gap)?;
    let [from, to] = stations;
    if to[0] <= from[0] {
        return None;
    }
    let nets = [pads[0][0]["net"].as_str()?, pads[1][0]["net"].as_str()?];
    let mut bounds = vec![];
    for o in scene["objects"].as_array()? {
        let kind = o["type"].as_str().unwrap_or("");
        if !matches!(kind, "track" | "pad" | "via" | "keepout")
            || !routing::on_layer(o, face)
            || o["id"].as_str().is_some_and(|id| omit.contains(id))
            || pads.iter().flatten().any(|pad| pad["id"] == o["id"])
        {
            continue;
        }
        let clearance = n(o, "routing_clearance", 0);
        let Some([x0, y0, x1, y1]) =
            routing::expanded_bounds(o, i128::from(clearance) + (i128::from(width) + 1) / 2 + 1)
        else {
            continue;
        };
        let [a, b] = [[x0, y0], [x1, y1]].map(|p| frame.local(p));
        let (left, right) = (a[0].min(b[0]), a[0].max(b[0]));
        if left >= to[0] || right <= from[0] {
            continue;
        }
        let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
        let dist = (low - from[1].max(to[1]) - pitch)
            .max(from[1].min(to[1]) - high)
            .max(0);
        if dist < to[0] - from[0] {
            bounds.push((dist, [left, low, right, high]));
        }
    }
    bounds.sort_unstable();
    bounds.dedup();
    // Nearby routed pairs may add many closely spaced graph columns.
    // Try the boxes crossing this pair's own corridor first, then expand
    // if needed. The clearance oracle still includes every obstacle.
    let local = bounds.partition_point(|(distance, _)| *distance == 0);
    let boxes: Vec<_> = bounds.into_iter().take(MAX_BOXES).map(|(_, b)| b).collect();
    let legal = check(scene, omit, 0);
    let clear = |leg: usize, a, b| {
        let [x, y] = frame.world(a);
        let [x2, y2] = frame.world(b);
        legal(&[
            json!({"type":"track","id":"probe","net":nets[leg],"width":width,"layer":face,"x":x,"y":y,"x2":x2,"y2":y2}),
        ])
    };
    let mut trials = 0;
    let paths = (local < boxes.len())
        .then(|| search(from, to, &boxes[..local], pitch, width, clear, &mut trials))
        .flatten()
        .or_else(|| search(from, to, &boxes, pitch, width, clear, &mut trials))?;
    let mut result: Paths = Default::default();
    for leg in 0..2 {
        let fan = |i: usize| {
            let a = launch[leg][i];
            let v = stations[i][1] + i64::from(leg == 1) * pitch;
            let sign = if i == 0 { 1 } else { -1 };
            [ends[leg][i], a, [a[0] + sign * (a[1] - v).abs(), v]]
        };
        let mut local = Vec::new();
        for p in fan(0)
            .into_iter()
            .chain(paths[leg].iter().copied())
            .chain(fan(1).into_iter().rev())
        {
            push(&mut local, p);
        }
        result[leg] = local.into_iter().map(|p| frame.world(p)).collect();
        if result[leg]
            .iter()
            .flatten()
            .any(|x| x.unsigned_abs() > LIMIT as u64)
        {
            return None;
        }
    }
    Some(result)
}
