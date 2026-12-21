//! Move a balanced group of series or feed-through lands together. Slide
//! each escape along its first straight and, when safe, its first 45° bend.
//! The remote side of that bend, branches and existing vias stay anchored.
use super::{Goal, coupled, placement, trunks};
use crate::design::{engineering, geometry, routing};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

type Point = [i64; 2];
type Segment = [Point; 2];

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn coords(o: &Value, keys: [&str; 2]) -> Option<Point> {
    let [x, y] = keys.map(|k| o[k].as_i64().filter(|n| n.unsigned_abs() <= 2_000_000_000));
    Some([x?, y?])
}
fn xy(o: &Value) -> Option<Point> {
    coords(o, ["x", "y"])
}
fn endpoints(o: &Value) -> Option<Segment> {
    Some([xy(o)?, coords(o, ["x2", "y2"])?])
}
fn moved(point: Point, delta: Point) -> Point {
    [0, 1].map(|i| point[i] + delta[i])
}
fn layer(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}

// Footprint bodies are not copper. Check their rotated envelopes in
// addition to pad clearance before narrowing the search to one placement.
fn envelope(part: &Value) -> Option<Point> {
    let [w, h] = coords(part, ["w", "h"])?;
    let angle = part["rotation"]
        .as_i64()
        .unwrap_or_default()
        .rem_euclid(360);
    let corners = [w, -w].map(|x| geometry::rotate((x.into(), h.into()), angle));
    Some([
        i64::try_from(corners[0].0.abs().max(corners[1].0.abs())).ok()?,
        i64::try_from(corners[0].1.abs().max(corners[1].1.abs())).ok()?,
    ])
}

struct Group<'a> {
    parts: Vec<&'a Value>,
    pads: Vec<&'a Value>,
}

impl<'a> Group<'a> {
    fn read(
        data: &'a Value,
        part: &'a Value,
        movable: &BTreeSet<String>,
        allowed: Option<&BTreeSet<String>>,
    ) -> Option<Self> {
        if part["type"] != "footprint"
            || part["locked"] == true
            || !movable.contains(part["name"].as_str()?)
        {
            return None;
        }
        let id = part["id"].as_str()?;
        let mut pads = vec![];
        for pad in rows(&data["objects"]).filter(|o| o["parent"] == id) {
            if pad["locked"] == true {
                return None;
            }
            let Some(net) = pad["net"].as_str().filter(|s| !s.is_empty()) else {
                if pad["type"] == "pad" {
                    return None;
                }
                continue;
            };
            if pad["type"] != "pad"
                || engineering::is_power_or_ground(data, net)
                || allowed.is_some_and(|set| !set.contains(net))
            {
                return None;
            }
            pads.push(pad);
        }
        (1..=8).contains(&pads.len()).then_some(Self {
            parts: vec![part],
            pads,
        })
    }

    fn balanced(&self, pairs: &[Value]) -> bool {
        let count = |net: &Value| self.pads.iter().filter(|pad| pad["net"] == *net).count();
        self.pads.iter().all(|pad| {
            pairs.iter().any(|p| {
                (p["positive"] == pad["net"] || p["negative"] == pad["net"])
                    && count(&p["positive"]) == count(&p["negative"])
            })
        })
    }

    fn changes(&self, data: &Value, delta: Point) -> Option<Vec<Value>> {
        let mut updates = vec![];
        for part in &self.parts {
            let [x, y] = moved(xy(part)?, delta);
            let mut next = (*part).clone();
            next["x"] = json!(x);
            next["y"] = json!(y);
            if !placement::inside_board(data, &next) {
                return None;
            }
            let size = envelope(part)?;
            for neighbor in rows(&data["objects"]).filter(|o| {
                o["type"] == "footprint"
                    && layer(o) == layer(part)
                    && !self.parts.iter().any(|m| m["id"] == o["id"])
            }) {
                let (Some(center), Some(other)) = (xy(neighbor), envelope(neighbor)) else {
                    continue;
                };
                if (0..2).all(|i| (center[i] - [x, y][i]).abs() * 2 < size[i] + other[i]) {
                    return None;
                }
            }
            updates.push(json!({"id":part["id"],"changes":{"x":x,"y":y}}));
        }
        Some(updates)
    }
}

