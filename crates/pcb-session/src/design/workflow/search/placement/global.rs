//! Re-place components from the connectivity graph. All old member envelopes
//! are released together. Fixed pins, then newly placed pins, anchor a bounded
//! beam of partial layouts. Only a complete, rerouted board can win a trial.
mod escape;
use super::super::{Choices, Index, Plan, Proposal};
use super::{Point, Pose, Rect, Scene, distance, median, minus, plus};
use escape::Escape;
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

const MAX_REGION: usize = 12;
const BEAM: usize = 8;
const ALTERNATIVES: usize = 6;

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

type Group = Vec<usize>;

// Members share a signal, or an interface with a small number of nets.
// A high-fanout hub must not collapse unrelated functions into a single block.
fn partition(scene: &Scene<'_>, active: &BTreeSet<usize>, paired: &[Value]) -> Vec<Group> {
    let mut edges = BTreeMap::<_, BTreeSet<usize>>::new();
    let mut ports = BTreeMap::<_, BTreeSet<usize>>::new();
    let by_id: BTreeMap<_, _> = scene
        .parts
        .iter()
        .enumerate()
        .map(|(i, p)| (p.id, i))
        .collect();
    for &i in active {
        for &(net, _) in &scene.parts[i].pins {
            if scene.nets[net].len() > MAX_REGION * 2 {
                continue;
            }
            edges.entry(net).or_default().insert(i);
            for &(owner, _) in &scene.nets[net] {
                if let Some(&j) = by_id.get(owner)
                    && !active.contains(&j)
                    && scene.parts[j].pins.len() <= 2 * MAX_REGION
                {
                    ports.entry(j).or_default().insert(i);
                }
            }
        }
    }
    let pairs: Vec<BTreeSet<_>> = paired
        .iter()
        .map(|p| {
            rows(&p["updates"])
                .filter_map(|u| by_id.get(u["id"].as_str()?).copied())
                .filter(|i| active.contains(i))
                .collect()
        })
        .collect();
    let mut groups: BTreeMap<_, _> = active.iter().map(|&i| (i, vec![i])).collect();
    let mut roots: Vec<_> = (0..scene.parts.len()).collect();
    // Strong links first. Keep distinct modules on dense buses independently searchable.
    for cluster in pairs.iter().chain(edges.values()).chain(ports.values()) {
        if cluster.len() > MAX_REGION {
            continue;
        }
        let mut members = cluster.iter().copied();
        let Some(a) = members.next() else { continue };
        for b in members {
            let (u, v) = (roots[a], roots[b]);
            if u != v && groups[&u].len() + groups[&v].len() <= MAX_REGION {
                let more = groups.remove(&v).unwrap();
                for &i in &more {
                    roots[i] = u;
                }
                groups.get_mut(&u).unwrap().extend(more);
            }
        }
    }
    groups.into_values().filter(|g| g.len() >= 2).collect()
}

struct Area<'a, 'b> {
    scene: &'a Scene<'b>,
    members: BTreeMap<&'b str, usize>,
    nets: BTreeSet<&'b str>,
    focus: &'a BTreeSet<String>,
    board: Rect,
    targets: BTreeMap<usize, Point>,
    escape: BTreeMap<(usize, Point), Escape>,
}
impl<'a, 'b> Area<'a, 'b> {
    fn new(scene: &'a Scene<'b>, group: &Group, focus: &'a BTreeSet<String>) -> Self {
        let mut board = Rect::point([scene.outline[0].x, scene.outline[0].y]);
        for v in &scene.outline {
            board.include([v.x, v.y]);
        }
        let mut area = Self {
            scene,
            members: group.iter().map(|&i| (scene.parts[i].id, i)).collect(),
            nets: group
                .iter()
                .flat_map(|&i| scene.parts[i].pins.iter().map(|p| p.0))
                .collect(),
            focus,
            board,
            escape: BTreeMap::new(),
            targets: group.iter().map(|&i| (i, scene.parts[i].center)).collect(),
        };
        // Relax all centers against fixed terminals simultaneously. This gives
        // interior parts a destination even before a beam reaches their pins.
        for _ in 0..(group.len() * 3) {
            let mut next = area.targets.clone();
            for &i in group {
                let mut votes = vec![area.targets[&i]];
                let part = &scene.parts[i];
                for &(net, _) in &part.pins {
                    let ends: Vec<_> = scene.nets[net]
                        .iter()
                        .filter(|(id, _)| *id != part.id)
                        .map(|(id, pos)| area.members.get(id).map_or(*pos, |j| area.targets[j]))
                        .collect();
                    if !ends.is_empty() {
                        votes.push(median(&ends));
                    }
                }
                next.insert(
                    i,
                    std::array::from_fn(|k| {
                        votes.iter().map(|p| p[k]).sum::<i64>()
                            / i64::try_from(votes.len()).unwrap()
                    }),
                );
            }
            area.targets = next;
        }
        // Prioritize congested external pads. Limit field storage and route
        // estimation independently of the number of components on the board.
        for &i in group {
            let p = &scene.parts[i];
            for &(net, _) in &p.pins {
                for &(owner, xy) in &scene.nets[net] {
                    if !area.members.contains_key(owner)
                        && area.escape.len() < 8
                        && (focus.contains(net)
                            || scene.blocks.iter().any(|b| b.via_net == Some(net)))
                    {
                        let field = Escape::build(&area, xy, p.face, net);
                        area.escape.insert((i, xy), field);
                    }
                }
            }
        }
        area
    }
    fn pin(&self, placed: &[Pose], id: &str, pos: Point) -> Option<Point> {
        let Some(&i) = self.members.get(id) else {
            return Some(pos);
        };
        let pose = placed.iter().find(|p| p.i == i)?;
        Some(pose.transform(&self.scene.parts[i], pos))
    }

