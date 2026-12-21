//! Trace records carry neither a path identifier nor a guaranteed orientation.
//! Reconstruct walks from the copper on each face. Terminals, branches and
//! vias are boundaries. Do not infer a width change from a change in angle.
use super::super::{geometry, quality, route_violation, routing};
use super::{Point, Policy, Value, end, json, layer, length, rows, width, xy};
use std::collections::{BTreeMap, BTreeSet, HashSet};
type Faces<'a> = BTreeMap<(&'a str, &'a str), Vec<&'a Value>>;

pub(super) fn groups<'a>(data: &'a Value, filter: Option<&str>) -> Faces<'a> {
    let mut result = Faces::new();
    for o in rows(data).filter(|o| o["type"] == "track") {
        let net = o["net"].as_str().unwrap_or("");
        if filter.is_none_or(|v| v == net) {
            result.entry((net, layer(o))).or_default().push(o);
        }
    }
    result
}

#[derive(Clone, Copy)]
pub(in crate::design::engineering) struct Step<'a> {
    pub(in crate::design::engineering) object: &'a Value,
    pub(in crate::design::engineering) from: Point,
    pub(in crate::design::engineering) to: Point,
}
impl Step<'_> {
    fn flipped(self) -> Self {
        Self {
            from: self.to,
            to: self.from,
            ..self
        }
    }
    fn bend(self, next: Self) -> bool {
        let delta = |p: Point, i: usize| i128::from(p[i]) - i128::from(self.to[i]);
        delta(self.from, 0).checked_mul(delta(next.to, 1))
            != delta(self.from, 1).checked_mul(delta(next.to, 0))
    }
}
pub(in crate::design::engineering) struct Walk<'a> {
    pub(in crate::design::engineering) steps: Vec<Step<'a>>,
    pub(in crate::design::engineering) closed: bool,
}

pub(super) fn walks<'a>(data: &Value, tracks: &[&'a Value]) -> Vec<Walk<'a>> {
    from_contacts(tracks, rows(data))
}

/// Reuse per-net terminal indexes when checking every network on a board.
pub(in crate::design::engineering) fn from_contacts<'a, 'b>(
    tracks: &[&'a Value],
    contacts: impl Iterator<Item = &'b Value>,
) -> Vec<Walk<'a>> {
    let Some(first) = tracks.first() else {
        return vec![];
    };
    let face = layer(first);
    let mut links = BTreeMap::<Point, Vec<usize>>::new();
    let mut barriers = HashSet::new();
    let mut edges = vec![];
    for (i, o) in tracks.iter().enumerate() {
        let from = xy(o);
        let to = end(o);
        links.entry(from).or_default().push(i);
        links.entry(to).or_default().push(i);
        edges.push(Step {
            object: o,
            from,
            to,
        });
    }
    for (&p, items) in &links {
        if items.len() != 2 {
            barriers.insert(p);
        }
    }
    // Only test candidate join points. Pad/via contacts can occur off-center
    // (for example a branch joined inside the annulus of a nearby via).
    for o in contacts.filter(|o| {
        o["net"] == first["net"]
            && matches!(o["type"].as_str(), Some("via" | "pad"))
            && routing::on_layer(o, face)
    }) {
        let wide = o["contours"].is_array();
        let r = if wide {
            i64::MAX
        } else {
            super::n(o, "w", 1_800_000)
                .max(super::n(o, "h", 650_000))
                .max(super::n(o, "diameter", 600_000))
        };
        let x = xy(o)[0];
        let (lo, hi) = if wide {
            (i64::MIN, i64::MAX)
        } else {
            (x.saturating_sub(r), x.saturating_add(r))
        };
        for (&p, _) in links.range([lo, i64::MIN]..=[hi, i64::MAX]) {
            if !barriers.contains(&p)
                && (wide || p[1].abs_diff(xy(o)[1]) <= r.unsigned_abs())
                && geometry::covers(o, p)
            {
                barriers.insert(p);
            }
        }
    }
    let mut used = vec![false; tracks.len()];
    let mut paths = vec![];
    // Start at endpoints before traversing isolated cycles. This also handles
    // shuffled records and strokes drawn in opposing directions.
    for cycles in [false, true] {
        for (i, s) in edges.iter().enumerate() {
            if used[i] {
                continue;
            }
            let mut at = if barriers.contains(&s.from) || cycles {
                s.from
            } else if barriers.contains(&s.to) {
                s.to
            } else {
                continue;
            };
            let mut steps = vec![];
            let mut index = i;
            loop {
                if used[index] {
                    break;
                }
                used[index] = true;
                let step = edges[index];
                let step = if at == step.from {
                    step
                } else {
                    step.flipped()
                };
                at = step.to;
                steps.push(step);
                if barriers.contains(&at) {
                    break;
                }
                let ids = &links[&at];
                index = if ids[0] == index { ids[1] } else { ids[0] };
            }
            let closed = steps[0].from == at && !barriers.contains(&at);
            if closed
                && let Some(transition) = steps
                    .windows(2)
                    .position(|w| width(w[0].object) != width(w[1].object))
            {
                steps.rotate_left(transition + 1);
            }
            paths.push(Walk { steps, closed });
        }
    }
    paths
}