fn editable(o: &Value) -> bool {
    o["type"] == "track"
        && engineering::replaceable_copper(o)
        && o.get("pts").is_none()
        && o["width"]
            .as_i64()
            .is_some_and(|w| (1..=2_000_000_000).contains(&w))
}

enum Stop<'a> {
    Fixed,
    Land(&'a Value),
    Diagonal(&'a Value, Point),
    Internal,
}

struct Escape<'a> {
    trace: &'a Value,
    pad: &'a Value,
    start: Point,
    end: Point,
    stop: Stop<'a>,
}

fn touches(a: &Value, b: &Value) -> bool {
    let (hits, unknown) = geometry::connectivity_contacts(&[a.clone(), b.clone()], &[]);
    !hits.is_empty() || !unknown.is_empty()
}

impl<'a> Escape<'a> {
    fn read(trace: &'a Value, group: &Group<'a>, net: &[&'a Value]) -> Option<Self> {
        if !editable(trace) {
            return None;
        }
        let [mut start, mut end] = endpoints(trace)?;
        let land = |p| {
            group.pads.iter().copied().find(|pad| {
                pad["net"] == trace["net"]
                    && routing::on_layer(pad, layer(trace))
                    && geometry::covers(pad, p)
            })
        };
        if land(start).is_none() {
            std::mem::swap(&mut start, &mut end);
        }
        let pad = land(start)?;
        let mut stop = if land(end).is_some() {
            Stop::Internal
        } else {
            Stop::Fixed
        };
        let mut neighbor = None;
        for &o in net {
            if o["id"] == trace["id"]
                || o["id"] == pad["id"]
                || !routing::on_layer(o, layer(trace))
                || !touches(trace, o)
            {
                continue;
            }
            let at_land =
                o["type"] == "track" && endpoints(o)?.into_iter().any(|p| geometry::covers(pad, p));
            if at_land {
                continue;
            }
            if !geometry::covers(o, end) {
                return None;
            }
            if matches!(stop, Stop::Internal) {
                continue;
            }
            if neighbor.replace(o).is_some() {
                return None;
            }
        }
        if let Some(o) = neighbor {
            if o["type"] == "pad" {
                stop = Stop::Land(o);
            } else if editable(o) && o["width"] == trace["width"] {
                let [a, b] = endpoints(o)?;
                let far = if a == end {
                    b
                } else if b == end {
                    a
                } else {
                    return None;
                };
                if far[0].abs_diff(end[0]) == far[1].abs_diff(end[1])
                    && net.iter().all(|&item| {
                        item["id"] == trace["id"]
                            || item["id"] == o["id"]
                            || !routing::on_layer(item, layer(trace))
                            || !touches(o, item)
                            || geometry::covers(item, far)
                    })
                {
                    stop = Stop::Diagonal(o, far);
                }
            }
        }
        Some(Self {
            trace,
            pad,
            start,
            end,
            stop,
        })
    }

    fn rebuild(&self, axis: usize, delta: Point) -> Option<Vec<(&Value, Segment)>> {
        let (mut tip, mut knee) = (moved(self.start, delta), self.end);
        if matches!(self.stop, Stop::Internal) {
            return Some(vec![(self.trace, [tip, moved(knee, delta)])]);
        }
        let width = self.trace["width"].as_i64()?;
        let side = 1 - axis;
        let rise = (knee[axis] - self.start[axis]).signum();
        let [lo, hi] = coupled::landing(self.pad, width)?;
        if !(lo[side]..=hi[side]).contains(&self.start[side]) {
            return None;
        }
        tip[axis] = delta[axis] + if rise > 0 { hi[axis] } else { lo[axis] };
        let mut out = vec![];
        if delta[side] != 0 {
            knee[side] += delta[side];
            match self.stop {
                Stop::Fixed => return None,
                Stop::Internal => unreachable!(),
                Stop::Land(pad) => {
                    let [min, max] = coupled::landing(pad, width)?;
                    if !(0..2).all(|i| (min[i]..=max[i]).contains(&knee[i])) {
                        return None;
                    }
                }
                Stop::Diagonal(next, far) => {
                    let across = (far[side] - self.end[side]).signum();
                    let along = (far[axis] - self.end[axis]).signum();
                    if along != rise || (far[side] - knee[side]) * across < width / 2 {
                        return None;
                    }
                    knee[axis] += along * across * delta[side];
                    out.push((next, [knee, far]));
                }
            }
        }
        if (knee[axis] - tip[axis]) * rise < width {
            return None;
        }
        out.push((self.trace, [tip, knee]));
        Some(out)
    }
}

struct Region<'a> {
    group: Group<'a>,
    leads: Vec<Escape<'a>>,
    axis: usize,
    width: i64,
    nets: BTreeSet<&'a str>,
    affected: HashSet<String>,
}
impl<'a> Region<'a> {
    fn read(data: &'a Value, group: Group<'a>) -> Option<Self> {
        let nets = group
            .pads
            .iter()
            .map(|p| p["net"].as_str())
            .collect::<Option<BTreeSet<_>>>()?;
        let mut leads = vec![];
        let mut affected = HashSet::new();
        let mut orientations = BTreeSet::new();
        let mut width = i64::MAX;
        for &name in &nets {
            let copper: Vec<_> = rows(&data["objects"])
                .filter(|o| {
                    o["net"] == name
                        && !engineering::is_teardrop(o)
                        && matches!(o["type"].as_str(), Some("track" | "pad" | "via" | "zone"))
                })
                .collect();
            if copper.len() > 512 || copper.iter().any(|o| o["type"] == "zone") {
                return None;
            }
            for &pad in group.pads.iter().filter(|o| o["net"] == name) {
                affected.insert(pad["id"].as_str()?.to_owned());
                let mut landed = false;
                for &trace in &copper {
                    if trace["id"] == pad["id"]
                        || !(routing::on_layer(pad, layer(trace))
                            || routing::on_layer(trace, layer(pad)))
                        || !touches(pad, trace)
                    {
                        continue;
                    }
                    if !editable(trace) || !engineering::automatic_layer(data, name, layer(trace)) {
                        return None;
                    }
                    landed = true;
                    if !affected.insert(trace["id"].as_str()?.to_owned()) {
                        continue;
                    }
                    let lead = Escape::read(trace, &group, &copper)?;
                    if !matches!(lead.stop, Stop::Internal) {
                        let axis = usize::from(lead.start[0] == lead.end[0]);
                        if lead.start[1 - axis] != lead.end[1 - axis] || lead.start == lead.end {
                            return None;
                        }
                        orientations.insert(axis);
                        width = width.min(trace["width"].as_i64()?);
                    }
                    leads.push(lead);
                }
                if !landed {
                    return None;
                }
            }
        }
        if orientations.len() != 1
            || rows(&data["objects"])
                .any(|o| o["parent"].as_str().is_some_and(|p| affected.contains(p)))
        {
            return None;
        }
        Some(Self {
            group,
            leads,
            axis: *orientations.first()?,
            width,
            nets,
            affected,
        })
    }

