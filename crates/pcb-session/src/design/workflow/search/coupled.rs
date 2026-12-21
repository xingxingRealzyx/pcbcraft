//! Route both conductors of a two-terminal differential pair at once. Keep
//! polarity, layer and width. The same isolated trial as a manual edit owns
//! the final refill, coupling projection, connectivity and acceptance checks.
use crate::design::{engineering, geometry, routing, stackup};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

type Point = [i64; 2];
type Path = Vec<Point>;
type Paths = [Path; 2];

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn coord(n: &Value) -> Option<i64> {
    n.as_i64().filter(|x| x.unsigned_abs() <= 2_000_000_000)
}

fn orient([x, y]: Point, horizontal: bool) -> Point {
    if horizontal { [y, x] } else { [x, y] }
}

#[derive(Clone, Copy)]
struct Land {
    at: Point,
    half: Point,
    inset: Point,
}

impl Land {
    fn read(o: &Value, horizontal: bool, width: i64) -> Option<Self> {
        let angle = o["rotation"].as_i64().unwrap_or(0).rem_euclid(180);
        let dim = orient(
            [coord(&o["w"])?, coord(&o["h"])?],
            horizontal != (angle == 90),
        );
        if dim.iter().any(|&n| n <= 0) {
            return None;
        }
        let half = dim.map(|n| (n + 1) / 2);
        // Keep the complete round end cap on copper. Custom, drilled and
        // oblique lands only use their original center.
        let inset = if angle % 90 == 0
            && o["shape"] == "rect"
            && o["mount"] == "smd"
            && o["drill"].as_i64().unwrap_or_default() == 0
            && o.get("contours").is_none()
        {
            dim.map(|n| ((n - width) / 2 - width / 20).max(0))
        } else {
            [0, 0]
        };
        Some(Self {
            at: orient([coord(&o["x"])?, coord(&o["y"])?], horizontal),
            half,
            inset,
        })
    }
}

/// Shared with multi-terminal routing. The interval is for the track
/// center, leaving the same end-cap margin as the two-terminal solver.
pub(super) fn landing(pad: &Value, width: i64) -> Option<[Point; 2]> {
    let land = Land::read(pad, false, width)?;
    Some([-1, 1].map(|s| [0, 1].map(|i| land.at[i] + s * land.inset[i])))
}

