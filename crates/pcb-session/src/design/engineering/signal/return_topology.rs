//! Additional evidence for `RETURN_PATH`. The raw gap lengths remain untouched.
//! A bridge needs a plated barrel touching the local copper island on BOTH
//! reference layers. Its XY distance is a placement metric, not a current path.
//! Via clearance counts only gap overlap with a signal via's clearance disk.
//! Unknown or truncated evidence sets `complete=false`. Compare missing bridges
//! and unknowns before distances, since a missing bridge has no distance.
use super::super::pair_clearance;
use super::{
    P, References, Trace, Triangle, Value, cross, dot, end, json, layer, length, n, pos, rows,
    stackup, sub, xy,
};
use crate::design::{connectivity, geometry};
use std::collections::{BTreeSet, HashMap};

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

// Native filled polygons are a conforming triangulation. A shared vertex
// alone, or triangles carrying the same zone ID, do not prove continuity.
fn components(triangles: &[Triangle]) -> Vec<usize> {
    let mut edges = HashMap::new();
    let mut parent: Vec<_> = (0..triangles.len()).collect();
    for (i, t) in triangles.iter().enumerate() {
        let p = t.p.map(|v| v.map(|x| x as i64));
        for k in 0..3 {
            let (a, b) = (p[k], p[(k + 1) % 3]);
            if let Some(j) = edges.remove(&(b, a)) {
                let (left, right) = (root(&mut parent, i), root(&mut parent, j));
                parent[left.max(right)] = left.min(right);
            } else {
                edges.insert((a, b), i);
            }
        }
    }
    (0..parent.len()).map(|i| root(&mut parent, i)).collect()
}

struct Plane {
    triangles: Vec<Triangle>,
    island: Vec<usize>,
    clearance: i64,
    pad_clearance: i64,
}

impl Plane {
    fn load(
        data: &Value,
        reference: &str,
        side: &str,
        signal: &str,
        has_vias: bool,
        has_terminals: bool,
    ) -> Option<Self> {
        let mut triangles = Vec::new();
        let mut clearance = i64::MAX;
        for zone in rows(data).filter(|o| {
            super::super::is_plane(o)
                && o["filled"] != false
                && o["net"] == reference
                && layer(o) == side
        }) {
            for poly in zone["filled_polygons"].as_array()? {
                let tri = Triangle::parse(poly)?;
                // PTH endpoints also need a real copper boundary on this foil.
                if has_vias || has_terminals || triangles.is_empty() {
                    triangles.push(tri);
                }
            }
            // The smallest applicable gap gives a conservative via envelope
            // where several zones with different clearances share one foil.
            clearance = clearance.min(n(zone, "clearance", 200_000));
        }
        if triangles.is_empty() {
            return None;
        }
        let pad_clearance = clearance.max(pair_clearance(
            &data["rules"],
            reference,
            "zone",
            signal,
            "pad",
            side,
        ));
        let gap = pair_clearance(&data["rules"], reference, "zone", signal, "via", side);
        // Same round-join approximation margin as copper::obstacle.
        let clearance = clearance.max(gap).saturating_add(2_000);
        Some(Self {
            island: if has_vias {
                components(&triangles)
            } else {
                vec![]
            },
            triangles,
            clearance,
            pad_clearance,
        })
    }

    fn radius(&self, via: &Value) -> f64 {
        n(via, "diameter", 0) as f64 * 0.5 + self.clearance as f64
    }

