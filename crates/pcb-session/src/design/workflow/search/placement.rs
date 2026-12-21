//! Local translations and whole-region placements. The driver tears out affected
//! routes, routes them again and asks the full board evaluator to accept or
//! reject a branch. Estimated spans and congestion never authorize an edit.
mod channel;
mod global;
use super::trial;
use crate::design::{engineering, geometry};
pub(super) use channel::channel_moves;
use clipper2_rust::{self as clip, Path64, Point64 as Pt};
pub(super) use global::regions;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Point = [i64; 2];
const STEP: i64 = 50_000;

fn position(o: &Value, x: &str, y: &str) -> Option<Point> {
    let p = [o[x].as_i64()?, o[y].as_i64()?];
    p.iter()
        .all(|v| v.unsigned_abs() <= 2_000_000_000)
        .then_some(p)
}
fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1]]
}
fn minus(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn distance(delta: Point) -> i64 {
    let [dx, dy] = delta.map(i64::abs);
    dx.max(dy) + dx.min(dy) * 414 / 1000
}
fn median(points: &[Point]) -> Point {
    std::array::from_fn(|i| {
        let mut values: Vec<_> = points.iter().map(|p| p[i]).collect();
        values.sort_unstable();
        let n = values.len();
        // Pad displacements are bounded by the board coordinate range.
        (values[n / 2] + values[(n - 1) / 2]).div_euclid(2)
    })
}

#[derive(Clone, Copy)]
struct Rect {
    lo: Point,
    hi: Point,
}

impl Rect {
    fn point(p: Point) -> Self {
        Self { lo: p, hi: p }
    }
    fn include(&mut self, p: Point) {
        for (i, v) in p.into_iter().enumerate() {
            self.lo[i] = self.lo[i].min(v);
            self.hi[i] = self.hi[i].max(v);
        }
    }
    fn object(o: &Value) -> Option<Self> {
        if let Some(points) = o["points"].as_array() {
            let mut bounds = None;
            for p in points {
                let pos = [p[0].as_i64()?, p[1].as_i64()?];
                bounds.get_or_insert(Self::point(pos)).include(pos);
            }
            return bounds;
        }
        let pos = position(o, "x", "y")?;
        let mut bounds = Self::point(pos);
        let side = |key: &str| {
            o[key]
                .as_i64()
                .or_else(|| o["diameter"].as_i64())
                .filter(|n| (1..=2_000_000_000).contains(n))
                .map(|n| i128::from((n + 1) / 2))
        };
        let (width, height) = (side("w")?, side("h")?);
        for x in [width, -width] {
            for y in [height, -height] {
                let (dx, dy) = geometry::rotate((x, y), o["rotation"].as_i64().unwrap_or(0));
                bounds.include(plus(pos, [dx as i64, dy as i64]));
            }
        }
        Some(bounds)
    }
    fn shift(self, d: Point) -> Self {
        Self {
            lo: plus(self.lo, d),
            hi: plus(self.hi, d),
        }
    }
    fn grow(self, d: i64) -> Self {
        Self {
            lo: minus(self.lo, [d; 2]),
            hi: plus(self.hi, [d; 2]),
        }
    }
    fn intersects(self, b: Self) -> bool {
        (0..2).all(|i| self.lo[i] < b.hi[i] && b.lo[i] < self.hi[i])
    }
    fn inside(self, path: &Path64) -> bool {
        let corners = [
            Pt::new(self.lo[0], self.lo[1]),
            Pt::new(self.hi[0], self.lo[1]),
            Pt::new(self.hi[0], self.hi[1]),
            Pt::new(self.lo[0], self.hi[1]),
        ];
        // A concave notch may enter the rectangle without covering a corner.
        corners
            .iter()
            .all(|&p| clip::point_in_polygon(p, path) != clip::PointInPolygonResult::IsOutside)
            && !(0..path.len()).any(|i| {
                let vertex = path[i];
                if self.lo[0] < vertex.x
                    && vertex.x < self.hi[0]
                    && self.lo[1] < vertex.y
                    && vertex.y < self.hi[1]
                {
                    return true;
                }
                (0..4).any(|j| {
                    clip::segments_intersect(
                        path[i],
                        path[(i + 1) % path.len()],
                        corners[j],
                        corners[(j + 1) % 4],
                        false,
                    )
                })
            })
    }
}

fn side(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}
fn interface(o: &Value) -> bool {
    let name = o["name"].as_str().unwrap_or_default();
    let prefix = name
        .trim_end_matches(|ch: char| ch.is_ascii_digit())
        .to_ascii_uppercase();
    if matches!(
        prefix.as_str(),
        "J" | "P" | "CN" | "X" | "H" | "MH" | "FID" | "SW" | "ANT" | "USB"
    ) {
        return true;
    }
    ["library", "value", "role", "category", "name"]
        .iter()
        .filter_map(|k| o[*k].as_str())
        .any(|s| {
            let token = s.to_ascii_lowercase();
            [
                "mount",
                "mechanical",
                "connector",
                "conn_",
                "header",
                "socket",
                "switch",
                "button",
                "fiducial",
                "hole",
                "terminal",
                "antenna",
                "usb-c",
                "usb_c",
                "接口",
                "安装",
                "机械",
                "按键",
                "连接器",
            ]
            .iter()
            .any(|word| token.contains(word))
        })
}

struct Part<'a> {
    name: &'a str,
    id: &'a str,
    face: &'a str,
    center: Point,
    bounds: Rect,
    pins: Vec<(&'a str, Point)>,
    movable: bool,
    ordinary: bool,
    poured: bool,
    angle: i64,
    orientations: i64,
}

impl<'a> Part<'a> {
    fn read(data: &'a Value, o: &'a Value, children: &[&'a Value]) -> Option<Self> {
        let name = o["name"].as_str().unwrap_or_default();
        let id = o["id"].as_str()?;
        let mut bounds = Rect::object(o)?;
        let mut pins = vec![];
        let mut movable = !id.is_empty() && !name.trim().is_empty() && o["locked"] != true;
        let mut ordinary = !interface(o);
        let mut poured = false;
        for &child in children {
            let net = child["net"].as_str().unwrap_or_default();
            movable &= child["locked"] != true;
            if child["type"] != "pad" {
                movable &= net.is_empty();
                continue;
            }
            ordinary &= child["drill"].as_i64().unwrap_or_default() == 0
                && child["mount"].as_str().is_none_or(|mount| mount == "smd");
            if let Some(pad) = Rect::object(child) {
                bounds.include(pad.lo);
                bounds.include(pad.hi);
            }
            if !net.is_empty() {
                if trial::poured_ground(data, child) {
                    poured = true;
                    continue;
                }
                movable &= !engineering::is_power_or_ground(data, net);
                // A split rail name may still indicate a local supply even
                // when the board has not assigned it to a net class.
                ordinary &= !net
                    .split(['_', '-', '.', '/'])
                    .filter(|token| !token.is_empty() && *token != net)
                    .any(|token| engineering::is_power_or_ground(data, token));
                pins.push((net, position(child, "x", "y")?));
            }
        }
        Some(Self {
            name,
            id,
            face: side(o),
            center: position(o, "x", "y")?,
            bounds,
            movable: movable && !pins.is_empty(),
            pins,
            ordinary,
            poured,
            angle: o["rotation"].as_i64().unwrap_or_default().rem_euclid(360),
            orientations: if children.iter().all(|c| c["type"] == "pad") && children.len() <= 64 {
                4
            } else {
                1
            },
        })
    }
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct Pose {
    i: usize,
    at: Point,
    turns: i64,
}
impl Pose {
    fn transform(self, p: &Part<'_>, point: Point) -> Point {
        let [x, y] = minus(point, p.center);
        plus(
            self.at,
            match self.turns {
                1 => [-y, x],
                2 => [-x, -y],
                3 => [y, -x],
                _ => [x, y],
            },
        )
    }
    fn bounds(self, p: &Part<'_>) -> Rect {
        let mut b = Rect::point(self.transform(p, p.bounds.lo));
        b.include(self.transform(p, p.bounds.hi));
        b
    }
    fn update(self, p: &Part<'_>) -> Option<Value> {
        let [x, y] = self.at;
        if self.turns == 0 && distance(minus(self.at, p.center)) < STEP {
            return None;
        }
        let mut u = json!({"id":p.id,"changes":{"x":x,"y":y}});
        if self.turns != 0 {
            u["changes"]["rotation"] = json!((p.angle + 90 * self.turns) % 360);
        }
        Some(u)
    }
}

struct Block<'a> {
    owner: &'a str,
    via_net: Option<&'a str>,
    copper: Option<&'a str>,
    face: &'a str,
    rect: Rect,
}
struct Track<'a> {
    id: &'a str,
    net: &'a str,
    face: &'a str,
    rect: Rect,
}
struct Scene<'a> {
    outline: Path64,
    edge: i64,
    gap: i64,
    grid: i64,
    width: i64,
    parts: Vec<Part<'a>>,
    blocks: Vec<Block<'a>>,
    tracks: Vec<Track<'a>>,
    nets: BTreeMap<&'a str, Vec<(&'a str, Point)>>,
}