    fn order(&self, reverse: bool) -> Group {
        let mut left: BTreeSet<_> = self.members.values().copied().collect();
        let mut order = vec![];
        while !left.is_empty() {
            let score = |&i: &usize| {
                let p = &self.scene.parts[i];
                let anchored = p
                    .pins
                    .iter()
                    .filter(|(n, _)| {
                        self.scene.nets[n]
                            .iter()
                            .any(|(id, _)| self.members.get(id).is_none_or(|j| !left.contains(j)))
                    })
                    .count();
                (
                    anchored,
                    p.pins.len(),
                    if reverse { i } else { usize::MAX - i },
                )
            };
            let i = *left.iter().max_by_key(|&i| score(i)).unwrap();
            left.remove(&i);
            order.push(i);
        }
        order
    }

    fn sites(&self, base: Pose, guess: Point, ends: &[(Point, Point, i64)]) -> BTreeSet<Point> {
        let s = self.scene;
        let snap = |a: Point| a.map(|v| (v + v.signum() * s.grid / 2) / s.grid * s.grid);
        let part = &s.parts[base.i];
        let offsets = base.bounds(part);
        let dim = minus(offsets.hi, offsets.lo);
        let mut sites = BTreeSet::from([
            part.center,
            guess,
            [part.center[0], guess[1]],
            [guess[0], part.center[1]],
        ]);
        // Whole-board restarts let entire modules leave a crowded corner.
        // Empty locations are sampled even with no fixed terminal nearby.
        for x in 1..=7 {
            for y in 1..=7 {
                sites.insert(snap([
                    self.board.lo[0] + x * (self.board.hi[0] - self.board.lo[0]) / 8,
                    self.board.lo[1] + y * (self.board.hi[1] - self.board.lo[1]) / 8,
                ]));
            }
        }
        let goals: Vec<_> = ends
            .iter()
            .map(|&(pin, xy, _)| minus(xy, base.transform(part, pin)))
            .collect();
        let mut seeds = vec![guess];
        if !goals.is_empty() {
            seeds.push(median(&goals));
        }
        for &goal in goals.iter().take(8) {
            seeds.push(goal);
            // Sweep both sides of a terminal in two dimensions. This
            // reaches the open strip beyond a row of closely spaced pads.
            let pitch = (dim[0].max(dim[1]) / 2 + s.gap).max(s.grid);
            let steps = if ends.len() <= 2 { 6 } else { 3 };
            for x in -steps..=steps {
                for y in -steps..=steps {
                    sites.insert(snap(plus(goal, [x * pitch / 2, y * pitch / 2])));
                }
            }
            sites.extend([
                snap(goal),
                [part.center[0], goal[1]],
                [goal[0], part.center[1]],
                [guess[0], goal[1]],
                [goal[0], guess[1]],
            ]);
        }
        for center in seeds {
            for axis in 0..2 {
                let pitch = dim[axis] / 2 + s.gap;
                for d in [
                    pitch,
                    pitch + 2 * s.grid,
                    pitch + 4 * s.grid,
                    2 * pitch,
                    3 * pitch,
                ] {
                    for sign in [-1, 1] {
                        let mut pos = center;
                        pos[axis] += d * sign;
                        sites.insert(snap(pos));
                        // Preserve exact alignment with off-grid terminals.
                        pos[axis] = snap(pos)[axis];
                        sites.insert(pos);
                    }
                }
            }
        }
        sites
    }

