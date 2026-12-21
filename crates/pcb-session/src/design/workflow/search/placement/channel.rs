//! Free a differential escape by relocating a crossing net's supply tap.
//! Move the land along the existing trunk, or take one perpendicular branch
//! to it. Neither option removes, splits or narrows any old supply copper.
use super::super::{Index, Plan, Task, evaluate};
use super::{Part, Point, Pose, Rect, STEP, Scene, distance, minus, plus, position, trial};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Ord, PartialOrd, Eq, PartialEq, Clone, Copy)]
enum Kind {
    KeepPitch,
    Straight,
    Branch,
    Slide,
}

struct Tap<'a> {
    net: &'a str,
    pin: Point,
    rail: &'a str,
    land: Point,
    trunk: &'a Value,
    width: i64,
    axis: usize,
    start: Point,
    end: Point,
}

impl<'a> Tap<'a> {
    fn read(data: &'a Value, part: &Part<'a>, intruders: &BTreeSet<&str>) -> Option<Self> {
        let body = data["objects"]
            .as_array()?
            .iter()
            .find(|o| o["id"] == part.id)?;
        let (pad, trunk) = trial::power_tap(data, body)?;
        let (net, pin) = part
            .pins
            .iter()
            .copied()
            .find(|(net, _)| intruders.contains(net))?;
        let start = position(trunk, "x", "y")?;
        let end = position(trunk, "x2", "y2")?;
        let axis = usize::from(start[0] == end[0]);
        if start == end || start[1 - axis] != end[1 - axis] {
            return None;
        }
        Some(Self {
            net,
            pin,
            rail: pad["net"].as_str()?,
            land: position(pad, "x", "y")?,
            trunk,
            width: trunk["width"]
                .as_i64()
                .filter(|v| (1..=2_000_000_000).contains(v))?,
            axis,
            start,
            end,
        })
    }

    fn contact(&self, mut point: Point) -> Point {
        point[1 - self.axis] = self.start[1 - self.axis];
        point
    }

    fn keep_pitch(&self, scene: &Scene<'_>, p: &Part<'_>) -> Option<i64> {
        let a = self.axis;
        let b = 1 - a;
        // Moving across the nearest aligned peer preserves spacing and keeps
        // the existing row rather than introducing a second staggered row.
        scene
            .parts
            .iter()
            .filter(|other| {
                other.id != p.id
                    && other.face == p.face
                    && other.angle == p.angle
                    && other.center[b] == p.center[b]
                    && minus(other.bounds.hi, other.bounds.lo) == minus(p.bounds.hi, p.bounds.lo)
                    && other.pins.iter().any(|(net, _)| *net == self.rail)
            })
            .min_by_key(|other| (other.center[a] - p.center[a]).abs())
            .map(|other| self.land[a] + 2 * (other.center[a] - p.center[a]))
    }
    // Test a short launch toward the far terminal. A via or trace beside
    // the moved pad can force a detour even with good endpoint alignment.
    fn straight(&self, scene: &Scene<'_>, p: &Part<'_>, pin: Point, goal: Point) -> bool {
        let axis = 1 - self.axis;
        let [w, h] = minus(p.bounds.hi, p.bounds.lo);
        let run = 2 * w.max(h);
        let mut end = pin;
        end[axis] += (goal[axis] - pin[axis]).clamp(-run, run);
        let mut launch = Rect::point(pin);
        launch.include(end);
        self.free(scene, p, launch.grow(scene.width / 2 + scene.gap))
    }

    // Center the local pin offsets on the power land, so that each
    // proposed land point uniquely determines a footprint pose.
    fn anchor(&self, p: &Part<'_>, i: usize, turns: i64) -> Pose {
        let mut base = Pose {
            i,
            at: [0, 0],
            turns,
        };
        base.at = minus([0, 0], base.transform(p, self.land));
        base
    }

    fn sites(
        &self,
        ideal: i64,
        lo: i64,
        hi: i64,
        grid: i64,
        pitch_site: Option<i64>,
    ) -> BTreeSet<i64> {
        let mut along = BTreeSet::new();
        along.extend(pitch_site);
        along.extend([self.land[self.axis], ideal, lo, hi].map(|v| v.clamp(lo, hi)));
        let stride = ((hi - lo) / (48 * grid) + 1) * grid;
        for step in -24..=24 {
            along.insert((ideal + step * stride).clamp(lo, hi));
            along.insert((ideal + step * grid).clamp(lo, hi));
        }
        along
    }