pub(super) struct Pair<'a> {
    nets: [&'a str; 2],
    pads: [[&'a Value; 2]; 2],
    remove: BTreeSet<&'a str>,
    face: String,
    width: i64,
    gap: i64,
    max_gap: i64,
    pad_gap: i64,
    pub(super) clearance: i64,
}

impl<'a> Pair<'a> {
    fn read(data: &'a Value, p: &'a Value, allowed: Option<&BTreeSet<String>>) -> Option<Self> {
        Self::read_section(data, p, allowed, None)
    }

    pub(super) fn read_section(
        data: &'a Value,
        p: &'a Value,
        allowed: Option<&BTreeSet<String>>,
        section: Option<&BTreeSet<&str>>,
    ) -> Option<Self> {
        let nets = [p["positive"].as_str()?, p["negative"].as_str()?];
        if nets[0] == nets[1]
            || nets.iter().any(|&n| {
                n.is_empty()
                    || engineering::is_power_or_ground(data, n)
                    || allowed.is_some_and(|set| !set.contains(n))
            })
        {
            return None;
        }
        let mut pads = [vec![], vec![]];
        let mut widths = [BTreeSet::new(), BTreeSet::new()];
        let mut layers = BTreeSet::new();
        let mut remove = BTreeSet::new();
        for o in rows(&data["objects"]) {
            if section.is_some_and(|s| !o["id"].as_str().is_some_and(|id| s.contains(id))) {
                continue;
            }
            let Some(i) = nets.iter().position(|&n| o["net"] == n) else {
                continue;
            };
            match o["type"].as_str()? {
                "pad" => pads[i].push(o),
                "track" if engineering::replaceable_copper(o) => {
                    widths[i].insert(coord(&o["width"])?);
                    layers.insert(geometry::layer_name(o["layer"].as_str()?));
                    remove.insert(o["id"].as_str()?);
                }
                "zone" if engineering::is_teardrop(o) => {}
                "zone" | "track" | "via" => return None,
                _ => {}
            }
        }
        if layers.len() > 1
            || widths.iter().any(|w| w.len() > 1)
            || remove.len() > 256
            || rows(&data["objects"])
                .any(|o| o["parent"].as_str().is_some_and(|id| remove.contains(id)))
        {
            return None;
        }
        let [a, b] = pads;
        let pads: [[&Value; 2]; 2] = [a.try_into().ok()?, b.try_into().ok()?];
        let face = stackup::names(data).into_iter().find(|l| {
            (layers.is_empty() || layers.contains(l.as_str()))
                && pads.iter().flatten().all(|pad| routing::on_layer(pad, l))
                && nets
                    .iter()
                    .all(|n| engineering::automatic_layer(data, n, l))
        })?;
        let r = &data["rules"];
        let [width, other] = [0, 1].map(|i| {
            widths[i]
                .first()
                .copied()
                .unwrap_or_else(|| routing::default_width(r, nets[i], &face, 200_000))
        });
        if width <= 0 || width != other {
            return None;
        }
        let limit = |kind| engineering::pair_clearance(r, nets[0], "track", nets[1], kind, &face);
        let gap = limit("track").max(p["min_gap"].as_i64().unwrap_or(0));
        let max_gap = p["max_gap"].as_i64().unwrap_or(gap.max(width));
        let clearance = nets.map(|n| engineering::layer_rule(r, n, &face, "clearance"));
        (max_gap >= gap).then(|| Self {
            face: face.clone(),
            width,
            nets,
            pads,
            remove,
            gap,
            max_gap,
            pad_gap: limit("pad") + (width + 1) / 2,
            clearance: clearance[0].max(clearance[1]),
        })
    }

    fn segments(&self, side: usize, path: &[Point]) -> Vec<Value> {
        let net = self.nets[side];
        path.windows(2)
            .map(|ab| {
                let [x, y] = ab[0];
                let [x2, y2] = ab[1];
                let seed = format!(
                    "coupled/{net}/{}/{}/{x}/{y}/{x2}/{y2}",
                    self.face, self.width
                );
                let id = Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.as_bytes()).to_string();
                json!({"type":"track","id":id,"layer":self.face,"width":self.width,"net":net,
                "x":x,"y":y,"x2":x2,"y2":y2})
            })
            .collect()
    }

    pub(super) fn candidates(&self) -> impl Iterator<Item = Paths> {
        options(self).into_iter().map(|route| route.paths)
    }

    pub(super) fn legal(
        &self,
        paths: &Paths,
        clear: &impl Fn(&[Value]) -> bool,
    ) -> Option<Vec<Value>> {
        let mut first = self.segments(0, &paths[0]);
        let second = self.segments(1, &paths[1]);
        if !clear(&first) || !clear(&second) {
            return None;
        }
        // route_check checks proposed copper against its scene only. The
        // two proposed traces must also clear one another at every corner.
        let peer = json!({"objects":first});
        if !geometry::route_check(&peer, &HashSet::new(), self.gap)(&second) {
            return None;
        }
        first.extend(second);
        // A second run on an adopted design can reproduce part of the
        // previous path. Even removed IDs stay reserved within a trial.
        for track in &mut first {
            let mut seed = track["id"].as_str()?.to_owned();
            while self.remove.contains(seed.as_str()) {
                seed = Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.as_bytes()).to_string();
            }
            track["id"] = json!(seed);
        }
        Some(first)
    }
}