    // Follow the actual straight escape, including a short jog within the
    // antipad. A fork into unrelated islands has no unambiguous local anchor.
    fn anchor(&self, tracks: &[&Value], via: &Value, side: &str) -> Option<usize> {
        let origin = xy(via);
        let radius = self.radius(via);
        let mut seen = BTreeSet::new();
        let mut todo = vec![origin];
        let mut local = None;
        while let Some(p) = todo.pop() {
            for (index, o) in tracks.iter().enumerate() {
                if layer(o) != side || (xy(o) != p && end(o) != p) || !seen.insert(index) {
                    continue;
                }
                let t = Trace::from(o)?;
                let forward = xy(o) == p;
                let first = self
                    .triangles
                    .iter()
                    .enumerate()
                    .filter_map(|(i, tri)| {
                        let (lo, hi) = t.coverage(tri)?;
                        Some((if forward { lo } else { t.len - hi }, self.island[i]))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let next = if forward { end(o) } else { xy(o) };
                let Some((d, component)) = first else {
                    if length(sub(pos(next), pos(origin))) > radius {
                        return None;
                    }
                    todo.push(next);
                    continue;
                };
                let offset = sub(pos(p), pos(origin));
                let direction = sub(pos(next), pos(p));
                let q = [0, 1].map(|k| offset[k] + direction[k] * d / t.len);
                if length(q) > radius || local.is_some_and(|previous| previous != component) {
                    return None;
                }
                local = Some(component);
            }
        }
        local
    }

    // A witness lies in the plated annulus, never in the drill itself. A
    // conservative miss is possible for custom pads or a narrow thermal spoke.
    fn contacts(&self, component: usize, witnesses: &[P]) -> bool {
        self.triangles.iter().zip(&self.island).any(|(t, &id)| {
            id == component
                && witnesses.iter().any(|&p| {
                    (0..2).all(|i| p[i] >= t.min[i] && p[i] <= t.max[i])
                        && (0..3)
                            .all(|i| cross(sub(t.p[(i + 1) % 3], t.p[i]), sub(p, t.p[i])) >= 0.)
                })
        })
    }
}

fn annulus(o: &Value) -> Option<[P; 4]> {
    if o["plated"] == false
        || matches!(o["mount"].as_str(), Some("np_thru_hole" | "smd"))
        || o.get("contours").is_some()
        || !o["x"].is_i64()
        || !o["y"].is_i64()
    {
        return None;
    }
    let drill = o["drill"].as_i64()?;
    let (width, height) = if o["type"] == "via" {
        let d = o["diameter"].as_i64()?;
        (d, d)
    } else if matches!(
        o["shape"].as_str().unwrap_or("rect"),
        "rect" | "rectangle" | "oval" | "oblong" | "circle" | "round" | "roundrect"
    ) {
        (o["w"].as_i64()?, o["h"].as_i64()?)
    } else {
        return None;
    };
    let (dx, dy) = (n(o, "drill_x", drill), n(o, "drill_y", drill));
    if drill <= 0 || dx <= 0 || dy <= 0 || dx >= width || dy >= height {
        return None;
    }
    let (sin, cos) = (n(o, "rotation", 0) as f64).to_radians().sin_cos();
    let [x, y] = pos(xy(o));
    let along = (width as f64 + dx as f64) * 0.25;
    let across = (height as f64 + dy as f64) * 0.25;
    Some([
        [x + cos * along, y + sin * along],
        [x - cos * along, y - sin * along],
        [x - sin * across, y + cos * across],
        [x + sin * across, y - cos * across],
    ])
}

struct Context<'a> {
    refs: References,
    planes: HashMap<String, Plane>,
    tracks: Vec<&'a Value>,
    vias: Vec<&'a Value>,
    terminals: Vec<&'a Value>,
    bridges: Vec<&'a Value>,
}

impl Context<'_> {
    fn bridge(
        &self,
        via: &Value,
        signal: [&str; 2],
        sides: [&str; 2],
    ) -> Option<(&'static str, Option<&Value>)> {
        let [a, b] = sides;
        let (pa, pb) = (self.planes.get(a)?, self.planes.get(b)?);
        let (ia, ib) = (
            pa.anchor(&self.tracks, via, signal[0])?,
            pb.anchor(&self.tracks, via, signal[1])?,
        );
        if a == b && ia == ib {
            return Some(("shared_plane", None));
        }
        let mut candidates = self.bridges.clone();
        candidates.sort_unstable_by_key(|o| (distance(via, o), o["id"].as_str()));
        let result = candidates.into_iter().find(|o| {
            let Some(points) = annulus(o) else {
                return false;
            };
            let layers = connectivity::active_layers(o, &self.refs.layers, true);
            layers.iter().any(|s| s == a)
                && layers.iter().any(|s| s == b)
                && pa.contacts(ia, &points)
                && pb.contacts(ib, &points)
        });
        Some((
            if result.is_some() {
                "bridged"
            } else {
                "unbridged"
            },
            result,
        ))
    }
}