    fn options(&self, scene: &Scene<'_>, i: usize, goal: Point) -> BTreeMap<Kind, (i64, Pose)> {
        let p = &scene.parts[i];
        let a = self.axis;
        let b = 1 - a;
        let mut result = BTreeMap::new();
        let margin = self.width / 2 + scene.gap;
        let lo = self.start[a].min(self.end[a]) + margin;
        let hi = self.start[a].max(self.end[a]) - margin;
        if lo > hi {
            return result;
        }
        let pitch_site = self
            .keep_pitch(scene, p)
            .filter(|&v| (lo..=hi).contains(&v));
        // Sample both the old tap and the goal's perpendicular projection.
        // Bound the number of sites independently of board length.
        let travel = goal[b] - self.start[b];
        let step = (travel.abs() / (48 * scene.grid) + 1) * scene.grid;
        for turns in 0..p.orientations {
            let base = self.anchor(p, i, turns);
            let offset = base.transform(p, self.pin);
            let bounds = base.bounds(p);
            let ideal = goal[a] - offset[a];
            let limit = (travel.abs() - offset[b] * travel.signum()).max(0);
            for v in self.sites(ideal, lo, hi, scene.grid, pitch_site) {
                let mut contact = self.start;
                contact[a] = v;
                // A farther branch on this ray would cross the same obstacle.
                let mut land = contact;
                for n in 0..=49 {
                    let length = n * step;
                    if length > limit {
                        break;
                    }
                    land[b] = if length == 0 && turns == 0 {
                        self.land[b]
                    } else {
                        contact[b] + travel.signum() * length
                    };
                    if length > 0 {
                        // This offset is already served by the trunk itself.
                        if land[b] == self.land[b] {
                            continue;
                        }
                        let mut branch = Rect::point(contact);
                        branch.include(land);
                        if !self.free(scene, p, branch.grow(margin)) {
                            break;
                        }
                    }
                    let target = plus(land, offset);
                    let span = distance(minus(goal, target));
                    if span >= distance(minus(goal, self.pin))
                        || !self.free(scene, p, bounds.shift(land).grow(scene.gap))
                    {
                        continue;
                    }
                    let pose = Pose {
                        at: plus(land, base.at),
                        ..base
                    };
                    if distance(minus(pose.at, p.center)) < STEP
                        || !bounds.shift(land).grow(scene.edge).inside(&scene.outline)
                    {
                        continue;
                    }
                    // Do not place the signal land on the trunk or its spur.
                    let reach = minus(target, contact);
                    if reach[b].abs() < margin || length > 0 && offset[b] * travel.signum() < 0 {
                        continue;
                    }
                    let kind = if length != 0 {
                        Kind::Branch
                    } else if turns == 0 && pitch_site == Some(v) {
                        Kind::KeepPitch
                    } else {
                        Kind::Slide
                    };
                    // Prefer a short signal fan-out while charging for added
                    // power copper. Evaluation uses the exact routed lengths.
                    let candidate = (
                        3 * span + length + distance(minus(pose.at, p.center)) / 20,
                        pose,
                    );
                    let mut offer = |key| {
                        let best = result.entry(key).or_insert(candidate);
                        *best = candidate.min(*best);
                    };
                    if kind == Kind::Slide && self.straight(scene, p, target, goal) {
                        offer(Kind::Straight);
                    }
                    offer(kind);
                }
            }
        }

        result
    }

    fn free(&self, scene: &Scene<'_>, part: &Part<'_>, rect: Rect) -> bool {
        !scene.blocks.iter().any(|o| {
            o.owner != part.id
                && (o.face.is_empty() || o.face == part.face)
                && o.via_net != Some(self.net)
                && rect.intersects(o.rect)
        }) && !scene.tracks.iter().any(|o| {
            o.face == part.face
                && o.net != self.net
                && rect.intersects(o.rect)
                && self.trunk["id"] != o.id
        })
    }

    fn plan(&self, p: &Part<'_>, pose: Pose, kind: Kind) -> Option<Plan> {
        let land = pose.transform(p, self.land);
        let tap = self.contact(land);
        let branch = (kind == Kind::Branch).then(|| {
            json!({"add":[{
                "id": "", "type":"track","net":self.rail,"layer":self.trunk["layer"],
                "width":self.width,"x":tap[0],"y":tap[1],"x2":land[0],"y2":land[1]
            }]})
        });
        let kind = match kind {
            Kind::KeepPitch => "保持间距移位",
            Kind::Straight => "直线引出",
            Kind::Slide => "沿干线移位",
            Kind::Branch => "同宽支线",
        };
        Some(Plan {
            name: format!("差分通道让行 · {kind} · {}", p.name),
            updates: vec![pose.update(p)?],
            nets: vec![self.net.to_owned()],
            variant: 0,
            grid: true,
            fresh_vias: true,
            paired: branch,
        })
    }
}

pub(in super::super) fn channel_moves(data: &Value, task: &Task, index: &Index) -> Vec<Plan> {
    if !task.policy.follow_power_taps {
        return vec![];
    }
    let mut intruders = evaluate::intruders(&task.baseline);
    intruders.retain(|&net| !index.pairs.contains(net) && index.ranked.iter().any(|n| n == net));
    let protected: BTreeSet<_> = task.baseline["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|d| d["protected_refs"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .collect();
    if intruders.is_empty() {
        return vec![];
    }
    let Some(scene) = Scene::read(data) else {
        return vec![];
    };
    let mut plans = vec![];
    for (i, p) in scene.parts.iter().enumerate() {
        if !p.ordinary
            || !task.policy.movable.contains(p.name)
            || protected.contains(p.name)
            || !p.pins.iter().any(|(net, _)| intruders.contains(net))
        {
            continue;
        }
        let Some(tap) = Tap::read(data, p, &intruders) else {
            continue;
        };
        let Some(goal) = scene.nets[tap.net]
            .iter()
            .filter(|(owner, _)| *owner != p.id)
            .map(|(_, xy)| *xy)
            .min_by_key(|&xy| distance(minus(xy, tap.pin)))
        else {
            continue;
        };
        let mut tried = BTreeSet::new();
        for (kind, (_, pose)) in tap.options(&scene, i, goal) {
            if tried.insert(pose)
                && let Some(plan) = tap.plan(p, pose, kind)
            {
                plans.push(plan);
                if plans.len() == 6 {
                    return plans;
                }
            }
        }
    }
    plans
}