    fn options(&self, i: usize, placed: &[Pose]) -> Vec<(i64, Pose)> {
        let s = self.scene;
        let part = &s.parts[i];
        let mut out = vec![];
        let mut ends = vec![];
        for &(net, pin) in &part.pins {
            for &(id, other) in &s.nets[net] {
                if id == part.id {
                    continue;
                }
                let (xy, weight) = self.pin(placed, id, other).map_or_else(
                    || (self.targets[&self.members[id]], 1),
                    |xy| (xy, if self.focus.contains(net) { 3 } else { 1 }),
                );
                ends.push((pin, xy, weight));
            }
        }
        let snap = |a: Point| a.map(|v| (v + v.signum() * s.grid / 2) / s.grid * s.grid);
        let guess = snap(self.targets[&i]);
        let occupied: Vec<_> = placed
            .iter()
            .filter(|p| s.parts[p.i].face == part.face)
            .map(|p| p.bounds(&s.parts[p.i]))
            .collect();
        for turns in 0..part.orientations {
            let base = Pose {
                i,
                at: [0, 0],
                turns,
            };
            let offsets = base.bounds(part);
            let sites = self.sites(base, guess, &ends);
            for at in sites {
                let pose = Pose { i, at, turns };
                let rect = offsets.shift(at);
                let halo = rect.grow(s.gap);
                if occupied.iter().any(|r| halo.intersects(*r))
                    || !rect.grow(s.edge).inside(&s.outline)
                    || s.blocks.iter().any(|b| {
                        (b.face.is_empty() || b.face == part.face)
                            && halo.intersects(b.rect)
                            && !self.members.contains_key(b.owner)
                            && b.via_net.is_none_or(|n| !self.nets.contains(n))
                    })
                {
                    continue;
                }
                let mut cost =
                    distance(minus(at, part.center)) / 100 + distance(minus(at, guess)) / 6;
                for &(pin, other, weight) in &ends {
                    let d = minus(pose.transform(part, pin), other);
                    let extra = self
                        .escape
                        .get(&(i, other))
                        .map_or(0, |f| f.excess(plus(d, other)));
                    cost += weight * (distance(d) + extra);
                    if d[0] != 0 && d[1] != 0 && d[0].abs() != d[1].abs() {
                        cost += s.grid;
                    }
                }
                // Existing foreign copper occupies escape capacity. Ignore
                // copper that will be ripped up before any new routes are made.
                cost += s
                    .tracks
                    .iter()
                    .filter(|t| {
                        t.face == part.face && halo.intersects(t.rect) && !self.nets.contains(t.net)
                    })
                    .map(|_| 1_i64)
                    .sum::<i64>()
                    * s.grid
                    * 3;
                out.push((cost, pose));
            }
        }
        out.sort_unstable();
        // Avoid filling the beam with successive grid ticks of one orientation.
        let mut unique = Vec::<(i64, Pose)>::new();
        for row in out {
            if unique.iter().any(|(_, p)| {
                p.turns == row.1.turns && distance(minus(p.at, row.1.at)) < s.grid * 2
            }) {
                continue;
            }
            unique.push(row);
            if unique.len() == BEAM {
                break;
            }
        }
        unique
    }

    fn layouts(&self) -> Vec<Vec<Value>> {
        let mut complete = BTreeSet::new();
        for reverse in [false, true] {
            let mut beam = vec![(0, Vec::new())];
            for i in self.order(reverse) {
                let mut next = vec![];
                for (sum, placed) in beam {
                    for (cost, pose) in self.options(i, &placed) {
                        let mut poses = placed.clone();
                        poses.push(pose);
                        next.push((sum + cost, poses));
                    }
                }
                next.sort_unstable();
                next.truncate(BEAM);
                beam = next;
            }
            for (cost, mut poses) in beam {
                poses.sort_unstable();
                complete.insert((cost, poses));
            }
        }
        let mut seen = BTreeSet::new();
        complete
            .into_iter()
            .filter_map(|(_, poses)| {
                if !seen.insert(poses.clone()) {
                    return None;
                }
                let updates: Vec<_> = poses
                    .iter()
                    .filter_map(|pose| pose.update(&self.scene.parts[pose.i]))
                    .collect();
                (updates.len() >= self.members.len().min(2)).then_some(updates)
            })
            .take(ALTERNATIVES)
            .collect()
    }
}