fn distance(a: &Value, b: &Value) -> i64 {
    length(sub(pos(xy(a)), pos(xy(b)))).round() as i64
}

impl Context<'_> {
    fn transitions(&self) -> Vec<Value> {
        let mut rows = vec![];
        let refs = &self.refs;
        for &via in &self.vias {
            let at = xy(via);
            let mut touched: Vec<_> = self
                .tracks
                .iter()
                .filter(|o| xy(o) == at || end(o) == at)
                .filter_map(|o| stackup::index(layer(o), &refs.layers))
                .collect();
            touched.sort_unstable();
            touched.dedup();
            let span = stackup::span(via, &refs.layers);
            let valid = annulus(via).is_some()
                && stackup::check_via(via, &refs.layers).is_ok()
                && touched.len() >= 2
                && span.is_some_and(|(a, b)| touched.iter().all(|i| (a..=b).contains(i)));
            if touched.len() < 2 {
                let (a, b) = span.unwrap_or((0, refs.layers.len().saturating_sub(1)));
                touched = vec![a, b];
            }
            for layers in touched.windows(2) {
                let layers = [layers[0], layers[1]];
                let signal = layers.map(|i| refs.layers.get(i).map_or("", String::as_str));
                let sides = layers.map(|i| {
                    refs.plane
                        .get(i)
                        .copied()
                        .flatten()
                        .filter(|&j| refs.filled[j])
                        .map(|j| refs.layers[j].as_str())
                });
                let (status, bridge) = match sides {
                    [Some(a), Some(b)] if valid => self.bridge(via, signal, [a, b]),
                    _ => None,
                }
                .unwrap_or(("unknown", None));
                rows.push(json!({"object_id":via["id"],"location_nm":at,"layers":signal,
                    "reference_layers":sides,"status":status,"bridge_id":bridge.map(|b|&b["id"]),
                    "bridge_name":bridge.map(|b|&b["name"]),"bridge_type":bridge.map(|b|&b["type"]),
                    "bridge_location_nm":bridge.map(xy),"bridge_distance_nm":bridge.map(|b|distance(via,b))}));
            }
        }
        rows
    }

    // A terminal clearance is an entire measured span, never a partial
    // discount. A trace passing through the pad, a fork, or a jog with no
    // actual reference copper on the terminal segment stays unproven.
    fn terminal(&self, span: &Value) -> Option<&Value> {
        let side = span["reference_layer"].as_str()?;
        let plane = self.planes.get(side)?;
        let id = span["object_id"].as_str()?;
        let &track = self.tracks.iter().find(|t| t["id"] == id)?;
        let segment = Trace::from(track)?;
        let forward = span["locations_nm"][0] == json!(xy(track));
        let reverse = span["locations_nm"][1] == json!(end(track));
        if forward == reverse {
            return None;
        }
        let at = if forward { xy(track) } else { end(track) };
        let &pad = self.terminals.iter().find(|o| xy(o) == at)?;
        let active = connectivity::active_layers(pad, &self.refs.layers, true);
        if !active.iter().any(|l| l == side)
            || !active.iter().any(|l| l == layer(track))
            || self
                .tracks
                .iter()
                .chain(&self.vias)
                .any(|o| !std::ptr::eq(*o, track) && geometry::touches(o, pad))
        {
            return None;
        }

        // Recheck the nearest projected edge rather than accepting a short
        // trace whose entire length sits in an arbitrary plane void.
        let distance = plane
            .triangles
            .iter()
            .filter_map(|tri| {
                let (lo, hi) = segment.coverage(tri)?;
                Some(if forward { lo } else { segment.len - hi })
            })
            .min_by(f64::total_cmp)?;
        let radius = pad["w"].as_i64()?.min(pad["h"].as_i64()?) as f64 * 0.5;
        // Same 2 um approximation as copper::obstacle. Use the inscribed
        // radius even for oblong or rectangular lands, never the diagonal.
        let nominal = radius + plane.pad_clearance as f64;
        (distance.round() as i64 == span["length_nm"].as_i64()?
            && distance >= radius
            && (distance - nominal).abs() <= 2_000.)
            .then_some(pad)
    }

    // Intersect the measured gap with the union of *signal* via clearance
    // disks on this foil. Only real, observed gaps contribute to either sum.
    fn gap(&self, span: &Value) -> Option<i64> {
        let side = span["reference_layer"].as_str()?;
        let plane = self.planes.get(side)?;
        let idx = stackup::index(side, &self.refs.layers)?;
        let point = |p: &Value| Some([p[0].as_f64()?, p[1].as_f64()?]);
        let a = point(&span["locations_nm"][0])?;
        let v = sub(point(&span["locations_nm"][1])?, a);
        let len = length(v);
        if len == 0. {
            return None;
        }
        let dir = v.map(|x| x / len);
        let mut hits = vec![];
        for &via in &self.vias {
            let (start, stop) = stackup::span(via, &self.refs.layers)?;
            if !(start..=stop).contains(&idx) {
                continue;
            }
            annulus(via)?;
            stackup::check_via(via, &self.refs.layers).ok()?;
            let offset = sub(pos(xy(via)), a);
            let x = dot(offset, dir);
            let r2 = plane.radius(via).powi(2) - cross(offset, dir).powi(2);
            if r2 <= 0. {
                continue;
            }
            let (lo, hi) = ((x - r2.sqrt()).max(0.), (x + r2.sqrt()).min(len));
            if hi > lo {
                hits.push((lo, hi));
            }
        }
        hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut last = 0_f64;
        let mut covered = 0.;
        for (lo, hi) in hits {
            covered += (hi - last.max(lo)).max(0.);
            last = last.max(hi);
        }
        Some((covered / len * n(span, "length_nm", 0) as f64).round() as i64)
    }
}

