//! Remove signal layer excursions, or straighten the escape from a land to a
//! through via. Refill and compare both legs before accepting either change.
//! A plane antipad is always counted, even immediately next to the barrel.
use crate::design::{engineering, geometry, routing};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

type Point = [i64; 2];

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn layer(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}

fn point(o: &Value, end: bool) -> Option<Point> {
    let [x, y] = if end { ["x2", "y2"] } else { ["x", "y"] };
    let p = [o[x].as_i64()?, o[y].as_i64()?];
    p.iter()
        .all(|v| v.unsigned_abs() <= 2_000_000_000)
        .then_some(p)
}

fn other(o: &Value, p: Point) -> Option<Point> {
    if o["type"] != "track" {
        return None;
    }
    let (a, b) = (point(o, false)?, point(o, true)?);
    if a == p {
        Some(b)
    } else {
        (b == p).then_some(a)
    }
}

fn length(o: &Value) -> f64 {
    let [start_x, start_y] = point(o, false).unwrap_or_default();
    let [x, y] = point(o, true).unwrap_or_default();
    ((start_x - x) as f64).hypot((start_y - y) as f64)
}

fn dimensions(o: &Value) -> Option<Point> {
    if o.get("contours").is_some() {
        return None;
    }
    let w = o["w"].as_i64()?;
    let h = o["h"].as_i64()?;
    match o["rotation"].as_i64().unwrap_or(0).rem_euclid(180) {
        0 => Some([w, h]),
        90 => Some([h, w]),
        _ => None,
    }
}

fn inside(o: &Value, p: Point) -> Option<bool> {
    let size = dimensions(o)?;
    let center = point(o, false)?;
    Some((0..2).all(|i| 2 * (p[i] - center[i]).abs() <= size[i]))
}

struct Chain<'a> {
    start: &'a Value,
    tracks: Vec<&'a Value>,
    terminal: &'a Value,
    end: Point,
    width: i64,
}

impl<'a> Chain<'a> {
    // Stop at a land, a second via, a locked segment or a branch. Do not
    // treat a T junction in the middle of an edge as a removable lead.
    fn follow(objects: &[&'a Value], start: &'a Value, first: &'a Value) -> Option<Self> {
        let mut at = point(start, false)?;
        let mut segment = first;
        let mut tracks = Vec::new();
        let width = first["width"].as_i64()?;
        if width <= 0 {
            return None;
        }
        for _ in 0..24 {
            if !engineering::replaceable_copper(segment) || segment["width"] != width {
                return None;
            }
            tracks.push(segment);
            at = other(segment, at)?;
            let mut next = None;
            for &o in objects {
                if o["id"] == segment["id"] || o["id"] == start["id"] {
                    continue;
                }
                if (o["type"] == "via" && point(o, false)? == at)
                    || (o["type"] == "pad"
                        && routing::on_layer(o, layer(first))
                        && inside(o, at) == Some(true))
                {
                    return Some(Self {
                        start,
                        tracks,
                        terminal: o,
                        end: at,
                        width,
                    });
                }
                if layer(o) == layer(first) && other(o, at).is_some() && next.replace(o).is_some() {
                    return None;
                }
            }
            segment = next?;
        }
        None
    }
    fn isolated(&self, objects: &[&Value]) -> bool {
        objects.iter().all(|o| {
            if o["id"] == self.start["id"]
                || o["id"] == self.terminal["id"]
                || self.tracks.iter().any(|t| t["id"] == o["id"])
            {
                return true;
            }
            self.tracks.iter().all(|t| {
                let (hit, unknown) =
                    geometry::connectivity_contacts(&[(*t).clone(), (*o).clone()], &[]);
                hit.is_empty() && unknown.is_empty()
            })
        })
    }
    fn face(&self) -> &str {
        layer(self.tracks[0])
    }
    fn span(&self) -> f64 {
        self.tracks.iter().map(|t| length(t)).sum()
    }
}

fn stem<'a>(objects: &[&'a Value], via: &Value, face: &str) -> Option<&'a Value> {
    if !engineering::replaceable_copper(via)
        || via["via_type"].as_str().is_some_and(|s| s != "through")
    {
        return None;
    }
    let at = point(via, false)?;
    let attached: Vec<_> = objects
        .iter()
        .copied()
        .filter(|o| other(o, at).is_some())
        .collect();
    let [a, b] = attached.as_slice() else {
        return None;
    };
    if layer(a) == layer(b)
        || !engineering::replaceable_copper(a)
        || !engineering::replaceable_copper(b)
    {
        return None;
    }
    Some(if layer(a) == face { *b } else { *a })
}