#[derive(Clone, Copy)]
struct End {
    pads: [Land; 2],
    dir: i64,
}
impl End {
    fn positions(self, pitch: i64) -> BTreeSet<i64> {
        let [a, b] = self.pads;
        let mut sites = BTreeSet::from([(a.at[0] + b.at[0] - pitch) / 2]);
        for (pad, offset) in [(a, 0), (b, pitch)] {
            let mid = pad.at[0] - offset;
            sites.extend([mid, mid - pad.inset[0], mid + pad.inset[0]]);
        }
        sites
    }

    fn launch(self, i: usize, lane: i64, gap: i64, inset: bool) -> Path {
        let pad = self.pads[i];
        let mate = self.pads[1 - i];
        let [mut x, mut y] = pad.at;
        let side = if i == 0 { 1 } else { -1 };
        let dir = self.dir;
        if inset {
            x = lane.clamp(x - pad.inset[0], x + pad.inset[0]);
            let aim = mate.at[1] - y;
            y += if aim == 0 {
                dir * pad.inset[1]
            } else {
                aim.clamp(-pad.inset[1], pad.inset[1])
            };
        }
        let mut path = vec![[x, y]];
        if lane == x {
            return path;
        }
        // The supporting line of a 45° escape must clear the neighboring
        // pad's corner by its radius in the normal direction. Delay inward
        // convergence, or use a transverse lead at a staggered terminal.
        let away = side * (x - mate.at[0]) + mate.half[0];
        let ahead = dir * (mate.at[1] - y);
        let reach = (gap as f64 * std::f64::consts::SQRT_2).ceil() as i64;
        if (lane - x).signum() == side && side * (lane - mate.at[0]) + mate.half[0] > -gap {
            let delay = (ahead + mate.half[1] + reach + away).max(0);
            if delay > 0 {
                y += dir * delay;
                path.push([x, y]);
            }
        } else if (lane - x).signum() != side && ahead > 0 {
            let lead = (away + mate.half[1] + reach - ahead).max(0);
            if lead > 0 && lead < (lane - x).abs() {
                x -= side * lead;
                path.push([x, y]);
            }
        }
        path.push([lane, y + dir * (lane - x).abs()]);
        path
    }
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct OptionRoute {
    missing: i64,
    skew: i64,
    bends: usize,
    inset: bool,
    paths: Paths,
}

struct Corridor {
    from: End,
    to: End,
    pitch: i64,
    horizontal: bool,
    left: usize,
}
impl Corridor {
    fn new(pair: &Pair<'_>, pitch: i64, horizontal: bool) -> Option<Self> {
        let sorted = |pads: [&Value; 2]| {
            let mut lands = [
                Land::read(pads[0], horizontal, pair.width)?,
                Land::read(pads[1], horizontal, pair.width)?,
            ];
            lands.sort_by_key(|p| p.at[1]);
            Some(lands)
        };
        let mut legs = [sorted(pair.pads[0])?, sorted(pair.pads[1])?];
        let left =
            usize::from(legs[0][0].at[0] + legs[0][1].at[0] > legs[1][0].at[0] + legs[1][1].at[0]);
        legs.swap(0, left);
        if (0..2).any(|i| legs[0][i].at[0] > legs[1][i].at[0]) {
            return None;
        }
        let [a, b] = legs;
        if a[0].at[1].max(b[0].at[1]) >= a[1].at[1].min(b[1].at[1]) {
            return None;
        }
        Some(Self {
            from: End {
                pads: [a[0], b[0]],
                dir: 1,
            },
            to: End {
                pads: [a[1], b[1]],
                dir: -1,
            },
            pitch,
            horizontal,
            left,
        })
    }