impl<'a> Scene<'a> {
    fn read(data: &'a Value) -> Option<Self> {
        let objects = data["objects"].as_array()?;
        let rule = |key: &str| {
            data["rules"][key]
                .as_i64()
                .unwrap_or(0)
                .clamp(0, 2_000_000_000)
        };
        let mut scene = Self {
            outline: engineering::board_outline(data).ok()?,
            edge: rule("board_edge_clearance"),
            gap: rule("clearance"),
            width: rule("preferred_track_width").max(100_000),
            grid: data["grid_nm"]
                .as_i64()
                .unwrap_or(100_000)
                .clamp(STEP, 250_000),
            parts: vec![],
            blocks: vec![],
            tracks: vec![],
            nets: BTreeMap::new(),
        };
        let mut children = BTreeMap::<_, Vec<_>>::new();
        let mut names = BTreeMap::new();
        for o in objects {
            let owner = o["parent"].as_str().unwrap_or_default();
            if !owner.is_empty() {
                children.entry(owner).or_default().push(o);
            }
            let net = o["net"].as_str().unwrap_or_default();
            match o["type"].as_str() {
                Some("footprint" | "pad" | "via" | "keepout") => {
                    let is_body = o["type"] == "footprint";
                    if is_body {
                        *names
                            .entry(o["name"].as_str().unwrap_or_default())
                            .or_insert(0) += 1;
                    }
                    if o["type"] == "pad" && !net.is_empty() {
                        scene
                            .nets
                            .entry(net)
                            .or_default()
                            .push((owner, position(o, "x", "y")?));
                    }
                    let all_layers = o["type"] == "via"
                        || o["type"] == "keepout"
                        || o["drill"].as_i64().unwrap_or(0) > 0;
                    if let Some(rect) = Rect::object(o) {
                        scene.blocks.push(Block {
                            copper: (!is_body).then_some(net),
                            via_net: (o["type"] == "via").then_some(net),
                            owner: if is_body { o["id"].as_str()? } else { owner },
                            face: if all_layers { "" } else { side(o) },
                            rect,
                        });
                    }
                }
                Some("track") => {
                    if let (Some(a), Some(b)) = (position(o, "x", "y"), position(o, "x2", "y2")) {
                        let mut rect = Rect::point(a);
                        rect.include(b);
                        scene.tracks.push(Track {
                            id: o["id"].as_str().unwrap_or_default(),
                            net,
                            face: side(o),
                            rect: rect.grow(o["width"].as_i64().unwrap_or(250_000) / 2),
                        });
                    }
                }
                _ => (),
            }
        }
        for o in objects.iter().filter(|o| o["type"] == "footprint") {
            let name = o["name"].as_str().unwrap_or_default();
            if names[name] == 1 {
                let attached = children
                    .get(o["id"].as_str()?)
                    .map_or(&[][..], Vec::as_slice);
                if let Some(part) = Part::read(data, o, attached) {
                    scene.parts.push(part);
                }
            }
        }
        Some(scene)
    }
}

