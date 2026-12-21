//! Use measured propagation delay to adjust an existing chamfered U.
//! Shifting its centre keeps the terminals, number of bends and trace width.
//! The estimate proposes a trial only. Full simulation checks every endpoint.
use super::{Goal, Proposal, Task, engineering};
use serde_json::{Value, json};
use std::collections::BTreeMap;

type Point = [i64; 2];
type Edges = BTreeMap<Point, Vec<(usize, Point)>>;
const COORDS: [[&str; 2]; 2] = [["x", "y"], ["x2", "y2"]];

fn ends(line: &Value) -> Option<[Point; 2]> {
    let read = |[x, y]: [&str; 2]| Some([line[x].as_i64()?, line[y].as_i64()?]);
    let result = [read(COORDS[0])?, read(COORDS[1])?];
    result
        .iter()
        .flatten()
        .all(|v| v.unsigned_abs() <= 2_000_000_000)
        .then_some(result)
}

fn following(edges: &Edges, at: Point, incoming: usize) -> Option<(usize, Point)> {
    let [first, second] = edges.get(&at)?.as_slice() else {
        return None;
    };
    if first.0 == incoming {
        Some(*second)
    } else if second.0 == incoming {
        Some(*first)
    } else {
        None
    }
}

// Look for two parallel stems joined by a transverse bar and two 45° corners.
// Leave each far end fixed, and do not move a branch or a width boundary.
fn shift(lines: &[Value], edges: &Edges, bar: usize, step: i64) -> Option<Vec<(usize, Value)>> {
    let line = &lines[bar];
    let [a, b] = ends(line)?;
    let axis = if a[0] == b[0] {
        1
    } else if a[1] == b[1] {
        0
    } else {
        return None;
    };
    let normal = 1 - axis;
    let sign = (b[axis] - a[axis]).signum();
    let width = line["width"].as_i64()?;
    let mut direction = 0;
    let mut indices = vec![bar];
    let mut fixed = vec![];
    for (end, outward) in [(a, -sign), (b, sign)] {
        let (bevel, corner) = following(edges, end, bar)?;
        let (side, foot) = following(edges, corner, bevel)?;
        let dx = (corner[axis] - end[axis]) * outward;
        let dy = corner[normal] - end[normal];
        let d = -dy.signum();
        if dx <= 0
            || dx != dy.abs()
            || corner[axis] != foot[axis]
            || (corner[normal] - foot[normal]) * d + step < width
            || (direction != 0 && direction != d)
        {
            return None;
        }
        direction = d;
        fixed.push(foot);
        indices.extend([bevel, side]);
    }
    // A local adjustment must fit within half the span of the existing turn.
    if 2 * step.abs() > (fixed[0][axis] - fixed[1][axis]).abs() {
        return None;
    }
    let mut shifted = vec![];
    for i in indices {
        let mut object = lines[i].clone();
        if object["width"] != line["width"] || !engineering::replaceable_copper(&object) {
            return None;
        }
        for (p, keys) in ends(&object)?.into_iter().zip(COORDS) {
            if !fixed.contains(&p) {
                object[keys[normal]] = json!(p[normal] + step * direction);
            }
        }
        shifted.push((i, object));
    }
    Some(shifted)
}

fn adjust(lines: &[Value], net: &str, step: i64) -> Option<Vec<(usize, Value)>> {
    let mut layers = BTreeMap::<&str, Edges>::new();
    for (i, o) in lines
        .iter()
        .enumerate()
        .filter(|(_, o)| o["net"] == net && o["type"] == "track")
    {
        let edges = layers.entry(o["layer"].as_str()?).or_default();
        let [a, b] = ends(o)?;
        edges.entry(a).or_default().push((i, b));
        edges.entry(b).or_default().push((i, a));
    }
    for edges in layers.values() {
        for &(i, _) in edges.values().flatten() {
            if let Some(changed) = shift(lines, edges, i, step) {
                return Some(changed);
            }
        }
    }
    None
}

fn compensation(case: &Value, lines: &[Value]) -> Option<(String, Vec<(usize, Value)>)> {
    let skew = case["metrics"]
        .as_array()?
        .iter()
        .find(|m| m["key"] == "skew_ps")?;
    let deficit = skew["value"].as_f64()? - skew["target"].as_f64()?;
    if deficit <= 0.0 {
        return None;
    }
    let paths = &case["paths"];
    let mut legs = [&paths["positive"], &paths["negative"]];
    if legs[0]["delay_ps"].as_f64()? < legs[1]["delay_ps"].as_f64()? {
        legs.swap(0, 1);
    }
    // Try shortening the slower leg first. Round outwards in 10 µm steps.
    for (path, sign) in legs.into_iter().zip([-1, 1]) {
        let net = path["net"].as_str()?;
        let mm = deficit * path["length_mm"].as_f64()? / path["delay_ps"].as_f64()?;
        if !(0.0..=20.0).contains(&mm) {
            continue;
        }
        let step = (mm * 50.0).ceil() as i64 * 10_000 * sign;
        if let Some(changes) = adjust(lines, net, step) {
            return Some((net.to_owned(), changes));
        }
    }
    None
}

pub(super) fn suggest(task: &Task, data: &Value) -> Option<Proposal> {
    if task.policy.goal != Goal::Sufficient || task.policy.simulations.is_empty() {
        return None;
    }
    let last = task.candidates.last();
    let report = last.map_or(&task.baseline, |c| &c.summary["evaluation"]);
    if report["acceptance"]["physical"] != true
        || report["acceptance"]["requires_layout_review"] == true
    {
        return None;
    }
    let lines = if let Some(c) = last {
        c.patch.add.as_slice()
    } else {
        data["objects"].as_array()?.as_slice()
    };
    let (net, changes) = report["simulation"]["cases"]
        .as_array()?
        .iter()
        .find_map(|case| compensation(case, lines))?;
    let mut patch = if let Some(c) = last {
        let mut patch = json!(c.patch);
        for (i, updated) in changes {
            patch["add"][i] = updated;
        }
        patch
    } else {
        let updates: Vec<_> = changes
            .into_iter()
            .map(|(_, o)| {
                json!({"id":o["id"],"changes":{
            "x":o["x"],"y":o["y"],"x2":o["x2"],"y2":o["y2"]}})
            })
            .collect();
        json!({"updates":updates})
    };
    patch["name"] = json!(format!("仿真偏斜补偿 · {net}"));
    Some(Proposal::Geometry(patch))
}