    fn offsets(&self, data: &Value) -> BTreeSet<Point> {
        let axis = self.axis;
        let side = 1 - axis;
        let pitch = self.width;
        let mut across = BTreeSet::from([0, -pitch / 2, pitch / 2, -pitch / 10, pitch / 10]);
        let mut along = BTreeSet::from([-pitch, pitch, -pitch / 2, pitch / 2]);
        for lead in &self.leads {
            if matches!(lead.stop, Stop::Internal) {
                continue;
            }
            let run = lead.end[axis] - lead.start[axis];
            along.insert(run / 2);
            along.insert(run / 4);
            // Include the limiting offset past a neighboring terminal, which
            // may be much smaller than an ordinary placement search step.
            for o in rows(&data["objects"]).filter(|o| {
                o["type"] == "pad"
                    && o["shape"] == "rect"
                    && o["net"] != lead.trace["net"]
                    && routing::on_layer(o, layer(lead.trace))
            }) {
                let Some(center) = xy(o) else { continue };
                if !(lead.start[axis].min(lead.end[axis])..=lead.start[axis].max(lead.end[axis]))
                    .contains(&center[axis])
                {
                    continue;
                }
                let rotation = o["rotation"].as_i64().unwrap_or_default().rem_euclid(180);
                if rotation % 90 != 0 {
                    continue;
                }
                let Some(edge) = o[if side == usize::from(rotation == 90) {
                    "w"
                } else {
                    "h"
                }]
                .as_i64() else {
                    continue;
                };
                let distance = center[side] - lead.start[side];
                let gap = engineering::pair_clearance(
                    &data["rules"],
                    lead.trace["net"].as_str().unwrap_or(""),
                    "track",
                    o["net"].as_str().unwrap_or(""),
                    "pad",
                    layer(lead.trace),
                );
                let room =
                    distance.abs() - gap - (edge + lead.trace["width"].as_i64().unwrap() + 1) / 2;
                if (1..pitch).contains(&room) {
                    across.insert(room * distance.signum());
                }
            }
        }
        let mut steps = BTreeSet::new();
        for forward in along.into_iter().filter(|v| v.abs() >= 50_000) {
            for &shift in &across {
                let mut step = [0; 2];
                step[axis] = forward;
                step[side] = shift;
                steps.insert(step);
            }
        }
        steps
    }
}