fn plated_terminals<'a>(data: &'a Value, net: &str) -> Vec<&'a Value> {
    rows(data)
        .filter(|o| o["net"] == net)
        .filter(|o| {
            o["type"] == "pad"
                && o["mount"] == "thru_hole"
                && o["plated"] == true
                && annulus(o).is_some()
                && match (o.get("drill_x"), o.get("drill_y")) {
                    (None, None) => true,
                    (Some(x), Some(y)) => x
                        .as_i64()
                        .zip(y.as_i64())
                        .is_some_and(|(x, y)| x.min(y) == n(o, "drill", 0)),
                    _ => false,
                }
                && o["id"].is_string()
        })
        .collect()
}

fn context<'a>(data: &'a Value, net: &str, reference: &str) -> (Context<'a>, bool) {
    let refs = References::new(data, reference);
    let select = |o: &&Value| o["net"] == net;
    let tracks: Vec<_> = rows(data)
        .filter(select)
        .filter(|o| o["type"] == "track")
        .collect();
    let vias: Vec<_> = rows(data)
        .filter(select)
        .filter(|o| o["type"] == "via")
        .collect();
    let terminals = plated_terminals(data, net);
    let bridges = rows(data)
        .filter(|o| {
            o["net"] == reference
                && (o["type"] == "via" || o["type"] == "pad" && n(o, "drill", 0) > 0)
                && (o["type"] != "via" || stackup::check_via(o, &refs.layers).is_ok())
        })
        .collect();
    let sides: BTreeSet<_> = tracks.iter().filter_map(|o| refs.face(o)).collect();
    let mut complete = !tracks.is_empty()
        && tracks.iter().all(|o| {
            ["x", "y", "x2", "y2"].iter().all(|&k| o[k].is_i64())
                && Trace::from(o).is_some()
                && refs.face(o).is_some()
        });
    let mut planes = HashMap::new();
    for side in sides {
        match Plane::load(
            data,
            reference,
            side,
            net,
            !vias.is_empty(),
            !terminals.is_empty(),
        ) {
            Some(p) => {
                planes.insert(side.to_owned(), p);
            }
            None => complete = false,
        }
    }
    let ctx = Context {
        refs,
        planes,
        tracks,
        vias,
        terminals,
        bridges,
    };
    (ctx, complete)
}