// The supply exception changes only the electrical eligibility check.
// Keep connectors, mechanical parts and edge footprints fixed as usual.
pub(super) fn retain_ordinary(data: &Value, taps: &mut BTreeSet<String>) {
    if taps.is_empty() {
        return;
    }
    let Some(scene) = Scene::read(data) else {
        taps.clear();
        return;
    };
    taps.retain(|name| {
        scene.parts.iter().any(|p| {
            p.name == name
                && p.ordinary
                && p.bounds
                    .grow(scene.edge.max(500_000))
                    .inside(&scene.outline)
        })
    });
}

pub(super) fn auto_movable(
    data: &Value,
    nets: Option<&BTreeSet<String>>,
    follow_ground: bool,
) -> BTreeSet<String> {
    let Some(scene) = Scene::read(data) else {
        return BTreeSet::new();
    };
    scene
        .parts
        .iter()
        .filter(|p| {
            p.movable
                && p.ordinary
                && (follow_ground || !p.poured)
                && p.bounds
                    .grow(scene.edge.max(500_000))
                    .inside(&scene.outline)
                && nets.is_none_or(|scope| p.pins.iter().all(|(net, _)| scope.contains(*net)))
        })
        .map(|p| p.name.to_owned())
        .collect()
}

type Shift = Vec<(usize, Point)>;
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Single,
    Group,
    Compress,
    Swap,
    Region,
}

