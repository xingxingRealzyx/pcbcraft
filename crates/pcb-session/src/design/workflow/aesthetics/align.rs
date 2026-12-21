//! Local alignment proposals. Trial owns all attached pad transforms,
//! rerouting and electrical checks. No component rotation or pin swap.
use super::{BTreeSet, Body, Point, Value, distance, json, objects, placement};
use crate::design::workflow::search::inside_board;

type Shift = Vec<(usize, Point)>;

fn candidates(parts: &[Body<'_>], allowed: &[bool]) -> Vec<Shift> {
    let peers = placement::neighbours(parts);
    let mut shifts = Vec::new();
    for [left, mid, right] in peers.rows {
        let [start, center, end] = [left, mid, right].map(|i| parts[i].center);
        let target = [0, 1].map(|k| start[k] + (end[k] - start[k]) / 2);
        if allowed[mid] && target != center {
            shifts.push(vec![(mid, target)]);
        }
        // Fix a row around its central anchor without moving a locked end.
        let cross = usize::from((start[0] - end[0]).abs() > (start[1] - end[1]).abs());
        let along = 1 - cross;
        let pitch = (end[along] - start[along]) / 2;
        if allowed[left] && allowed[right] && pitch > 0 {
            let mut before = center;
            let mut after = center;
            before[along] -= pitch;
            after[along] += pitch;
            shifts.push(vec![(left, before), (right, after)]);
        }
    }
    for (i, j) in peers.pairs {
        let (first, second) = (parts[i].center, parts[j].center);
        let axis = usize::from((first[1] - second[1]).abs() < (first[0] - second[0]).abs());
        let offset = (first[axis] - second[axis]).abs();
        let span = parts[i].size[axis].min(parts[j].size[axis]);
        // Never collapse an obviously diagonal chain into a row.
        if offset < 50_000 || offset as f64 > span {
            continue;
        }
        if allowed[i] && allowed[j] && offset >= 100_000 {
            let middle = first[axis] + (second[axis] - first[axis]) / 2;
            let mut a = first;
            let mut b = second;
            a[axis] = middle;
            b[axis] = middle;
            shifts.push(vec![(i, a), (j, b)]);
        }
        for (moving, anchor) in [(i, j), (j, i)] {
            if allowed[moving] {
                let mut target = parts[moving].center;
                target[axis] = parts[anchor].center[axis];
                shifts.push(vec![(moving, target)]);
            }
        }
    }
    shifts
}

fn updates(data: &Value, parts: &[Body<'_>], plan: &Shift) -> Option<Vec<Value>> {
    let mut batch = Vec::new();
    for &(index, target) in plan {
        let part = &parts[index];
        let id = part.object["id"].as_str()?;
        if distance(part.center, target) < 50_000.0 {
            return None;
        }
        let mut moved = part.object.clone();
        moved["x"] = json!(target[0]);
        moved["y"] = json!(target[1]);
        if !inside_board(data, &moved) {
            return None;
        }
        for (other, peer) in parts.iter().enumerate() {
            if index == other || part.side != peer.side {
                continue;
            }
            let pos = plan
                .iter()
                .find(|p| p.0 == other)
                .map_or(peer.center, |p| p.1);
            if (0..2).all(|k| {
                (pos[k] - target[k]).abs() as f64 * 2.0 + 0.001 < part.size[k] + peer.size[k]
            }) {
                return None;
            }
        }
        batch.push(json!({"id":id, "changes":{"x":target[0],"y":target[1]}}));
    }
    Some(batch)
}

pub(super) fn proposals(data: &Value, movable: &BTreeSet<String>) -> Vec<Vec<Value>> {
    if movable.is_empty() {
        return Vec::new();
    }
    let locked: BTreeSet<_> = objects(data)
        .filter(|o| o["locked"] == true)
        .filter_map(|o| o["parent"].as_str())
        .collect();
    let parts: Vec<_> = objects(data).filter_map(Body::read).collect();
    let allowed: Vec<_> = parts
        .iter()
        .map(|p| {
            p.object["locked"] != true
                && p.object["name"]
                    .as_str()
                    .is_some_and(|name| movable.contains(name))
                && p.object["id"]
                    .as_str()
                    .is_some_and(|id| !locked.contains(id))
        })
        .collect();
    let mut seen = BTreeSet::new();
    candidates(&parts, &allowed)
        .into_iter()
        .filter(|plan| seen.insert(plan.clone()))
        .filter_map(|plan| updates(data, &parts, &plan))
        .take(16)
        .collect()
}