// True only for complete evidence consisting entirely of PTH end clearances.
pub(super) fn analyze(data: &Value, net: &str, reference: &str, info: &mut Value) -> bool {
    let (ctx, mut complete) = context(data, net, reference);
    let transitions = ctx.transitions();
    let count = |status: &str| transitions.iter().filter(|t| t["status"] == status).count();
    let unknown = count("unknown");
    let total = n(info, "unreferenced_nm", 0);
    let mut clearance = 0;
    let mut terminal = 0;
    let mut plane_gap = 0;
    let mut missing = 0;
    let mut measured = 0;
    for span in info["unreferenced_spans"]
        .as_array_mut()
        .into_iter()
        .flatten()
    {
        measured += 1;
        let len = n(span, "length_nm", 0);
        let via = ctx.gap(span);
        if via == Some(0)
            && let Some(pad) = ctx.terminal(span)
        {
            terminal += len;
            span["gap_kind"] = json!("terminal_clearance");
            span["terminal_id"] = pad["id"].clone();
            span["terminal_name"] = pad["name"].clone();
            continue;
        }
        span["gap_kind"] = json!(if let Some(inside) = via {
            clearance += inside;
            plane_gap += len - inside;
            if inside == len {
                "via_clearance"
            } else if inside == 0 {
                "plane_gap"
            } else {
                "mixed"
            }
        } else {
            missing += len;
            "unknown"
        });
    }
    if measured < n(info, "unreferenced_span_count", 0) || (measured == 0 && total > 0) {
        complete = false;
        missing = (total - clearance - terminal - plane_gap).max(missing);
    }
    // Per-span integer rounding may differ from the original total by a
    // few nm. Keep the budget additive without erasing the raw measurement.
    let mut delta = total - clearance - terminal - plane_gap - missing;
    let terminal_only = complete
        && measured > 0
        && terminal > 0
        && missing == 0
        && plane_gap == 0
        && clearance == 0
        && unknown == 0
        && count("unbridged") == 0;
    let mut amounts = [&mut clearance, &mut terminal, &mut plane_gap, &mut missing];
    amounts.sort_unstable();
    for amount in amounts.into_iter().rev() {
        let adjustment = delta.max(-*amount);
        *amount += adjustment;
        delta -= adjustment;
    }
    info["return_topology"] = json!({"reference_net":reference,
        "complete":complete && unknown==0 && missing==0,
        "via_clearance_nm":clearance,"terminal_clearance_nm":terminal,
        "plane_gap_nm":plane_gap,"unknown_gap_nm":missing,
        "transition_count":transitions.len(),"unbridged_count":count("unbridged"),"unknown_count":unknown,
        "max_bridge_distance_nm":transitions.iter().map(|t|n(t,"bridge_distance_nm",0)).max().unwrap_or(0),
        "transitions":transitions});
    terminal_only && terminal == total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Value {
        let mut board = json!({"layers":["F.Cu","In1.Cu","In2.Cu","B.Cu"],"objects":[
            {"type":"track","id":"a","net":"S","layer":"F.Cu","x":0,"y":0,"x2":3_200_000,"y2":0},
            {"type":"track","id":"b","net":"S","layer":"B.Cu","x":3_200_000,"y":0,"x2":0,"y2":0},
            {"type":"via","id":"s","net":"S","x":0,"y":0,"diameter":500_000,"drill":300_000},
            {"type":"via","id":"blind","net":"R","x":900_000,"y":500_000,
                "layer":"F.Cu","end_layer":"In1.Cu","diameter":500_000,"drill":300_000},
            {"type":"via","id":"island","net":"R","x":900_000,"y":1_500_000,
                "diameter":500_000,"drill":300_000},
            {"type":"via","id":"stitch","net":"R","x":2_400_000,"y":700_000,
                "diameter":500_000,"drill":300_000}
        ]});
        for side in ["In1.Cu", "In2.Cu"] {
            board["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"zone","layer":side,
                "net":"R","filled":true,"clearance":200_000,"filled_polygons":[
                [[450_000,-1_000_000],[3_500_000,-1_000_000],[450_000,1_000_000]],
                [[3_500_000,-1_000_000],[3_500_000,1_000_000],[450_000,1_000_000]],
                [[450_000,1_100_000],[3_500_000,1_100_000],[450_000,3_000_000]]]}));
        }
        board
    }

    fn measure(data: &Value) -> Value {
        let tracks: Vec<_> = rows(data)
            .filter(|o| o["type"] == "track")
            .filter_map(Trace::from)
            .collect();
        let mut warnings = vec![];
        let rule = json!({"reference_net":"R"});
        let mut info = json!({});
        super::super::inspect_reference(
            data,
            &rule,
            "S",
            &tracks,
            &mut HashMap::new(),
            &mut info,
            &mut warnings,
        );
        let total = n(&info, "unreferenced_nm", -1);
        assert_eq!(warnings[0]["code"], "RETURN_PATH");
        let t = &info["return_topology"];
        assert_eq!(
            total,
            n(t, "via_clearance_nm", 0)
                + n(t, "terminal_clearance_nm", 0)
                + n(t, "plane_gap_nm", 0)
                + n(t, "unknown_gap_nm", 0)
        );
        info
    }

    #[test]
    fn nearest_requires_both_local_islands_and_a_plated_barrel() {
        let mut data = board();
        let info = measure(&data);
        let t = &info["return_topology"];
        assert_eq!(t["complete"], true);
        assert_eq!(t["transition_count"], 1);
        assert_eq!(t["transitions"][0]["bridge_id"], "stitch");
        assert_eq!(t["max_bridge_distance_nm"], 2_500_000);
        assert_eq!(t["via_clearance_nm"], 900_000);
        assert_eq!(info["unreferenced_spans"][0]["gap_kind"], "via_clearance");
        // The nearest via does not reach In2 and the next sits on another
        // island in the very same zone. A non-plated pad is no substitute.
        data["objects"][5] = json!({"type":"pad","id":"barrel","net":"R","x":2_400_000,"y":700_000,
            "drill":300_000,"w":500_000,"h":500_000,"plated":false});
        assert_eq!(measure(&data)["return_topology"]["unbridged_count"], 1);
        data["objects"][5]["plated"] = json!(true);
        assert_eq!(
            measure(&data)["return_topology"]["transitions"][0]["bridge_id"],
            "barrel"
        );
    }

    #[test]
    fn actual_same_plane_missing_plane_and_malformed_fill() {
        let mut data = board();
        data["objects"][7]["filled"] = json!(false);
        assert_eq!(
            measure(&data)["return_topology"]["transitions"][0]["status"],
            "shared_plane"
        );
        data["objects"][6]["filled_polygons"] = json!([[[0, 0], [0, 0], [0, 0]]]);
        assert_eq!(measure(&data)["return_topology"]["complete"], false);
        data["objects"][6]["filled"] = json!(false);
        let info = measure(&data);
        let t = &info["return_topology"];
        assert_eq!(t["unknown_count"], 1);
        assert_eq!(t["unknown_gap_nm"], 6_400_000);
        assert_eq!(info["unreferenced_spans"][0]["gap_kind"], "unknown");
    }

    #[test]
    fn large_split_is_not_discounted_as_via_clearance() {
        let mut data = board();
        data["objects"][6]["filled_polygons"][0][0][0] = json!(1_000_000);
        data["objects"][6]["filled_polygons"][0][2][0] = json!(1_000_000);
        data["objects"][6]["filled_polygons"][1][2][0] = json!(1_000_000);
        let info = measure(&data);
        assert_eq!(info["unreferenced_spans"][0]["gap_kind"], "mixed");
        assert_eq!(info["return_topology"]["plane_gap_nm"], 548_000);
        assert_eq!(info["return_topology"]["unknown_count"], 1);
    }

    #[test]
    fn a_blind_signal_via_cannot_explain_a_gap_below_its_span() {
        let mut data = board();
        data["objects"][2]["layer"] = json!("F.Cu");
        data["objects"][2]["end_layer"] = json!("In1.Cu");
        let info = measure(&data);
        assert_eq!(info["unreferenced_spans"][1]["gap_kind"], "plane_gap");
        assert_eq!(info["return_topology"]["via_clearance_nm"], 450_000);
        assert_eq!(info["return_topology"]["unknown_count"], 1);
        assert_eq!(info["return_topology"]["complete"], false);
    }

    #[test]
    fn truncation_cannot_hide_unexplained_gaps() {
        let data = board();
        let mut info = measure(&data);
        info["unreferenced_spans"].as_array_mut().unwrap().pop();
        analyze(&data, "S", "R", &mut info);
        assert_eq!(info["return_topology"]["complete"], false);
        assert_eq!(info["return_topology"]["unknown_gap_nm"], 450_000);
    }
}

#[cfg(test)]
mod terminal_tests;