fn ids(items: &[&Value]) -> HashSet<String> {
    items
        .iter()
        .filter_map(|o| o["id"].as_str().map(str::to_owned))
        .collect()
}

fn patch(name: &str, removed: &[&Value], updates: &[Value], mut add: Vec<Value>) -> Value {
    let remove_ids: BTreeSet<_> = ids(removed).into_iter().collect();
    for (i, t) in add.iter_mut().enumerate() {
        t.as_object_mut().unwrap().remove("id");
        let key = format!("return/{remove_ids:?}/{i}/{t}");
        t["id"] = json!(Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()));
    }
    json!({"name":name,"remove_ids":remove_ids,"updates":updates,"add":add})
}

fn collapse(
    scene: &Value,
    bridge: &Chain<'_>,
    leads: [Option<&Chain<'_>>; 2],
    face: &str,
) -> Option<Value> {
    let net = bridge.start["net"].as_str()?;
    if !engineering::automatic_layer(scene, net, face) {
        return None;
    }
    let mut removed = bridge.tracks.clone();
    removed.extend([bridge.start, bridge.terminal]);
    let mut ends = [point(bridge.start, false)?, bridge.end];
    let mut budget = bridge.span();
    for (i, lead) in leads.iter().enumerate() {
        if let Some(lead) = lead {
            removed.extend(&lead.tracks);
            ends[i] = lead.end;
            budget += lead.span();
        }
    }
    let omit = ids(&removed);
    let mut clean = scene.clone();
    clean["objects"]
        .as_array_mut()?
        .retain(|o| !o["id"].as_str().is_some_and(|id| omit.contains(id)));
    let pin = |p: Point| json!({"x":p[0],"y":p[1]});
    let wire = json!({"net":net,"from":pin(ends[0]),"to":pin(ends[1])});
    let tracks = routing::search_path(&clean, &wire, face, bridge.width, 0)?;
    if tracks.is_empty() || tracks.iter().map(length).sum::<f64>() > budget + 0.5 {
        return None;
    }
    Some(patch("消除差分支路换层", &removed, &[], tracks))
}

fn trace(net: &str, face: &str, width: i64, a: Point, b: Point) -> Value {
    json!({"type":"track","layer":face,"width":width,"net":net,
        "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]})
}

// A bend inside a via's clearance void increases the unreferenced
// length. Keep the longer leg on both ends and place the short leg midway
// between the two holes. Compete against the simpler one-bend routes.
fn transitions(from: Point, to: Point, width: i64) -> Vec<Vec<Point>> {
    let delta = [to[0] - from[0], to[1] - from[1]];
    let run = delta[0].abs().min(delta[1].abs());
    let shift = delta.map(|v| run * v.signum());
    let diag = [from[0] + shift[0], from[1] + shift[1]];
    if diag == from || diag == to {
        return vec![vec![from, to]];
    }
    let straight = [to[0] - shift[0], to[1] - shift[1]];
    let axial = [straight[0] - from[0], straight[1] - from[1]];
    let span = axial[0].abs().max(axial[1].abs());
    let mut options = Vec::new();
    if span.min(run) >= width && span.max(run) >= 2 * width {
        let (long, short) = if run > span {
            (shift, axial)
        } else {
            (axial, shift)
        };
        let first = [from[0] + long[0] / 2, from[1] + long[1] / 2];
        let last = [first[0] + short[0], first[1] + short[1]];
        options.push(vec![from, first, last, to]);
    }
    options.push(vec![from, diag, to]);
    options.push(vec![from, straight, to]);
    options
}

fn straighten(
    scene: &Value,
    bridge: &Chain<'_>,
    lead: &Chain<'_>,
    out: &mut Vec<Value>,
) -> Option<()> {
    let pad = lead.terminal;
    let via = lead.start;
    let net = via["net"].as_str()?;
    let a = point(pad, false)?;
    let anchor = lead.end;
    let old = point(via, false)?;
    let tail = if bridge.start["id"] == via["id"] {
        bridge.end
    } else {
        point(bridge.start, false)?
    };
    let dim = dimensions(pad)?;
    let gap = engineering::pair_clearance(&scene["rules"], net, "pad", net, "via", lead.face());
    let axis = usize::from((old[1] - a[1]).abs() > (old[0] - a[0]).abs());
    let distance = (dim[axis] + via["diameter"].as_i64()? + 1) / 2 + gap;
    let mut loc = anchor;
    loc[axis] = a[axis] + (old[axis] - a[axis]).signum() * distance;
    if loc == old || loc == tail || loc == anchor {
        return None;
    }
    let mut removed = bridge.tracks.clone();
    removed.extend(&lead.tracks);
    let mut omit = ids(&removed);
    omit.insert(via["id"].as_str()?.to_owned());
    let clear = geometry::route_check(scene, &omit, gap);
    let mut moved = via.clone();
    moved["x"] = json!(loc[0]);
    moved["y"] = json!(loc[1]);
    if !clear(std::slice::from_ref(&moved)) {
        return None;
    }
    // Same-net pads are intentionally transparent to a trace router. Holes
    // must still remain outside every land, including those on the same net.
    let same = json!({"objects":rows(&scene["objects"]).filter(|o|o["net"]==net &&
        o["id"]!=via["id"] && matches!(o["type"].as_str(),Some("pad"|"via"))).collect::<Vec<_>>()});
    moved["net"] = Value::Null;
    if !geometry::route_check(&same, &HashSet::new(), gap)(&[moved]) {
        return None;
    }
    for path in transitions(loc, tail, bridge.width) {
        let mut add = vec![trace(net, lead.face(), lead.width, anchor, loc)];
        add.extend(
            path.windows(2)
                .map(|ab| trace(net, bridge.face(), bridge.width, ab[0], ab[1])),
        );
        if add.iter().map(length).sum::<f64>() <= bridge.span() + lead.span() + 0.5 && clear(&add) {
            let update = json!({"id":via["id"],"changes":{"x":loc[0],"y":loc[1]}});
            out.push(patch("拉直差分过孔引出", &removed, &[update], add));
        }
    }
    Some(())
}

fn explore(
    scene: &Value,
    objects: &[&Value],
    bridge: &Chain<'_>,
    out: &mut Vec<Value>,
) -> Option<()> {
    let vias = [bridge.start, bridge.terminal];
    let a = stem(objects, vias[0], bridge.face())?;
    let b = stem(objects, vias[1], bridge.face())?;
    if layer(a) != layer(b) || !bridge.isolated(objects) {
        return None;
    }
    let leads = [(a, vias[0]), (b, vias[1])].map(|(first, via)| {
        Chain::follow(objects, via, first).filter(|c| {
            c.terminal["type"] == "pad" && c.width == bridge.width && c.isolated(objects)
        })
    });
    if let Some(p) = collapse(
        scene,
        bridge,
        [leads[0].as_ref(), leads[1].as_ref()],
        layer(a),
    ) {
        out.push(p);
    }
    for lead in leads.iter().flatten() {
        straighten(scene, bridge, lead, out);
    }
    Some(())
}

pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    let mut out = vec![];
    if limit == 0 {
        return out;
    }
    let nets: BTreeSet<_> = pairs
        .iter()
        .filter(|p| p["reference_net"].is_string())
        .flat_map(|p| [p["positive"].as_str(), p["negative"].as_str()])
        .flatten()
        .filter(|n| {
            allowed.is_none_or(|set| set.contains(*n)) && !engineering::is_power_or_ground(data, n)
        })
        .collect();
    if nets.is_empty() {
        return out;
    }
    let scene = engineering::routing_scene(data);
    let mut attempts = 0;
    for net in nets {
        let objects: Vec<_> = rows(&data["objects"])
            .filter(|o| o["net"] == net && !engineering::is_teardrop(o))
            .collect();
        if objects.len() > 512 || objects.iter().any(|o| o["type"] == "zone") {
            continue;
        }
        for &via in objects.iter().filter(|o| o["type"] == "via") {
            let Some(at) = point(via, false) else {
                continue;
            };
            for &t in objects.iter().filter(|o| other(o, at).is_some()) {
                if let Some(bridge) = Chain::follow(&objects, via, t)
                    && bridge.terminal["type"] == "via"
                    && via["id"].as_str() < bridge.terminal["id"].as_str()
                {
                    explore(&scene, &objects, &bridge, &mut out);
                    attempts += 1;
                    if out.len() >= limit || attempts >= 16 {
                        out.truncate(limit);
                        return out;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::connectivity;

    fn example() -> (Value, Vec<Value>) {
        let pad = |id: &str, x: i64| json!({"id":id,"net":"LANE_P","layer":"F.Cu","type":"pad","w":700_000,"h":700_000,"x":x,"y":0});
        let via = |id: &str, x: i64| json!({"id":id,"net":"LANE_P","layer":"F.Cu","type":"via","layers":["F.Cu","B.Cu"],"diameter":600_000,"drill":300_000,"x":x,"y":0});
        let wire = |id: &str, face: &str, x: i64, x2: i64| json!({"id":id,"net":"LANE_P","layer":face,"type":"track","width":180_000,"x":x,"y":0,"x2":x2,"y2":0});
        let d = json!({"layers":["F.Cu","B.Cu"],"rules":{"clearance":175_000},"objects":[
            {"id":"board","type":"outline","w":20_000_000,"h":10_000_000},
            pad("launch",-4_000_000),pad("receive",4_000_000),via("v1",-2_000_000),via("v2",2_000_000),
            wire("left","F.Cu",-4_000_000,-2_000_000),wire("right","F.Cu",2_000_000,4_000_000),
            wire("part1","B.Cu",0,-2_000_000),wire("part2","B.Cu",2_000_000,0)]});
        (
            d,
            vec![
                json!({"name":"one","reference_net":"GND","positive":"LANE_P","negative":"LANE_N"}),
            ],
        )
    }
    #[test]
    fn restores_the_original_layer_without_moving_terminals() {
        let (mut d, p) = example();
        let list = proposals(&d, &p, None, 1);
        assert_eq!(list.len(), 1);
        let patch = &list[0];
        assert_eq!(rows(&patch["remove_ids"]).count(), 6);
        assert_eq!(rows(&patch["add"]).count(), 1);
        assert_eq!(patch["add"][0]["layer"], "F.Cu");
        assert_eq!(patch["add"][0]["width"], 180_000);
        let objects = d["objects"].as_array_mut().unwrap();
        objects.retain(|o| !rows(&patch["remove_ids"]).any(|v| o["id"] == *v));
        objects.extend(rows(&patch["add"]).cloned());
        assert_eq!(connectivity::inspect(&d)["fully_connected"], true);
    }
    #[test]
    fn locked_vias_branches_and_permission_limits_block_removal() {
        let (mut d, p) = example();
        let other = BTreeSet::from(["LANE_N".to_owned()]);
        assert!(proposals(&d, &p, Some(&other), 8).is_empty());
        assert!(proposals(&d, &p, None, 0).is_empty());
        d["objects"][3]["locked"] = json!(true);
        assert!(proposals(&d, &p, None, 8).is_empty());
        d["objects"][3]["locked"] = json!(false);
        d["objects"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"tap","type":"track","net":"LANE_P",
            "layer":"B.Cu","x":1_000_000,"x2":1_000_000,"y":0,"y2":1_000_000,"width":180_000}));
        assert!(proposals(&d, &p, None, 8).is_empty());
    }
    #[test]
    fn central_jog_moves_bends_away_from_both_plane_voids() {
        for end in [
            [900_000, 1_100_000],
            [-900_000, 1_100_000],
            [1_100_000, -250_000],
            [-1_100_000, -250_000],
        ] {
            let paths = transitions([0, 0], end, 150_000);
            let [_, first, last, _] = paths[0].as_slice() else {
                panic!("expected two bends")
            };
            assert!(first[0].abs().max(first[1].abs()) >= 400_000);
            assert_eq!(*first, [end[0] - last[0], end[1] - last[1]]);
            let span = |p: &Vec<Point>| {
                p.windows(2)
                    .map(|w| length(&trace("A", "F.Cu", 150_000, w[0], w[1])))
                    .sum::<f64>()
            };
            assert!((span(&paths[0]) - span(&paths[1])).abs() < 0.5);
        }
    }

    #[test]
    fn blocked_surface_route_keeps_the_barrels_and_straightens_the_pad_escape() {
        let (mut board, pairs) = example();
        let objects = board["objects"].as_array_mut().unwrap();
        objects[5]["x2"] = json!(-3_500_000);
        objects[5]["y2"] = json!(500_000);
        objects.extend([
            json!({"type":"pad","id":"barrier","net":"other","layer":"F.Cu","x":0,"y":0,"w":1_000_000,"h":5_000_000}),
            json!({"type":"track","id":"shelf","net":"LANE_P","layer":"F.Cu","width":180_000,"x":-3_500_000,"y":500_000,"x2":-2_500_000,"y2":500_000}),
            json!({"type":"track","id":"exit","net":"LANE_P","layer":"F.Cu","width":180_000,"x":-2_500_000,"y":500_000,"x2":-2_000_000,"y2":0}),
        ]);
        let drafts = proposals(&board, &pairs, None, 4);
        assert_eq!(drafts, proposals(&board, &pairs, None, 4));
        let patch = drafts
            .iter()
            .find(|d| d["updates"][0]["id"] == "v1")
            .unwrap();
        assert_eq!(
            patch["updates"][0]["changes"],
            json!({"x":-3_175_000,"y":0})
        );
        assert!(rows(&patch["remove_ids"]).all(|id| id != "v1" && id != "v2"));
        assert!(rows(&patch["add"]).all(|t| t["width"] == 180_000 && t["y"] == 0 && t["y2"] == 0));
    }
}