fn alternatives(
    scene: &Scene<'_>,
    data: &Value,
    index: &Index,
    paired: &[Value],
    joint: &Group,
    plain: &Group,
    n: usize,
) -> (Value, Choices) {
    let group: Group = joint.iter().chain(plain).copied().collect();
    let mut anchors = BTreeSet::new();
    let mut signals = BTreeSet::new();
    let members: BTreeSet<_> = group.iter().map(|&i| scene.parts[i].name).collect();
    let bridges: BTreeSet<_> = joint.iter().map(|&i| scene.parts[i].id).collect();
    let combos: Vec<_> = paired
        .iter()
        .filter(|p| {
            !bridges.is_empty()
                && rows(&p["updates"])
                    .filter_map(|u| u["id"].as_str())
                    .collect::<BTreeSet<_>>()
                    == bridges
        })
        .collect();
    for &i in &group {
        for &(net, _) in &scene.parts[i].pins {
            signals.insert(net);
            for &(id, _) in &scene.nets[net] {
                if let Some(p) = scene.parts.iter().find(|p| p.id == id)
                    && !members.contains(p.name)
                    && !p.name.is_empty()
                {
                    anchors.insert(p.name);
                }
            }
        }
    }
    let area = Area::new(scene, plain, &index.focus);
    let sites = area.layouts();
    let mut batch = vec![];
    // Reserve alternative locations as well as different pair approaches.
    // The paired tracks are installed before ordinary signals route.
    for turn in 0..ALTERNATIVES {
        // Preserve an intact differential channel as a control. Reopening
        // an optimized board must not force a worse pair placement.
        let linked = !combos.is_empty() && turn % 3 != 2;
        let slot = if combos.is_empty() { turn } else { turn / 3 };
        let Some(updates) = sites.get(slot) else {
            break;
        };
        let Some(nets) = index.incident(data, updates) else {
            continue;
        };
        let paired = linked.then(|| combos[turn % 3 % combos.len()].clone());

        let name = format!(
            "功能区 {n} 重排 · {} 件 · {}",
            updates.len() + if linked { bridges.len() } else { 0 },
            turn + 1
        );
        batch.push((
            "功能区重排",
            Proposal::Rebuild(Plan {
                name,
                nets,
                updates: updates.clone(),
                variant: 0,
                grid: false,
                fresh_vias: true,
                paired,
            }),
        ));
    }
    let refs: BTreeSet<_> = joint.iter().map(|&i| scene.parts[i].name).collect();
    let report = json!({"members":members,"anchors":anchors,"nets":signals,
            "paired":refs,"alternatives":batch.len()});
    (report, batch)
}

pub(in crate::design::workflow::search) fn regions(
    data: &Value,
    movable: &BTreeSet<String>,
    index: &Index,
    paired: &[Value],
) -> (Vec<Value>, Choices) {
    let mut descriptions = vec![];
    let mut choices = vec![];
    if movable.len() < 2 {
        return (descriptions, choices);
    }
    let Some(scene) = Scene::read(data) else {
        return (descriptions, choices);
    };
    let paired_ids: BTreeSet<_> = paired
        .iter()
        .flat_map(|p| rows(&p["updates"]))
        .filter_map(|u| u["id"].as_str())
        .collect();
    let ordinary: BTreeSet<_> = index
        .ranked
        .iter()
        .filter(|n| !index.pairs.contains(*n))
        .map(String::as_str)
        .collect();
    let active = scene
        .parts
        .iter()
        .enumerate()
        .filter_map(|(i, p)| {
            (p.movable
                && movable.contains(p.name)
                && (paired_ids.contains(p.id)
                    || p.pins.iter().all(|(net, _)| ordinary.contains(net))))
            .then_some(i)
        })
        .collect();
    let mut groups = partition(&scene, &active, paired);
    groups.sort_by_cached_key(|g| {
        Reverse(
            g.iter()
                .map(|&i| scene.opportunity(i, &index.focus))
                .sum::<i64>(),
        )
    });
    let mut batches = vec![];
    for group in groups.into_iter().take(6) {
        let (joint, plain): (Group, Group) = group
            .iter()
            .copied()
            .partition(|&i| paired_ids.contains(scene.parts[i].id));
        if plain.is_empty() {
            continue;
        }
        let (report, batch) = alternatives(
            &scene,
            data,
            index,
            paired,
            &joint,
            &plain,
            descriptions.len() + 1,
        );
        descriptions.push(report);
        batches.push(batch);
    }
    // Interleave regions so one large block cannot use the entire trial budget.
    for _ in 0..ALTERNATIVES {
        for batch in &mut batches {
            if !batch.is_empty() {
                choices.push(batch.remove(0));
            }
        }
    }
    (descriptions, choices)
}