impl Scene<'_> {
    // Each attached net gets a vote, regardless of fanout. Use pad-relative
    // displacement so a component with asymmetric lands keeps its pin offsets.
    fn targets(&self, index: usize, skip: Option<usize>, focus: &BTreeSet<String>) -> Vec<Point> {
        let part = &self.parts[index];
        let mut goals = vec![];
        for &(net, pin) in &part.pins {
            let deltas: Vec<_> = self.nets[net]
                .iter()
                .filter(|(id, _)| *id != part.id && skip.is_none_or(|j| *id != self.parts[j].id))
                .map(|(_, p)| minus(*p, pin))
                .collect();
            if !deltas.is_empty() {
                let d = median(&deltas);
                if focus.contains(net) {
                    goals.extend([d, d]);
                }
                goals.push(d);
            }
        }
        goals
    }

    fn proposals(&self, active: &[usize], focus: &BTreeSet<String>) -> BTreeMap<Shift, Kind> {
        let mut pool = BTreeMap::new();
        let mut add = |family: Kind, mut shifts: Shift| {
            shifts.sort_unstable();
            if shifts
                .iter()
                .all(|(_, d)| d[0].abs().max(d[1].abs()) >= STEP)
            {
                pool.entry(shifts).or_insert(family);
            }
        };
        let snapped =
            |d: Point| d.map(|v| ((v + self.grid / 2 * v.signum()) / self.grid) * self.grid);
        for &index in active {
            let part = &self.parts[index];
            let mut goals = self.targets(index, None, focus);
            if goals.is_empty() {
                continue;
            }
            let target = median(&goals);
            goals.sort_unstable_by_key(|d| std::cmp::Reverse(distance(*d)));
            goals.dedup();
            for goal in std::iter::once(target).chain(goals.into_iter().take(4)) {
                let [dx, dy] = goal;
                for delta in [
                    goal,
                    [dx, 0],
                    [0, dy],
                    [dx / 2, dy / 2],
                    [3 * dx / 4, 3 * dy / 4],
                    [dx / 4, dy / 4],
                ] {
                    add(Kind::Single, vec![(index, snapped(delta))]);
                }
            }
            // A small sideways escape can release a congested channel even
            // when this footprint already sits on its net medians.
            for offset in [self.grid, -self.grid] {
                add(Kind::Single, vec![(index, [offset, 0])]);
                add(Kind::Single, vec![(index, [0, offset])]);
            }
            let mut peers: Vec<_> = active
                .iter()
                .copied()
                .filter(|&j| j != index && self.parts[j].face == part.face)
                .collect();
            peers.sort_unstable_by_key(|&j| distance(minus(part.center, self.parts[j].center)));
            if let Some(&other) = peers.iter().find(|&&j| {
                let peer = &self.parts[j];
                part.pins.len() == peer.pins.len()
                    && minus(part.bounds.hi, part.bounds.lo)
                        == minus(peer.bounds.hi, peer.bounds.lo)
            }) {
                let diff = minus(self.parts[other].center, part.center);
                add(Kind::Swap, vec![(index, diff), (other, diff.map(|d| -d))]);
            }
            for other in peers.into_iter().take(2) {
                let peer = &self.parts[other];
                let mut external = self.targets(index, Some(other), focus);
                external.extend(self.targets(other, Some(index), focus));
                let mut steps = vec![[0, 0]];
                if !external.is_empty() {
                    let [dx, dy] = median(&external);
                    steps.extend([[dx, dy], [dx / 2, dy / 2], [dx, 0], [0, dy]]);
                    // Also align a shared escape corridor with an endpoint.
                    for [x, y] in external.into_iter().take(4) {
                        steps.extend([[x, 0], [0, y]]);
                    }
                }
                let separation = minus(peer.center, part.center);
                let axis = usize::from(separation[1].abs() > separation[0].abs());
                let room = if separation[axis] > 0 {
                    peer.bounds.lo[axis] - part.bounds.hi[axis]
                } else {
                    part.bounds.lo[axis] - peer.bounds.hi[axis]
                };
                let shrink =
                    ((room - self.gap) / self.grid).max(0) * self.grid * separation[axis].signum();
                for step in steps {
                    let delta = snapped(step);
                    add(Kind::Group, vec![(index, delta), (other, delta)]);
                    if shrink != 0 {
                        let mut first = delta;
                        let mut second = delta;
                        first[axis] += shrink / 2;
                        second[axis] -= shrink - shrink / 2;
                        add(Kind::Compress, vec![(index, first), (other, second)]);
                    }
                }
            }
        }
        pool
    }

    fn opportunity(&self, index: usize, focus: &BTreeSet<String>) -> i64 {
        self.targets(index, None, focus)
            .into_iter()
            .map(distance)
            .sum()
    }

    fn score(&self, plan: &Shift, focus: &BTreeSet<String>) -> Option<i64> {
        let mut score = 0;
        let mut changed = BTreeMap::new();
        let mut nets = BTreeSet::new();
        let mut proposed = vec![];
        for &(index, delta) in plan {
            let part = &self.parts[index];
            changed.insert(part.id, delta);
            nets.extend(part.pins.iter().map(|(net, _)| *net));
            let bounds = part.bounds.shift(delta);
            if !bounds.grow(self.edge).inside(&self.outline)
                || proposed
                    .iter()
                    .any(|&r| bounds.grow(self.gap).intersects(r))
            {
                return None;
            }
            proposed.push(bounds);
            score -= distance(delta) / 100;
        }
        for &(index, delta) in plan {
            let part = &self.parts[index];
            let rect = part.bounds.shift(delta).grow(self.gap);
            if self.blocks.iter().any(|b| {
                (b.face.is_empty() || b.face == part.face)
                    && !changed.contains_key(b.owner)
                    && b.rect.intersects(rect)
            }) {
                return None;
            }
            // Tracks are soft obstacles. Ignore tracks that this move tears
            // out, and penalize increasing the number of foreign crossings.
            let before = part.bounds.grow(self.gap + self.grid);
            let after = before.shift(delta);
            for t in &self.tracks {
                if t.face == part.face && !nets.contains(t.net) {
                    score += self.grid
                        * (i64::from(before.intersects(t.rect))
                            - i64::from(after.intersects(t.rect)));
                }
            }
        }
        // Compare complete net spans, not individual pad moves. A group
        // translation leaves internal nets unchanged and is scored only once.
        for net in nets {
            let pins = &self.nets[net];
            let span = |moved: bool| {
                let mut positions = pins.iter().map(|(owner, p)| {
                    if moved {
                        plus(*p, changed.get(owner).copied().unwrap_or_default())
                    } else {
                        *p
                    }
                });
                let mut bounds = Rect::point(positions.next().expect("net contains the moved pad"));
                for point in positions {
                    bounds.include(point);
                }
                distance(minus(bounds.hi, bounds.lo))
            };
            score += (span(false) - span(true)) * if focus.contains(net) { 3 } else { 1 };
        }
        Some(score)
    }
}

