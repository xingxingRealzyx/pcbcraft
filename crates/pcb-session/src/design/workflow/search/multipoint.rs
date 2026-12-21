//! Rebuild paired fanout trees at real width boundaries. A selected width
//! must form a self-contained tree on each leg, attached to the rest of
//! that net only through its lands. Other widths stay in the obstacle scene.
mod bridge;
mod paths;
#[cfg(test)]
mod tests;
use super::{coupled, engineering};
use crate::design::{geometry, routing, stackup};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

type Point = [i64; 2];
fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn point(o: &Value, last: bool) -> Option<Point> {
    let [x, y] = if last { ["x2", "y2"] } else { ["x", "y"] };
    let p = [o[x].as_i64()?, o[y].as_i64()?];
    p.iter()
        .all(|n| n.unsigned_abs() <= 2_000_000_000)
        .then_some(p)
}
fn face(o: &Value) -> Option<&str> {
    Some(geometry::layer_name(o["layer"].as_str()?))
}

struct Pin<'a> {
    pad: &'a Value,
    at: Point,
    half: Point,
    play: Point,
}
impl<'a> Pin<'a> {
    fn read(pad: &'a Value, width: i64) -> Option<Self> {
        let at = point(pad, false)?;
        let [lo, _] = coupled::landing(pad, width)?;
        let mut half = [pad["w"].as_i64()? / 2, pad["h"].as_i64()? / 2];
        if half.iter().any(|&v| !(1..=2_000_000_000).contains(&v)) {
            return None;
        }
        match pad["rotation"].as_i64().unwrap_or(0).rem_euclid(180) {
            90 => half.swap(0, 1),
            0 => (),
            _ => return None,
        }
        Some(Self {
            pad,
            at,
            half,
            play: [0, 1].map(|i| at[i] - lo[i]),
        })
    }
}

struct Branch<'a> {
    net: &'a str,
    width: i64,
    pins: Vec<Pin<'a>>,
    vias: Vec<&'a Value>,
    remove: BTreeSet<&'a str>,
}
impl<'a> Branch<'a> {
    fn extract(data: &'a Value, net: &'a str, width: i64) -> Option<Self> {
        let objects: Vec<_> = rows(&data["objects"])
            .filter(|o| o["net"] == net && !engineering::is_teardrop(o))
            .collect();
        if objects.len() > 512 || objects.iter().any(|o| o["type"] == "zone") {
            return None;
        }
        let mut remove = BTreeSet::new();
        let mut ends = BTreeSet::new();
        let mut rest = BTreeSet::new();
        for &o in objects.iter().filter(|o| o["type"] == "track") {
            let selected = o["width"] == width;
            if selected {
                if !engineering::replaceable_copper(o) {
                    return None;
                }
                remove.insert(o["id"].as_str()?);
            }
            let nodes = if selected { &mut ends } else { &mut rest };
            nodes.insert((face(o)?, point(o, false)?));
            nodes.insert((face(o)?, point(o, true)?));
        }
        if remove.is_empty() {
            return None;
        }
        let mut pins = vec![];
        let mut vias = vec![];
        let mut boundary: BTreeSet<_> = ends.intersection(&rest).copied().collect();
        for o in objects {
            if o["type"] == "pad" {
                let hit =
                    |(l, p): &(&str, Point)| routing::on_layer(o, l) && geometry::covers(o, *p);
                if ends.iter().any(hit) {
                    boundary.retain(|p| !hit(p));
                    pins.push(Pin::read(o, width)?);
                }
            } else if o["type"] == "via" {
                let at = point(o, false)?;
                if !ends.iter().any(|(_, p)| *p == at) {
                    continue;
                }
                if rest.iter().any(|(_, p)| *p == at)
                    || !engineering::replaceable_copper(o)
                    || o["via_type"].as_str().is_some_and(|s| s != "through")
                    || o["layers"] != json!(stackup::names(data))
                {
                    return None;
                }
                remove.insert(o["id"].as_str()?);
                vias.push(o);
            }
        }
        if !boundary.is_empty()
            || !(2..=16).contains(&pins.len())
            || rows(&data["objects"])
                .any(|o| o["parent"].as_str().is_some_and(|id| remove.contains(id)))
        {
            return None;
        }
        pins.sort_by_key(|p| p.at);
        Some(Self {
            net,
            width,
            pins,
            vias,
            remove,
        })
    }
}