fn replace(edge: &Value, [a, b]: Segment) -> Option<Value> {
    let id = edge["id"].as_str()?;
    let key = Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        format!("paired-region/{id}/{a:?}/{b:?}").as_bytes(),
    );
    Some(
        json!({"type":"track","id":key,"layer":edge["layer"],"width":edge["width"],"net":edge["net"],
        "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]}),
    )
}

// Project each candidate against the real pad locations. Only the normal
// refilled task trial can assess changes to return paths and board DRC.
type Rank = [i64; 6];
struct Baseline {
    goal: Goal,
    copper: Value,
    scores: Vec<[i64; 8]>,
}
impl Baseline {
    fn scores(copper: &Value) -> Option<Vec<[i64; 8]>> {
        let mut result = vec![];
        for pair in engineering::inspect_pairs(copper) {
            let nets = &pair["nets"];
            let raw = |i: usize| nets[i]["uncoupled_nm"].as_i64().unwrap_or(0);
            let part =
                |i: usize, k: &str| nets[i]["uncoupled_by_region_nm"][k].as_i64().unwrap_or(0);
            result.push([
                part(0, "trunk"),
                part(1, "trunk"),
                raw(0) - part(0, "pad"),
                raw(1) - part(1, "pad"),
                raw(0),
                raw(1),
                pair["length_delta_nm"].as_i64()?,
                nets[0]["length_nm"].as_i64()? + nets[1]["length_nm"].as_i64()?,
            ]);
        }
        (!result.is_empty()).then_some(result)
    }
    fn new(data: &Value, pairs: &[Value], region: &Region<'_>, goal: Goal) -> Option<Self> {
        let mut rules = vec![];
        for pair in pairs.iter().filter(|p| {
            p["positive"]
                .as_str()
                .is_some_and(|n| region.nets.contains(n))
        }) {
            let mut p = pair.clone();
            p.as_object_mut()?.remove("reference_net");
            rules.push(p);
        }
        let lines: Vec<_> = rows(&data["objects"])
            .filter(|o| {
                matches!(o["type"].as_str(), Some("track" | "pad" | "via"))
                    && o["net"].as_str().is_some_and(|n| region.nets.contains(n))
            })
            .collect();
        let copper = json!({"objects":lines,"rules":{"differential_pairs":rules}});
        Some(Self {
            scores: Self::scores(&copper)?,
            goal,
            copper,
        })
    }
    fn rank(&self, remove: &HashSet<String>, add: &[Value], delta: Point) -> Option<Rank> {
        let mut copper = self.copper.clone();
        let lines = copper["objects"].as_array_mut()?;
        lines.retain(|o| !o["id"].as_str().is_some_and(|id| remove.contains(id)));
        lines.extend_from_slice(add);
        let next = Self::scores(&copper)?;
        let mut rank = [0, 0, 0, 0, 0, delta[0].abs() + delta[1].abs()];
        for (prev, now) in self.scores.iter().zip(next) {
            if self.goal == Goal::Optimize && (0..7).any(|i| now[i] > prev[i]) {
                return None;
            }
            for i in 0..6 {
                rank[i / 2] += now[i] - prev[i];
            }
            rank[3] += now[6] - prev[6];
            rank[4] += now[7] - prev[7];
        }
        // A shorter stub under a land is insufficient to justify a move.
        (rank[0] < 0
            || rank[1] < 0
            || rank[2] == 0 && rank[3] < 0
            || self.goal == Goal::Sufficient && rank[3] < 0 && rank[2] != rank[4])
            .then_some(rank)
    }
}

impl Region<'_> {
    fn draft(
        &self,
        data: &Value,
        scene: &Value,
        baseline: &Baseline,
        delta: Point,
        trunk: Option<&Value>,
    ) -> Option<(Rank, Value)> {
        let mut remove = BTreeSet::new();
        let mut add = vec![];
        for lead in &self.leads {
            for (line, segment) in lead.rebuild(self.axis, delta)? {
                if !remove.insert(line["id"].as_str()?) {
                    return None;
                }
                add.push(replace(line, segment)?);
            }
        }
        if let Some(other) = trunk {
            for id in rows(&other["remove_ids"]) {
                if !remove.insert(id.as_str()?) {
                    return None;
                }
            }
            add.extend(rows(&other["add"]).cloned());
        }
        let mut moved_copper = add.clone();
        for &pad in &self.group.pads {
            let mut next = pad.clone();
            let [x, y] = moved(xy(pad)?, delta);
            next["x"] = json!(x);
            next["y"] = json!(y);
            moved_copper.push(next);
        }
        let omit = self
            .affected
            .iter()
            .cloned()
            .chain(remove.iter().map(|v| (*v).to_owned()))
            .collect();
        let gap = self
            .leads
            .iter()
            .map(|lead| {
                engineering::layer_rule(
                    &data["rules"],
                    lead.trace["net"].as_str().unwrap_or(""),
                    layer(lead.trace),
                    "clearance",
                )
            })
            .max()?;
        let peer = json!({"objects":moved_copper});
        if !geometry::route_check(scene, &omit, gap)(&moved_copper)
            || !geometry::route_check(&peer, &HashSet::new(), gap)(&moved_copper)
        {
            return None;
        }
        let updates = self.group.changes(data, delta)?;
        let rank = baseline.rank(&omit, &moved_copper, delta)?;
        let patch = json!({"name":format!("差分区域联动 · {} 器件 · {} 端",self.group.parts.len(),self.group.pads.len()),
            "updates":updates,"remove_ids":remove,"add":add});
        Some((rank, patch))
    }
}

pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    movable: &BTreeSet<String>,
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
    goal: Goal,
) -> Vec<Value> {
    if movable.is_empty() || pairs.is_empty() || limit == 0 {
        return vec![];
    }
    let candidates: Vec<_> = rows(&data["objects"])
        .filter_map(|o| Group::read(data, o, movable, allowed))
        .filter(|g| {
            g.pads.iter().all(|pad| {
                pairs
                    .iter()
                    .any(|p| p["positive"] == pad["net"] || p["negative"] == pad["net"])
            })
        })
        .collect();
    let mut groups = vec![];
    for (i, a) in candidates.iter().enumerate() {
        if a.balanced(pairs) {
            groups.push(Group {
                parts: a.parts.clone(),
                pads: a.pads.clone(),
            });
            continue;
        }
        for b in &candidates[i + 1..] {
            if a.pads.len() != b.pads.len() || layer(a.parts[0]) != layer(b.parts[0]) {
                continue;
            }
            let group = Group {
                parts: [a.parts[0], b.parts[0]].to_vec(),
                pads: a.pads.iter().chain(&b.pads).copied().collect(),
            };
            if group.balanced(pairs) {
                groups.push(group);
            }
        }
    }
    if groups.is_empty() {
        return vec![];
    }
    let scene = engineering::routing_scene(data);
    let extra = trunks::proposals(data, pairs, goal, allowed, 4);
    let mut drafts = vec![];
    for group in groups.into_iter().take(8) {
        let Some(region) = Region::read(data, group) else {
            continue;
        };
        let Some(base) = Baseline::new(data, pairs, &region, goal) else {
            continue;
        };
        let trunk = extra.iter().find(|p| {
            rows(&p["add"]).all(|o| o["net"].as_str().is_some_and(|n| region.nets.contains(n)))
                && rows(&p["remove_ids"])
                    .all(|id| id.as_str().is_some_and(|s| !region.affected.contains(s)))
        });
        let offsets = region.offsets(data);
        // A farther corridor repair may share a bend with this move. If
        // they conflict, keep the local two-sided reconstruction available.
        for extra in trunk.into_iter().map(Some).chain([None]) {
            let best = offsets
                .iter()
                .take(100)
                .filter_map(|&step| region.draft(data, &scene, &base, step, extra))
                .min_by_key(|d| d.0);
            if let Some(draft) = best {
                drafts.push(draft);
                break;
            }
        }
    }
    drafts.sort_by_key(|d| d.0);
    drafts
        .into_iter()
        .take(limit)
        .map(|(_, patch)| patch)
        .collect()
}
#[cfg(test)]
mod tests;
