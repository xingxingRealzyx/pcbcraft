//! Legal 45° escape shapes and deterministic spanning trees on actual pads.
use super::{Branch, Pin, Point, Route, Stage, geometry};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};

pub(super) fn wire(leg: &Branch<'_>, face: &str, path: &[Point]) -> Vec<Value> {
    path.windows(2)
        .filter(|s| s[0] != s[1])
        .map(|s| {
            json!({"id":"temporary-track","type":"track","net":leg.net,"layer":face,"width":leg.width,
        "x":s[0][0],"y":s[0][1],"x2":s[1][0],"y2":s[1][1]})
        })
        .collect()
}

fn candidates(start: Point, finish: Point, width: i64) -> Vec<Vec<Point>> {
    let delta = [finish[0] - start[0], finish[1] - start[1]];
    let run = delta[0].abs().min(delta[1].abs());
    if run == 0 || delta[0].abs() == delta[1].abs() {
        return vec![vec![start, finish]];
    }
    let diagonal = delta.map(|v| v.signum() * run);
    let axial = [0, 1].map(|i| delta[i] - diagonal[i]);
    let mut out = vec![];
    for bias in [2, 1, 3, 4, 0] {
        let first = [0, 1].map(|i| start[i] + axial[i] * bias / 4);
        let last = [0, 1].map(|i| first[i] + diagonal[i]);
        out.push(vec![start, first, last, finish]);
    }
    // Explore both sides of a pad row when a direct leg is obstructed.
    for axis in [0, 1] {
        let cross = 1 - axis;
        for sign in [-1, 1] {
            let x = if sign < 0 {
                start[axis].min(finish[axis])
            } else {
                start[axis].max(finish[axis])
            };
            for distance in [2 * width, 4 * width, 6 * width, 10 * width] {
                let mut first = start;
                let mut last = finish;
                first[axis] = x + sign * distance;
                last[axis] = first[axis];
                let bend = distance.min(delta[cross].abs() / 3);
                let (mut enter, mut exit) = (first, last);
                enter[axis] -= sign * bend;
                exit[axis] -= sign * bend;
                first[cross] += delta[cross].signum() * bend;
                last[cross] -= delta[cross].signum() * bend;
                out.push(vec![start, enter, first, last, exit, finish]);
            }
        }
    }
    out
}

fn land(start: &Pin<'_>, finish: &Pin<'_>, style: u8) -> Point {
    if style == 0 {
        return start.at;
    }
    let diff = [0, 1].map(|i| finish.at[i] - start.at[i]);
    let bias = usize::from(diff[1].abs() > diff[0].abs());
    let mut first = start.at;
    let step = start.play[bias].min(diff[bias].abs() / 3);
    first[bias] += diff[bias].signum() * step;
    if style == 2 {
        let x = 1 - bias;
        first[x] += diff[x].signum() * start.play[x].min(diff[x].abs() / 3);
    }
    first
}

fn connect(
    leg: &Branch<'_>,
    face: &str,
    i: usize,
    j: usize,
    style: u8,
    clear: &impl Fn(&[Value]) -> bool,
) -> Option<Vec<Value>> {
    let a = &leg.pins[i];
    let b = &leg.pins[j];
    let ends = [land(a, b, style), land(b, a, style)];
    candidates(ends[0], ends[1], leg.width)
        .into_iter()
        .map(|path| wire(leg, face, &path))
        .find(|items| !items.is_empty() && clear(items))
}

pub(super) fn short_cost(a: Point, b: Point) -> i64 {
    let [x, y] = [0, 1].map(|i| (a[i] - b[i]).abs());
    x.max(y) + x.min(y) * 414 / 1000
}

fn union(components: &mut [usize], i: usize, j: usize) {
    let (old, new) = (components[i], components[j]);
    for c in components {
        if *c == old {
            *c = new;
        }
    }
}

// Prefer routes between lands of the same component, or shortest free
// edges, with a separate path-like tree variant to test other branch points.
fn tree(
    stage: &Stage<'_>,
    leg: &Branch<'_>,
    seed: [Option<(usize, usize)>; 2],
    mode: u8,
    style: u8,
    clear: &impl Fn(&[Value]) -> bool,
) -> Option<Vec<Value>> {
    let mut cc: Vec<_> = (0..leg.pins.len()).collect();
    let mut degree = vec![0; cc.len()];
    for (i, j) in seed.into_iter().flatten() {
        union(&mut cc, i, j);
        degree[i] += 1;
        degree[j] += 1;
    }
    let mut edges = BTreeSet::new();
    for (i, a) in leg.pins.iter().enumerate() {
        for (j, b) in leg.pins.iter().enumerate().skip(i + 1) {
            let priority = mode == 1 && a.pad["parent"] != b.pad["parent"];
            edges.insert((priority, short_cost(a.at, b.at), i, j));
        }
    }
    let mut out = vec![];
    for (_, _, i, j) in edges {
        if cc[i] == cc[j] || mode == 2 && (degree[i] >= 2 || degree[j] >= 2) {
            continue;
        }
        let Some(lines) = connect(leg, stage.face, i, j, style, clear) else {
            continue;
        };
        out.extend(lines);
        union(&mut cc, i, j);
        degree[i] += 1;
        degree[j] += 1;
        if cc.iter().all(|c| *c == cc[0]) {
            break;
        }
    }
    cc.iter().all(|c| *c == cc[0]).then_some(out)
}

pub(super) fn finish(
    stage: &Stage<'_>,
    mut start: Route,
    order: usize,
    mode: u8,
    style: u8,
    clear: &impl Fn(&[Value]) -> bool,
) -> Option<Route> {
    for k in [order, 1 - order] {
        let leg = &stage.legs[k];
        let occupied = json!({"objects":start.add});
        let omit = HashSet::new();
        let spacing = geometry::route_check(&occupied, &omit, stage.gap);
        let lines = tree(
            stage,
            leg,
            [start.links[k], start.exits[k]],
            mode,
            style,
            &|items| clear(items) && spacing(items),
        )?;
        start.add.extend(lines);
    }
    Some(start)
}