struct Stage<'a> {
    data: &'a Value,
    legs: [Branch<'a>; 2],
    layers: Vec<String>,
    face: &'a str,
    gap: i64,
    max_gap: i64,
}
#[derive(Default, Clone)]
struct Route {
    links: [Option<(usize, usize)>; 2],
    add: Vec<Value>,
    exits: [Option<(usize, usize)>; 2],
    kind: &'static str,
}
impl<'a> Stage<'a> {
    fn read(data: &'a Value, pair: &'a Value, width: i64) -> Option<Self> {
        let legs = [
            Branch::extract(data, pair["positive"].as_str()?, width)?,
            Branch::extract(data, pair["negative"].as_str()?, width)?,
        ];
        if legs.iter().all(|b| b.pins.len() <= 2) {
            return None;
        }
        let side = face(legs[0].pins[0].pad)?;
        if legs.iter().any(|b| {
            !engineering::automatic_layer(data, b.net, side)
                || b.pins.iter().any(|p| !routing::on_layer(p.pad, side))
        }) {
            return None;
        }
        let gap = engineering::pair_clearance(
            &data["rules"],
            legs[0].net,
            "track",
            legs[1].net,
            "track",
            side,
        )
        .max(pair["min_gap"].as_i64().unwrap_or(0));
        (0..=2_000_000_000).contains(&gap).then(|| Self {
            data,
            legs,
            layers: stackup::names(data),
            face: side,
            gap,
            max_gap: pair["max_gap"]
                .as_i64()
                .unwrap_or(width.max(gap))
                .min(2_000_000_000),
        })
    }
    fn routes(&self, scene: &Value) -> Vec<Value> {
        let remove: BTreeSet<_> = self.legs.iter().flat_map(|l| &l.remove).copied().collect();
        let omit = remove.iter().map(|s| (*s).to_owned()).collect();
        let clear = geometry::route_check(scene, &omit, self.gap);
        let mut seeds = bridge::seeds(self, &clear);
        seeds.insert(
            0,
            Route {
                kind: "无过孔树",
                ..Route::default()
            },
        );
        // A trial cannot reuse even the IDs it removes. Reserve the full
        // document, since the routing scene omits non-copper objects.
        let reserved: HashSet<_> = rows(&self.data["objects"])
            .filter_map(|o| o["id"].as_str())
            .collect();
        let mut options = vec![];
        let mut seen = HashSet::new();
        for seed in seeds {
            let mut count = 0;
            for (order, mode, style) in [
                (0, 1, 1),
                (1, 0, 2),
                (1, 2, 1),
                (0, 0, 0),
                (0, 2, 2),
                (1, 1, 0),
            ] {
                let Some(mut route) = paths::finish(self, seed.clone(), order, mode, style, &clear)
                else {
                    continue;
                };
                if !safe_vias(scene, &route.add, &remove, self.gap) {
                    continue;
                }
                let mut shape = route.add.iter().map(Value::to_string).collect::<Vec<_>>();
                shape.sort_unstable();
                if !seen.insert(shape) {
                    continue;
                }
                let mut removed = remove.clone();
                route
                    .add
                    .retain(|o| !o["id"].as_str().is_some_and(|id| removed.remove(id)));
                let mut length = 0;
                let mut vias = 0;
                let mut selected = HashSet::new();
                for (i, o) in route.add.iter_mut().enumerate() {
                    if o["type"] == "via" {
                        vias += 1;
                    } else if let (Some(a), Some(b)) = (point(o, false), point(o, true)) {
                        length += paths::short_cost(a, b);
                    }
                    o["id"] = json!(fresh_id(i, o, &reserved, &mut selected));
                }
                let name = format!("多端差分 · {} · {}", route.kind, options.len() + 1);
                options.push((
                    (vias, count, route.exits[0].is_none(), length),
                    json!({"name":name,"updates":[],"remove_ids":removed,"add":route.add}),
                ));
                count += 1;
                if count == 3 {
                    break;
                }
            }
        }
        options.sort_by_key(|(cost, _)| *cost);
        options.into_iter().map(|(_, v)| v).collect()
    }
}

// Keep the original deterministic ID for untouched boards. Re-running
// the planner on adopted fanouts may reproduce any subset of their tracks.
fn fresh_id(
    index: usize,
    object: &Value,
    reserved: &HashSet<&str>,
    selected: &mut HashSet<String>,
) -> String {
    let identity = format!("fanout/{index}/{object}");
    let mut id = Uuid::new_v5(&Uuid::NAMESPACE_OID, identity.as_bytes()).to_string();
    while reserved.contains(id.as_str()) || !selected.insert(id.clone()) {
        id = Uuid::new_v5(&Uuid::NAMESPACE_OID, id.as_bytes()).to_string();
    }
    id
}

fn safe_vias(scene: &Value, add: &[Value], remove: &BTreeSet<&str>, gap: i64) -> bool {
    let mut vias: Vec<_> = add.iter().filter(|o| o["type"] == "via").cloned().collect();
    if vias.is_empty() {
        return true;
    }
    // Unlike track contacts, same-net via-in-pad is never transparent.
    let fixed = json!({"objects":rows(&scene["objects"]).filter(|o|
        matches!(o["type"].as_str(),Some("pad"|"via")) && !o["id"].as_str().is_some_and(|s|remove.contains(s))).collect::<Vec<_>>()});
    for via in &mut vias {
        via["net"] = Value::Null;
    }
    geometry::route_check(&fixed, &HashSet::new(), gap)(&vias)
}

pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    let mut scene = None;
    let mut batches = vec![];
    for pair in pairs {
        let (Some(a), Some(b)) = (pair["positive"].as_str(), pair["negative"].as_str()) else {
            continue;
        };
        if [a, b].iter().any(|&n| {
            allowed.is_some_and(|s| !s.contains(n)) || engineering::is_power_or_ground(data, n)
        }) {
            continue;
        }
        let widths: BTreeSet<_> = rows(&data["objects"])
            .filter(|o| o["net"] == a && o["type"] == "track")
            .filter_map(|o| {
                o["width"]
                    .as_i64()
                    .filter(|w| (1..=2_000_000_000).contains(w))
            })
            .collect();
        for width in widths.into_iter().take(8) {
            if let Some(stage) = Stage::read(data, pair, width) {
                let options =
                    stage.routes(scene.get_or_insert_with(|| engineering::routing_scene(data)));
                if !options.is_empty() {
                    batches.push(options.into_iter());
                }
            }
        }
        if batches.len() >= limit {
            break;
        }
    }
    (0..limit)
        .flat_map(|_| {
            batches
                .iter_mut()
                .filter_map(Iterator::next)
                .collect::<Vec<_>>()
        })
        .take(limit)
        .collect()
}