impl Walk<'_> {
    fn counts(&self) -> (usize, usize) {
        let mut changes = 0;
        let mut bends = 0;
        let steps = &self.steps;
        for (a, b) in steps
            .iter()
            .zip(steps.iter().cycle().skip(1))
            .take(steps.len() - usize::from(!self.closed))
        {
            changes += usize::from(width(a.object) != width(b.object));
            bends += usize::from(a.bend(*b));
        }
        (changes, bends)
    }
    fn describe(&self) -> Value {
        let mut runs = vec![];
        let mut ids = vec![];
        let mut total = 0.;
        for run in self
            .steps
            .chunk_by(|a, b| width(a.object) == width(b.object))
        {
            let start = ids.len();
            ids.extend(run.iter().map(|s| &s.object["id"]));
            let len = run.iter().map(|s| length(s.object)).sum::<f64>();
            total += len;
            runs.push(json!({"width_nm":width(run[0].object),"length_nm":len.round() as i64,"object_ids":&ids[start..]}));
        }
        let (changes, bends) = self.counts();
        json!({"start":self.steps[0].from,"end":self.steps.last().unwrap().to,"layer":layer(self.steps[0].object),"closed":self.closed,
            "runs":runs,"changes":changes,"bends":bends,"length_nm":total.round() as i64,"object_ids":ids})
    }
}

pub(super) fn report(data: &Value, net: &str) -> Value {
    let mut widths = BTreeMap::<i64, (Vec<&Value>, f64)>::new();
    let mut count = 0;
    let mut paths = vec![];
    for tracks in groups(data, Some(net)).values() {
        count += tracks.len();
        for o in tracks {
            let (ids, len) = widths.entry(width(o)).or_default();
            ids.push(&o["id"]);
            *len += length(o);
        }
        paths.extend(walks(data, tracks).iter().map(Walk::describe));
    }
    let widths:Vec<_>=widths.into_iter().map(|(w,(ids,len))|json!({"width_nm":w,"length_nm":len.round() as i64,"count":ids.len(),"object_ids":ids})).collect();
    paths.sort_by_key(|v| std::cmp::Reverse((v["changes"].as_u64(), v["length_nm"].as_i64())));
    json!({"net":net,"widths":widths,"segment_count":count,"paths":paths})
}

pub(in crate::design::engineering) fn metrics(data: &Value, nets: &BTreeSet<&str>) -> Value {
    let (mut changes, mut bends, mut segments) = (0, 0, 0);
    let vias = rows(data)
        .filter(|o| o["type"] == "via" && nets.contains(o["net"].as_str().unwrap_or("")))
        .count();
    for ((name, _), tracks) in groups(data, None) {
        if !nets.contains(name) {
            continue;
        }
        segments += tracks.len();
        for path in walks(data, &tracks) {
            let (a, b) = path.counts();
            changes += a;
            bends += b;
        }
    }
    json!({"changes":changes,"bends":bends,"segments":segments,"vias":vias})
}

// Compete adjacent runs for a local widening. A proposed width must remove
// a transition, preserve all locked copper and clear full geometry checks.
// Runs retain a common width. Step count is shared with electrical widening.
pub(in crate::design::engineering) fn smooth(
    base: &Value,
    data: &mut Value,
    nets: &BTreeSet<&str>,
    steps: &mut usize,
) {
    let Ok(policy) = Policy::read(&data["rules"]) else {
        return;
    };
    let ix: BTreeMap<_, _> = rows(data)
        .enumerate()
        .filter_map(|(i, o)| Some((o["id"].as_str()?, i)))
        .collect();
    let mut paths = vec![];
    for ((name, face), tracks) in groups(data, None) {
        if !nets.contains(name) || policy.active(name, face) {
            continue;
        }
        for path in walks(data, &tracks)
            .into_iter()
            .filter(|p| !p.closed && p.steps.len() > 1)
        {
            let indices: Vec<_> = path
                .steps
                .iter()
                .map(|s| ix[s.object["id"].as_str().unwrap()])
                .collect();
            paths.push(indices);
        }
    }
    drop(ix);
    for path in paths {
        if *steps >= 256 {
            return;
        }
        let xs = data["objects"].as_array_mut().expect("board");
        // Try to fill narrow valleys first. Prefer preset widths at equal cost.
        let mut candidates = vec![];
        let mut offset = 0_usize;
        for run in path.chunk_by(|&a, &b| width(&xs[a]) == width(&xs[b])) {
            let current = width(&xs[run[0]]);
            let next = offset + run.len();
            let start = offset;
            let neighbors = [
                offset.checked_sub(1).and_then(|i| path.get(i)),
                path.get(next),
            ];
            offset = next;
            if run.iter().any(|&i| !quality::editable(&xs[i])) {
                continue;
            }
            let options = neighbors
                .into_iter()
                .flatten()
                .map(|&i| width(&xs[i]))
                .filter(|&v| v > current)
                .collect::<BTreeSet<_>>();
            for v in options {
                candidates.push((
                    !policy.presets_nm.contains(&v),
                    v - current,
                    v,
                    start,
                    run.len(),
                ));
            }
        }
        candidates.sort_unstable();
        // Adjacent runs may already have changed. Only widening to a width
        // still present at one boundary can remove a transition.
        for (_, _, v, pos, len) in candidates {
            if *steps >= 256 {
                return;
            }
            let xs = data["objects"].as_array_mut().expect("board");
            let run = &path[pos..pos + len];
            let old = width(&xs[run[0]]);
            let changes = |w: i64| {
                [
                    pos.checked_sub(1).and_then(|i| path.get(i)),
                    path.get(pos + len),
                ]
                .into_iter()
                .flatten()
                .filter(|&&i| width(&xs[i]) != w)
                .count()
            };
            if old >= v || changes(v) >= changes(old) {
                continue;
            }
            *steps += 1;
            let prior: Vec<_> = run.iter().map(|&i| xs[i].get("width").cloned()).collect();
            for &i in run {
                xs[i]["width"] = json!(v);
            }
            if route_violation(base, data).is_some() {
                for (&i, old) in run.iter().zip(prior) {
                    if let Some(old) = old {
                        data["objects"][i]["width"] = old;
                    } else {
                        data["objects"][i].as_object_mut().unwrap().remove("width");
                    }
                }
            }
        }
    }
}