pub(in crate::design::workflow) fn inside_board(data: &Value, part: &Value) -> bool {
    let Ok(outline) = engineering::board_outline(data) else {
        return false;
    };
    Rect::object(part).is_some_and(|rect| rect.inside(&outline))
}

// Build a larger placement change from disjoint promising translations.
// Rescore the entire region after every addition since shared net spans and
// crowding change when both endpoints move.
fn region(
    scene: &Scene<'_>,
    ranked: &[(std::cmp::Reverse<i64>, Kind, Shift)],
    focus: &BTreeSet<String>,
) -> Option<(std::cmp::Reverse<i64>, Kind, Shift)> {
    let mut combined = Shift::new();
    let mut score = 0;
    let mut examined = 0;
    for (std::cmp::Reverse(value), _, plan) in ranked {
        if *value <= 0 || examined >= 96 {
            break;
        }
        if plan.iter().any(|p| combined.iter().any(|old| old.0 == p.0)) {
            continue;
        }
        examined += 1;
        let previous = combined.len();
        combined.extend(plan);
        if let Some(new_score) = scene.score(&combined, focus).filter(|s| *s > score) {
            score = new_score;
        } else {
            combined.truncate(previous);
        }
    }
    (combined.len() > 2).then_some((std::cmp::Reverse(score), Kind::Region, combined))
}