    fn route(
        &self,
        pair: &Pair<'_>,
        start: i64,
        finish: i64,
        inset: bool,
        bias: i64,
    ) -> Option<OptionRoute> {
        let p = self.pitch;
        let make = |end: End, x: i64| {
            [0, 1].map(|i| end.launch(i, x + if i == 0 { 0 } else { p }, pair.pad_gap, inset))
        };
        let mut paths = make(self.from, start);
        let ends = make(self.to, finish);
        let low = paths.iter().map(|leg| leg.last().unwrap()[1]).max()?;
        let high = ends.iter().map(|leg| leg.last().unwrap()[1]).min()?;
        let mut overlap = (high - low) as f64;
        let shift = finish - start;
        if shift != 0 {
            // Keep a constant perpendicular pitch through a diagonal jog.
            // Round to the nearest legal nanometre in the diagonal frame.
            let diagonal = std::f64::consts::SQRT_2;
            let floor = ((pair.width + pair.gap) as f64 * diagonal).ceil() as i64;
            let ceil = ((pair.width + pair.max_gap) as f64 * diagonal).floor() as i64;
            if floor > ceil {
                return None;
            }
            let lead = ((p as f64 * diagonal).round() as i64).clamp(floor, ceil) - p;
            let room = high - low - lead - shift.abs();
            if room < 2 * pair.width || shift.abs() < pair.width {
                return None;
            }
            let y = low + room * bias / 4;
            for (i, leg) in paths.iter_mut().enumerate() {
                let knee = y + if (shift < 0) == (i == 1) { lead } else { 0 };
                let x = leg.last()?[0];
                leg.extend([[x, knee], [x + shift, knee + shift.abs()]]);
            }
            overlap += -(lead + shift.abs()) as f64
                + (diagonal * shift.abs() as f64 - (p - lead).abs() as f64 / diagonal).max(0.);
        }
        if overlap < pair.width as f64 {
            return None;
        }
        for (path, end) in paths.iter_mut().zip(ends) {
            path.extend(end.into_iter().rev());
            for pt in path {
                *pt = orient(*pt, self.horizontal);
            }
        }
        paths.swap(0, self.left);
        let [a, b] = paths.each_ref().map(|path| {
            path.windows(2)
                .map(|ab| ((ab[1][0] - ab[0][0]) as f64).hypot((ab[1][1] - ab[0][1]) as f64))
                .sum::<f64>()
        });
        Some(OptionRoute {
            missing: (a + b - 2. * overlap).round() as i64,
            skew: (a - b).abs().round() as i64,
            bends: paths[0].len() + paths[1].len() - 4,
            inset,
            paths,
        })
    }
}

fn options(pair: &Pair<'_>) -> BTreeSet<OptionRoute> {
    let mut out = BTreeSet::new();
    let mut pitches = BTreeSet::from([pair.gap, (pair.gap + pair.max_gap) / 2, pair.max_gap]);
    // Respect an already usable land pitch even if it lies between samples.
    for a in pair.pads[0] {
        for b in pair.pads[1] {
            for axis in ["x", "y"] {
                let gap = (a[axis].as_i64().unwrap_or(0) - b[axis].as_i64().unwrap_or(0)).abs()
                    - pair.width;
                if (pair.gap..=pair.max_gap).contains(&gap) {
                    pitches.insert(gap);
                }
            }
        }
    }
    for pitch in pitches.into_iter().map(|g| g + pair.width) {
        for horizontal in [false, true] {
            let Some(channel) = Corridor::new(pair, pitch, horizontal) else {
                continue;
            };
            let sources = channel.from.positions(pitch);
            let sinks = channel.to.positions(pitch);
            for inset in [false, true] {
                for &x in sources.union(&sinks) {
                    if let Some(trial) = channel.route(pair, x, x, inset, 2) {
                        out.insert(trial);
                    }
                }
                for &x in &sources {
                    for &z in &sinks {
                        if x == z {
                            continue;
                        }
                        for bias in [2, 1, 3] {
                            if let Some(trial) = channel.route(pair, x, z, inset, bias) {
                                out.insert(trial);
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    if limit == 0 || pairs.is_empty() {
        return vec![];
    }
    let mut batches = vec![];

    for p in pairs {
        let Some(pair) = Pair::read(data, p, allowed) else {
            continue;
        };
        let omit = pair.remove.iter().map(|&s| s.to_owned()).collect();
        let scene = engineering::detours::scene(data, pair.nets, &pair.face);
        let clear = engineering::detours::check(&scene, &omit, pair.clearance);
        let mut found = vec![];
        let mut seen = BTreeSet::new();
        // Reserve a center-to-center alternative when possible. Several
        // slightly different legal pitches may otherwise spend every
        // trial on essentially the same offset landing.
        let mut centered = false;
        let budget = limit.min(4);
        for trial in options(&pair) {
            if found.len() == budget && trial.inset {
                continue;
            }
            if seen.len() == 512 {
                break;
            }
            if !seen.insert(trial.paths.clone()) {
                continue;
            }
            let Some(add) = pair.legal(&trial.paths, &clear) else {
                continue;
            };
            centered |= !trial.inset;
            if found.len() == budget {
                found.pop();
            }
            let name = format!(
                "差分协同重布 · {} · {}",
                p["name"].as_str().unwrap_or(""),
                found.len() + 1
            );
            found.push(json!({"name":name,"updates":[],"remove_ids":pair.remove,"add":add}));
            if found.len() == budget && (centered || budget == 1) {
                break;
            }
        }
        if found.is_empty() {
            // Existing paired candidates include inset landings and angled
            // approaches. Only try the costlier multi-lane search when none fit.
            let pads = engineering::detours::auto_order(pair.pads);
            if let Some(paths) =
                engineering::detours::paths(&scene, pads, &pair.face, pair.width, pair.gap, &omit)
                && let Some(add) = pair.legal(&paths, &clear)
            {
                let name = format!("差分协同重布 · {} · 1", p["name"].as_str().unwrap_or(""));
                found.push(json!({"name":name,"updates":[],"remove_ids":pair.remove,"add":add}));
            }
        }
        if !found.is_empty() {
            batches.push(found.into_iter());
            if batches.len() == limit {
                break;
            }
        }
    }
    // Let every pair try its strongest proposal before filling the remaining
    // budget with alternate gaps, bends or landings on the same net.
    let mut result = vec![];
    for _ in 0..4 {
        for batch in &mut batches {
            if let Some(patch) = batch.next() {
                result.push(patch);
                if result.len() == limit {
                    return result;
                }
            }
        }
    }
    result
}

// The first pass establishes a corridor and places the series components.
// Now the actual moved lands may admit a better pair of escape paths. Try
// again with the other edits already in place, retaining the initial trial
// as a fallback. Only replace complete pairs already taken up by the draft.
pub(super) fn after_placement(data: &Value, pair: &Value, draft: &Value) -> Option<Value> {
    let member = |o: &Value| o["net"] == pair["positive"] || o["net"] == pair["negative"];
    let removed = draft["remove_ids"].as_array()?;
    let patches = draft["add"].as_array()?;
    if draft["updates"].as_array()?.is_empty() {
        return None;
    }
    let mut board = json!({"rules":data["rules"],"layers":data["layers"],
        "edge_paths_nm":data["edge_paths_nm"], "objects":[]});
    let objects = board["objects"].as_array_mut()?;
    for o in rows(&data["objects"]) {
        if member(o) && o["type"] == "track" && !removed.contains(&o["id"]) {
            return None;
        }
        if (o["type"] != "zone" || member(o)) && (member(o) || !removed.contains(&o["id"])) {
            objects.push(o.clone());
        }
    }
    objects.extend(patches.iter().filter(|o| !member(o)).cloned());
    geometry::edit(
        "pcb",
        &mut board,
        "object.update_many",
        &json!({"updates":draft["updates"]}),
    )
    .ok()?;
    let route = proposals(&board, std::slice::from_ref(pair), None, 1).pop()?;
    let mut refined = draft.clone();
    let lines = refined["add"].as_array_mut()?;
    lines.retain(|o| !member(o));
    lines.extend(rows(&route["add"]).cloned());
    refined["name"] = json!(format!("{} · 二次扇出", draft["name"].as_str()?));
    Some(refined)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_board(horizontal: bool, offset: i64) -> (Value, Vec<Value>) {
        let mut objects =
            vec![json!({"id":"board","type":"outline","w":32_000_000,"h":27_000_000})];
        for (i, net) in ["first", "second"].into_iter().enumerate() {
            let x = if i == 0 { 195_000 } else { -195_000 };
            for (y, dx) in [(-5_500_000, 0), (5_500_000, offset)] {
                let [x, y] = orient([x + dx, y], horizontal);
                objects.push(json!({"id":format!("{net}-{x}-{y}"),"type":"pad","layer":"B.Cu","net":net,"shape":"rect","mount":"smd","x":x,"y":y,"w":230_000,"h":230_000}));
            }
        }
        (
            json!({"rules":{"preferred_track_width":180_000,"clearance":100_000},"objects":objects}),
            vec![
                json!({"name":"bus","positive":"first","negative":"second","min_gap":140_000,"max_gap":230_000}),
            ],
        )
    }

    fn check_connected(data: &Value, patch: &Value) {
        let mut copy = data.clone();
        copy["objects"]
            .as_array_mut()
            .unwrap()
            .extend(rows(&patch["add"]).cloned());
        let report = crate::design::connectivity::inspect(&copy);
        assert_eq!(report["fully_connected"], true, "{report}");
        for track in rows(&patch["add"]) {
            assert_eq!(track["width"], 180_000);
            assert_eq!(track["layer"], "B.Cu");
            let dx = track["x"]
                .as_i64()
                .unwrap()
                .abs_diff(track["x2"].as_i64().unwrap());
            let dy = track["y"]
                .as_i64()
                .unwrap()
                .abs_diff(track["y2"].as_i64().unwrap());
            assert!(dx == 0 || dy == 0 || dx == dy);
        }
    }

    #[test]
    fn staggered_obstacles_force_a_shared_detour_before_trial() {
        let (mut data, pairs) = test_board(true, 0);
        let objects = data["objects"].as_array_mut().unwrap();
        // Both ends are unordered in the editor's object collection.
        objects.swap(3, 4);
        for (id, x, y) in [
            ("left", -2_500_000, 6_000_000),
            ("right", 2_500_000, -6_000_000),
        ] {
            objects.push(
                json!({"id":id,"type":"pad","net":id,"layer":"B.Cu","x":x,"y":y,
            "w":700_000,"h":13_000_000,"shape":"rect"}),
            );
        }
        let patches = proposals(&data, &pairs, None, 1);
        assert_eq!(patches.len(), 1);
        check_connected(&data, &patches[0]);
        assert_eq!(proposals(&data, &pairs, None, 1), patches);
        assert!(patches[0]["remove_ids"].as_array().unwrap().is_empty());
        assert!(rows(&patches[0]["add"]).any(|o| o["y"].as_i64().unwrap() > 500_000));
        assert!(rows(&patches[0]["add"]).any(|o| o["y"].as_i64().unwrap() < -500_000));
    }

    #[test]
    fn aligned_pair_routes_at_actual_pitch_with_either_orientation() {
        for horizontal in [true, false] {
            let (data, pairs) = test_board(horizontal, 0);
            let candidates = proposals(&data, &pairs, None, 2);
            let first = &candidates[0];
            assert_eq!(rows(&first["add"]).count(), 2);
            check_connected(&data, first);
            for trace in rows(&first["add"]) {
                let expected = if trace["net"] == "first" {
                    195_000
                } else {
                    -195_000
                };
                assert_eq!(trace[if horizontal { "y" } else { "x" }], expected);
            }
            assert_eq!(candidates, proposals(&data, &pairs, None, 2));
        }
    }

    #[test]
    fn jog_is_balanced_and_can_move_around_a_blocked_corner() {
        for offset in [-2_800_000, 2_800_000] {
            let (mut data, pairs) = test_board(false, offset);
            data["objects"].as_array_mut().unwrap().push(json!({"id":"block","type":"keepout","x":offset/2,"y":0,"w":500_000,"h":500_000,"layer":"B.Cu"}));
            let proposals = proposals(&data, &pairs, None, 1);
            let draft = &proposals[0];
            check_connected(&data, draft);
            let copper = json!({"objects":draft["add"]});
            let lengths = engineering::track_lengths(&copper);
            assert!((lengths["first"] - lengths["second"]).abs() <= 1.);
            let diagonals: Vec<_> = rows(&draft["add"])
                .filter(|o| o["x"] != o["x2"] && o["y"] != o["y2"])
                .collect();
            assert_eq!(diagonals.len(), 2);
            let dx = diagonals[0]["x"].as_f64().unwrap() - diagonals[1]["x"].as_f64().unwrap();
            let dy = diagonals[0]["y"].as_f64().unwrap() - diagonals[1]["y"].as_f64().unwrap();
            let pitch = (dx - dy * offset.signum() as f64).abs() / std::f64::consts::SQRT_2;
            assert!((320_000.0..=410_000.0).contains(&pitch));
        }
    }

    #[test]
    fn staggered_rectangular_pads_keep_the_end_caps_on_copper() {
        let (mut data, pairs) = test_board(false, 0);
        for (i, x, y, w, h) in [
            (1, 600_000, -4_000_000, 850_000, 750_000),
            (3, -600_000, -4_000_000, 850_000, 750_000),
            (2, -1_080_000, 5_100_000, 1_400_000, 800_000),
            (4, -1_080_000, 3_900_000, 1_400_000, 800_000),
        ] {
            let pad = &mut data["objects"][i];
            pad["x"] = json!(x);
            pad["y"] = json!(y);
            pad["w"] = json!(w);
            pad["h"] = json!(h);
        }
        let choices = proposals(&data, &pairs, None, 4);
        let mut centered = false;
        let mut offset = false;
        for patch in choices {
            check_connected(&data, &patch);
            let mut all_center = true;
            for pad in rows(&data["objects"]).filter(|o| o["type"] == "pad") {
                let land = Land::read(pad, false, 180_000).unwrap();
                let lines: Vec<_> = rows(&patch["add"])
                    .filter(|o| o["net"] == pad["net"])
                    .collect();
                let end = if land.at[1] < 0 {
                    ["x", "y"].map(|k| lines[0][k].as_i64().unwrap())
                } else {
                    ["x2", "y2"].map(|k| lines.last().unwrap()[k].as_i64().unwrap())
                };
                assert!((0..2).all(|i| (end[i] - land.at[i]).abs() + 90_000 <= land.half[i]));
                all_center &= end == land.at;
            }
            centered |= all_center;
            offset |= !all_center;
        }
        assert!(centered && offset, "center {centered} offset {offset}");
    }

    #[test]
    fn no_partial_edits_to_scoped_locked_or_mixed_pairs() {
        let (mut data, pairs) = test_board(true, 0);
        assert!(proposals(&data, &pairs, Some(&BTreeSet::from(["first".into()])), 2).is_empty());
        assert!(proposals(&data, &pairs, None, 0).is_empty());
        let patch = proposals(&data, &pairs, None, 1).remove(0);
        let mut lines = patch["add"].as_array().unwrap().clone();
        lines[0]["locked"] = json!(true);
        data["objects"].as_array_mut().unwrap().extend(lines);
        assert!(proposals(&data, &pairs, None, 2).is_empty());
        data["objects"][5]["locked"] = json!(false);
        data["objects"][5]["width"] = json!(220_000);
        assert!(proposals(&data, &pairs, None, 2).is_empty());
        data["objects"][5]["width"] = json!(180_000);
        for candidate in proposals(&data, &pairs, None, 2) {
            assert_eq!(rows(&candidate["remove_ids"]).count(), 2);
            assert!(
                rows(&candidate["add"])
                    .all(|line| !rows(&patch["add"]).any(|old| old["id"] == line["id"]))
            );
        }
    }
}