pub(super) fn moves(
    data: &Value,
    movable: &BTreeSet<String>,
    focus: &BTreeSet<String>,
    limit: usize,
) -> Vec<Vec<Value>> {
    if limit == 0 || movable.is_empty() {
        return vec![];
    }
    let Some(scene) = Scene::read(data) else {
        return vec![];
    };
    let mut active: Vec<_> = scene
        .parts
        .iter()
        .enumerate()
        .filter(|(_, part)| part.movable && movable.contains(part.name))
        .map(|(index, _)| index)
        .collect();
    active.sort_by_cached_key(|&index| std::cmp::Reverse(scene.opportunity(index, focus)));
    // Bound the expensive neighborhood on large boards. Include multiple
    // families before filling the remaining slots in estimated gain order.
    active.truncate(limit.clamp(8, 24));
    let mut ranked: Vec<_> = scene
        .proposals(&active, focus)
        .into_iter()
        .filter_map(|(plan, kind)| {
            Some((std::cmp::Reverse(scene.score(&plan, focus)?), kind, plan))
        })
        .collect();
    ranked.sort_unstable();
    if let Some(plan) = region(&scene, &ranked, focus) {
        ranked.push(plan);
        ranked.sort_unstable();
    }
    let mut used = BTreeSet::new();
    let mut selected = vec![];
    for (idx, (std::cmp::Reverse(gain), kind, _)) in ranked.iter().enumerate() {
        if *gain >= 0 && used.insert(*kind) {
            selected.push(idx);
        }
    }
    for idx in 0..ranked.len() {
        if selected.len() >= limit {
            break;
        }
        if !selected.contains(&idx) {
            selected.push(idx);
        }
    }
    selected
        .into_iter()
        .take(limit)
        .map(|idx| {
            ranked[idx]
                .2
                .iter()
                .map(|&(i, d)| {
                    let part = &scene.parts[i];
                    let [x, y] = plus(part.center, d);
                    json!({"id":part.id,"changes":{"x":x,"y":y}})
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> Value {
        json!({"rules":{"clearance":150_000,"board_edge_clearance":250_000},"objects":[
            {"type":"outline","id":"edge","w":30_000_000,"h":20_000_000},
            {"id":"a","type":"footprint","name":"A1","x":-8_000_000,"y":0,"w":1_800_000,"h":800_000,"rotation":90},
            {"id":"b","type":"footprint","name":"B1","x":-3_000_000,"y":0,"w":1_800_000,"h":800_000,"rotation":90},
            {"id":"p1","type":"pad","parent":"a","net":"left","x":-8_000_000,"y":0,"w":600_000,"h":600_000},
            {"id":"p2","type":"pad","parent":"b","net":"right","x":-3_000_000,"y":0,"w":600_000,"h":600_000},
            {"id":"q1","type":"pad","net":"left","x":9_000_000,"y":3_000_000,"w":600_000,"h":600_000},
            {"id":"q2","type":"pad","net":"right","x":4_000_000,"y":3_000_000,"w":600_000,"h":600_000},
            {"id":"barrier","type":"keepout","x":0,"y":0,"w":1_000_000,"h":4_000_000}
        ]})
    }

    #[test]
    fn auto_scope_requires_all_pads_and_excludes_locked_power_mechanical_and_edge() {
        let mut data = board();
        let expected = BTreeSet::from(["A1".to_owned()]);
        assert_eq!(
            auto_movable(&data, Some(&BTreeSet::from(["left".to_owned()])), true),
            expected
        );
        data["objects"][2]["library"] = json!("Edge Connector");
        assert_eq!(auto_movable(&data, None, true), expected);
        for (i, key, value) in [
            (1, "locked", json!(true)),
            (3, "locked", json!(true)),
            (3, "net", json!("3V3")),
            (1, "name", json!("J14")),
            (3, "drill", json!(300_000)),
            (1, "x", json!(-14_400_000)),
        ] {
            let mut modified = data.clone();
            modified["objects"][i][key] = value;
            assert!(auto_movable(&modified, None, true).is_empty(), "{key}");
        }
    }

    #[test]
    fn bounded_search_includes_group_swap_and_single_without_touching_source() {
        let data = board();
        let names = auto_movable(&data, None, true);
        let focus = BTreeSet::from(["left".to_owned()]);
        let options = moves(&data, &names, &focus, 128);
        assert_eq!(moves(&data, &names, &focus, 0), Vec::<Vec<Value>>::new());
        assert!(!options.is_empty());
        assert!(options.iter().any(|p| p.len() == 1));
        assert!(options.iter().any(|p| p.len() == 2
            && p[0]["changes"]["x"] == -3_000_000
            && p[1]["changes"]["x"] == -8_000_000));
        assert!(
            options
                .iter()
                .any(|p| p.len() == 2 && p.iter().all(|v| v["changes"]["y"] == 3_000_000))
        );
        assert!(options.iter().any(|p| p.len() == 2
            && p[1]["changes"]["x"].as_i64().unwrap() - p[0]["changes"]["x"].as_i64().unwrap()
                == 1_000_000));
        assert_eq!(moves(&data, &names, &focus, 2), options[..2]);
        for plan in options {
            for update in plan {
                let [x, y] = position(&update["changes"], "x", "y").unwrap();
                assert!(x.abs() <= 14_350_000 && y.abs() <= 8_850_000);
                assert!(x.abs() >= 1_050_000 || y.abs() >= 3_050_000);
            }
        }
        assert_eq!(data, board());
    }

    #[test]
    fn focus_increases_priority_but_foreign_tracks_cost_more_than_torn_up_routes() {
        let mut data = board();
        let plan = vec![(0, [2_000_000, 0])];
        let ordinary = BTreeSet::new();
        let focus = BTreeSet::from(["left".to_owned()]);
        let score = |data: &Value, focus: &BTreeSet<String>| {
            Scene::read(data).unwrap().score(&plan, focus).unwrap()
        };
        let baseline = score(&data, &ordinary);
        assert!(score(&data, &focus) > baseline);
        data["objects"].as_array_mut().unwrap().push(json!({
            "type":"track","net":"right","layer":"Top Layer","width":150_000,
            "x":-6_000_000,"y":-2_000_000,"x2":-6_000_000,"y2":2_000_000
        }));
        assert!(score(&data, &ordinary) < baseline);
        data["objects"].as_array_mut().unwrap().last_mut().unwrap()["net"] = json!("left");
        assert_eq!(score(&data, &ordinary), baseline);
    }

    #[test]
    fn concave_outline_cannot_cut_through_placement_envelope() {
        let notch = [
            [-5, -5],
            [5, -5],
            [5, 5],
            [1, 5],
            [1, 0],
            [-1, 0],
            [-1, 5],
            [-5, 5],
        ]
        .map(|[x, y]| Pt::new(x, y))
        .to_vec();
        let rect = Rect {
            lo: [-2, -1],
            hi: [2, 1],
        };
        assert!(!rect.inside(&notch));
        assert!(rect.shift([0, -3]).inside(&notch));
    }
}
