//! Find two-terminal sections inside branched differential nets. A pad is
//! a boundary even when both widths terminate off-center on the same land.
//! Leave all other traces, pads and vias in the collision scene.
use super::{Goal, coupled};
use crate::design::{engineering, geometry, routing};
use serde_json::{Value, json};
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashSet};

type Point = [i64; 2];
type Paths = [Vec<Point>; 2];

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn point(o: &Value, fields: [&str; 2]) -> Option<Point> {
    let [x, y] = fields.map(|k| o[k].as_i64().filter(|v| v.unsigned_abs() <= 2_000_000_000));
    Some([x?, y?])
}
fn ends(o: &Value) -> Option<[Point; 2]> {
    Some([point(o, ["x", "y"])?, point(o, ["x2", "y2"])?])
}

struct Run<'a> {
    face: &'a str,
    width: i64,
    pads: [&'a Value; 2],
    tracks: Vec<&'a Value>,
    path: Vec<Point>,
    axis: usize,
}

impl Run<'_> {
    // Endpoint degree alone misses T junctions that touch the middle of a
    // segment. Preserve those runs intact. An incoming trace may meet the
    // selected trace in a shared pad, where both will remain connected.
    fn isolated(&self, copper: &[&Value]) -> bool {
        copper.iter().all(|item| {
            if !routing::on_layer(item, self.face)
                || self
                    .tracks
                    .iter()
                    .chain(&self.pads)
                    .any(|o| o["id"] == item["id"])
            {
                return true;
            }
            let external = ends(item);
            self.tracks.iter().enumerate().all(|(i, track)| {
                let shared_pad = |pad: &Value| {
                    item["type"] == "track"
                        && external.is_some_and(|points| {
                            points.into_iter().any(|p| geometry::covers(pad, p))
                        })
                };
                if i == 0 && shared_pad(self.pads[0])
                    || i + 1 == self.tracks.len() && shared_pad(self.pads[1])
                {
                    return true;
                }
                let (hits, unknown) =
                    geometry::connectivity_contacts(&[(*track).clone(), (*item).clone()], &[]);
                hits.is_empty() && unknown.is_empty()
            })
        })
    }

    fn span(&self) -> i64 {
        self.path.last().unwrap()[self.axis] - self.path[0][self.axis]
    }

    fn parallel(&self, other: &Self) -> bool {
        if self.axis != other.axis || self.width != other.width || self.face != other.face {
            return false;
        }
        let axis = self.axis;
        let side = 1 - axis;
        let reach = self.span().min(other.span());
        let mut orientation = 0;
        for i in 0..2 {
            let a = point(self.pads[i], ["x", "y"]).unwrap();
            let b = point(other.pads[i], ["x", "y"]).unwrap();
            let pitch = b[side] - a[side];
            if pitch == 0
                || (i == 1 && orientation != pitch.signum())
                || (a[axis] - b[axis]).abs() >= reach
                || (pitch.abs() > reach && self.pads[i]["parent"] != other.pads[i]["parent"])
            {
                return false;
            }
            orientation = pitch.signum();
        }
        true
    }
}

fn runs<'a>(data: &'a Value, net: &str) -> Vec<Run<'a>> {
    let copper: Vec<_> = rows(&data["objects"])
        .filter(|o| {
            o["net"] == net
                && !engineering::is_teardrop(o)
                && matches!(o["type"].as_str(), Some("track" | "via" | "pad" | "zone"))
        })
        .collect();
    if copper.len() > 512 || copper.iter().any(|o| o["type"] == "zone") {
        return vec![];
    }
    let mut joints = BTreeMap::<(&str, Point), Vec<(Point, &Value)>>::new();
    for &line in &copper {
        if line["type"] != "track" {
            continue;
        }
        let (Some([a, b]), Some(face)) = (ends(line), line["layer"].as_str()) else {
            return vec![];
        };
        for (p, q) in [(a, b), (b, a)] {
            joints
                .entry((geometry::layer_name(face), p))
                .or_default()
                .push((q, line));
        }
    }
    let mut terminals = BTreeMap::new();
    for &(face, p) in joints.keys() {
        for &item in &copper {
            if matches!(item["type"].as_str(), Some("pad" | "via"))
                && routing::on_layer(item, face)
                && geometry::covers(item, p)
            {
                let pad =
                    (item["type"] == "pad" && point(item, ["x", "y"]).is_some()).then_some(item);
                terminals
                    .entry((face, p))
                    .and_modify(|v| *v = None)
                    .or_insert(pad);
            }
        }
    }
    let mut found = vec![];
    for (&(face, origin), &pad) in &terminals {
        let Some(first) = pad else { continue };
        for &edge in &joints[&(face, origin)] {
            let Some(width) = edge.1["width"].as_i64().filter(|w| *w > 0) else {
                continue;
            };
            let mut at = edge;
            let mut tracks = vec![];
            let mut path = vec![origin];
            loop {
                let (to, line) = at;
                if line["width"] != width
                    || !engineering::replaceable_copper(line)
                    || tracks.len() >= 64
                    || path.contains(&to)
                {
                    break;
                }
                tracks.push(line);
                path.push(to);
                if let Some(end) = terminals.get(&(face, to)) {
                    let axis = usize::from(to[1].abs_diff(origin[1]) > to[0].abs_diff(origin[0]));
                    if let Some(last) = end
                        && first["id"] != last["id"]
                        && to[axis] > origin[axis]
                    {
                        let run = Run {
                            face,
                            width,
                            pads: [first, last],
                            path,
                            tracks,
                            axis,
                        };
                        if run.span() >= width * 2 && run.isolated(&copper) {
                            found.push(run);
                        }
                    }
                    break;
                }
                let [a, b] = joints[&(face, to)].as_slice() else {
                    break;
                };
                at = if a.1["id"] == line["id"] { *b } else { *a };
            }
        }
    }
    found
}

// Keep the main corridor in place and slide a 45° fan-out down its
// existing approach. A center pad or via can constrain the point where
// convergence starts even if both pad centers themselves are clear.
fn launch(run: &Run<'_>, end: usize, converge: bool, advance: i64) -> Option<Vec<Point>> {
    let mut path = run.path.clone();
    if end == 1 {
        path.reverse();
    }
    let axis = run.axis;
    let side = 1 - axis;
    let [lo, hi] = coupled::landing(run.pads[end], run.width)?;
    let (a, b) = (path[0], path[1]);
    if a[side] != b[side] || lo == hi || !(lo[side]..=hi[side]).contains(&a[side]) {
        return None;
    }
    let direction = (b[axis] - a[axis]).signum();
    if direction == 0 {
        return None;
    }
    let tip = if direction > 0 { hi[axis] } else { lo[axis] };
    if (b[axis] - tip) * direction <= 0 {
        return None;
    }
    path[0][axis] = tip;
    if converge {
        let c = *path.get(2)?;
        let d = *path.get(3)?;
        if (c[side] - b[side]).abs() != (c[axis] - b[axis]) * direction
            || d[side] != c[side]
            || (d[axis] - c[axis]) * direction <= 0
        {
            return None;
        }
        let inset = if c[side] > b[side] {
            hi[side]
        } else {
            lo[side]
        };
        let shift = (inset - b[side]) * (c[side] - b[side]).signum();
        if shift < 0 || shift >= (c[side] - b[side]).abs() {
            return None;
        }
        path[0][side] = inset;
        path[1][side] = inset;
        path[1][axis] += (shift - advance) * direction;
        path[2][axis] -= advance * direction;
        if (path[1][axis] - tip) * direction < 0 {
            return None;
        }
        path.dedup();
    }
    if end == 1 {
        path.reverse();
    }
    Some(path)
}

type Score = [i64; 3];

struct Measure {
    goal: Goal,
    sample: Value,
    before: [i64; 5],
}

impl Measure {
    fn read(sample: &Value) -> Option<[i64; 5]> {
        let report = engineering::inspect_pairs(sample).pop()?;
        let nets = &report["nets"];
        let raw = |i: usize| nets[i]["uncoupled_nm"].as_i64();
        let exposed = |i: usize| Some(raw(i)? - nets[i]["uncoupled_by_region_nm"]["pad"].as_i64()?);
        Some([
            exposed(0)?,
            exposed(1)?,
            raw(0)?,
            raw(1)?,
            report["length_delta_nm"].as_i64()?,
        ])
    }
    fn new(data: &Value, pair: &Value, goal: Goal) -> Option<Self> {
        let mut rule = pair.clone();
        rule.as_object_mut()?.remove("reference_net");
        let lines: Vec<_> = rows(&data["objects"])
            .filter(|o| {
                matches!(o["type"].as_str(), Some("track" | "pad" | "via"))
                    && (o["net"] == pair["positive"] || o["net"] == pair["negative"])
            })
            .collect();
        let sample = json!({"objects":lines,"rules":{"differential_pairs":[rule]}});
        let before = Self::read(&sample)?;
        Some(Self {
            goal,
            sample,
            before,
        })
    }
    fn rank(&self, remove: &HashSet<String>, add: &[Value]) -> Option<Score> {
        let mut sample = self.sample.clone();
        let lines = sample["objects"].as_array_mut()?;
        lines.retain(|o| !o["id"].as_str().is_some_and(|s| remove.contains(s)));
        lines.extend_from_slice(add);
        let after = Self::read(&sample)?;
        // Require an improvement outside pad copper. Clipping tails inside
        // the same terminal cannot make a new differential trunk.
        if after[..2] == self.before[..2]
            || (self.goal == Goal::Optimize && after.iter().zip(self.before).any(|(&a, b)| a > b))
            || (self.goal == Goal::Sufficient
                && after[0] + after[1] >= self.before[0] + self.before[1]
                && after[4] >= self.before[4])
        {
            return None;
        }
        let delta = |i: usize| after[i] - self.before[i];
        Some([delta(0) + delta(1), delta(2) + delta(3), delta(4)])
    }
}

fn proposals_for(
    data: &Value,
    scene: &Value,
    rule: &Value,
    runs: [&Run<'_>; 2],
    measure: &Measure,
) -> Option<(Score, Value)> {
    let tracks: Vec<_> = runs.iter().flat_map(|r| r.tracks.iter().copied()).collect();
    let remove: HashSet<_> = tracks
        .iter()
        .map(|o| o["id"].as_str().map(str::to_owned))
        .collect::<Option<_>>()?;
    let selected = tracks
        .iter()
        .copied()
        .chain(runs.iter().flat_map(|r| r.pads))
        .map(|o| o["id"].as_str())
        .collect::<Option<BTreeSet<_>>>()?;
    let pair = coupled::Pair::read_section(data, rule, None, Some(&selected))?;
    let clear = geometry::route_check(scene, &remove, pair.clearance);
    let mut best = None;
    let mut score = [i64::MAX; 3];
    let mut seen = BTreeSet::new();
    let mut consider = |paths: Paths| {
        if seen.contains(&paths) {
            return true;
        }
        let Some(add) = pair.legal(&paths, &clear) else {
            return false;
        };
        seen.insert(paths);
        if let Some(rank) = measure.rank(&remove, &add)
            && rank < score
        {
            score = rank;
            best = Some(add);
        }
        true
    };
    for end in 0..2 {
        let proposal = |bend: bool, step: i64| {
            Some([
                launch(runs[0], end, bend, step)?,
                launch(runs[1], end, bend, step)?,
            ])
        };
        if let Some(paths) = proposal(false, 0) {
            consider(paths);
        }
        if let Some(paths) = proposal(true, 0)
            && consider(paths)
        {
            let mut low = 0;
            let mut high = runs[0].span().min(runs[1].span());
            for _ in 0..16 {
                let mid = (low + high) / 2;
                if mid == low {
                    break;
                }
                if proposal(true, mid).is_some_and(&mut consider) {
                    low = mid;
                } else {
                    high = mid;
                }
            }
        }
    }
    // A fresh corridor can replace the entire run, including its bends.
    for paths in pair.candidates().take(48) {
        consider(paths);
    }
    let mut add = best?;
    let mut remove_ids = vec![];
    for track in tracks {
        if let Some(i) = add.iter().position(|a| {
            a["net"] == track["net"]
                && (ends(a) == ends(track) || ends(a) == ends(track).map(|[x, y]| [y, x]))
        }) {
            add.remove(i);
        } else {
            remove_ids.push(&track["id"]);
        }
    }
    Some((
        score,
        json!({"name":format!("差分主干重布 · {}",rule["name"].as_str()?),"updates":[],"remove_ids":remove_ids,"add":add}),
    ))
}

pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    goal: Goal,
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    if limit == 0 {
        return vec![];
    }
    let mut scene = None;
    let mut found = vec![];
    for pair in pairs {
        let (Some(pos), Some(neg)) = (pair["positive"].as_str(), pair["negative"].as_str()) else {
            continue;
        };
        if [pos, neg].iter().any(|&net| {
            allowed.is_some_and(|set| !set.contains(net))
                || engineering::is_power_or_ground(data, net)
        }) {
            continue;
        }
        if [pos, neg].iter().all(|&net| {
            rows(&data["objects"])
                .filter(|o| o["net"] == net && o["type"] == "pad")
                .count()
                <= 2
        }) {
            continue;
        }
        let Some(measure) = Measure::new(data, pair, goal) else {
            continue;
        };
        let a = runs(data, pos);
        let b = runs(data, neg);
        let mut choices: Vec<_> = a
            .iter()
            .flat_map(|left| {
                b.iter()
                    .filter_map(move |right| left.parallel(right).then_some([left, right]))
            })
            .collect();
        choices.sort_by_key(|[a, b]| Reverse(a.span().min(b.span())));
        for paths in choices.into_iter().take(8) {
            if let Some((rank, patch)) = proposals_for(
                data,
                scene.get_or_insert_with(|| engineering::routing_scene(data)),
                pair,
                paths,
                &measure,
            ) {
                found.push((rank, patch));
            }
        }
    }
    found.sort_by_key(|(rank, _)| *rank);
    found
        .into_iter()
        .take(limit)
        .map(|(_, patch)| patch)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(horizontal: bool) -> (Value, Value) {
        let mut objects = vec![json!({"type":"outline","id":"edge","w":22_000_000,"h":20_000_000})];
        let at = |x, y| if horizontal { [y, x] } else { [x, y] };
        for (net, sign) in [("line_a", -1), ("line_b", 1)] {
            let x = 1_000_000 * sign;
            let lane = 225_000 * sign;
            for (i, (across, along)) in [(x, -7_000_000), (x, -4_400_000), (lane, 5_500_000)]
                .into_iter()
                .enumerate()
            {
                let [px, py] = at(across, along);
                let [w, h] = if i == 2 {
                    at(260_000, 600_000)
                } else {
                    at(600_000, 1_250_000)
                };
                objects.push(json!({"type":"pad","id":format!("{net}-pin-{i}"),"net":net,"x":px,"y":py,"layer":"F.Cu",
                    "shape":"rect","mount":"smd","w":w,"h":h}));
            }
            let [vx, vy] = at(x, -7_000_000);
            objects.push(json!({"type":"via","id":format!("{net}-via"),"net":net,"x":vx,"y":vy,"layer":"F.Cu",
                "layers":["F.Cu","B.Cu"],"diameter":450_000,"drill":200_000}));
            let points = [
                at(x, -7_000_000),
                at(x, -4_400_000),
                at(x, -3_600_000),
                at(lane, -2_825_000),
                at(lane, 5_500_000),
            ];
            for (i, leg) in points.windows(2).enumerate() {
                let [mut a, mut b] = [leg[0], leg[1]];
                if i == 1 {
                    a = at(x, -4_355_000);
                }
                if i == 2 {
                    std::mem::swap(&mut a, &mut b);
                }
                let width = if i == 0 { 150_000 } else { 250_000 };
                objects.push(json!({"type":"track","id":format!("{net}-{i}"),"net":net,"layer":"F.Cu","width":width,
                    "x":a[0],"y":a[1],"x2":b[0],"y2":b[1],"locked":i==0}));
            }
        }
        let [x, y] = at(0, -3_500_000);
        objects.push(json!({"type":"via","id":"return","net":"GND","x":x,"y":y,"diameter":500_000,"drill":200_000,"layer":"F.Cu","layers":["F.Cu","B.Cu"]}));
        (
            json!({"objects":objects,"rules":{"clearance":150_000}}),
            json!({"name":"bus","positive":"line_a","negative":"line_b","max_gap":250_000}),
        )
    }

    #[test]
    fn mixed_width_runs_keep_vias_and_locked_leads_in_both_orientations() {
        for horizontal in [false, true] {
            let (data, pair) = sample(horizontal);
            let drafts = proposals(&data, std::slice::from_ref(&pair), Goal::Optimize, None, 1);
            let draft = &drafts[0];
            assert!(
                rows(&draft["add"])
                    .all(|o| o["type"] == "track" && o["width"] == 250_000 && o["layer"] == "F.Cu")
            );
            let removed = rows(&draft["remove_ids"])
                .map(|id| id.as_str().unwrap().to_owned())
                .collect();
            for o in rows(&data["objects"]).filter(|o| o["type"] == "via" || o["locked"] == true) {
                assert!(!rows(&draft["remove_ids"]).any(|id| id == &o["id"]));
            }
            let added = draft["add"].as_array().unwrap();
            let clear = geometry::route_check(&data, &removed, 150_000);
            assert!(clear(added));
            for pin in rows(&data["objects"])
                .filter(|o| o["type"] == "pad" && o["id"].as_str().unwrap().ends_with("-pin-1"))
            {
                let [lo, hi] = coupled::landing(pin, 250_000).unwrap();
                assert!(
                    added
                        .iter()
                        .filter(|o| o["net"] == pin["net"])
                        .flat_map(|o| ends(o).unwrap())
                        .any(|p| (0..2).all(|k| (lo[k]..=hi[k]).contains(&p[k])))
                );
            }
            let measure = Measure::new(&data, &pair, Goal::Optimize).unwrap();
            let score = measure
                .rank(&removed, draft["add"].as_array().unwrap())
                .unwrap();
            assert!(score[0] < 0 && score[1] < 0);
            assert_eq!(score[2], 0);
        }
    }

    #[test]
    fn a_branch_or_locked_joint_prevents_ripping_up_the_run() {
        let (mut data, rule) = sample(false);
        let pairs = [rule];
        let allowed = BTreeSet::from(["line_b".to_owned()]);
        assert!(proposals(&data, &pairs, Goal::Optimize, Some(&allowed), 2).is_empty());
        let candidate = proposals(&data, &pairs, Goal::Optimize, None, 1);
        assert!(!candidate.is_empty());
        let objects = data["objects"].as_array_mut().unwrap();
        let i = objects.iter().position(|o| o["id"] == "line_b-2").unwrap();
        data["objects"][i]["locked"] = json!(true);
        assert!(proposals(&data, &pairs, Goal::Optimize, None, 2).is_empty());
        data["objects"][i]["locked"] = json!(false);
        data["objects"].as_array_mut().unwrap().push(
            json!({"type":"track","layer":"F.Cu","net":"line_b","id":"tee",
            "x":225_000,"y":200_000,"x2":2_000_000,"y2":200_000,"width":250_000}),
        );
        assert!(proposals(&data, &pairs, Goal::Optimize, None, 2).is_empty());
    }

    #[test]
    fn trimming_only_copper_inside_a_land_does_not_count_as_an_improvement() {
        let (data, rule) = sample(false);
        let measure = Measure::new(&data, &rule, Goal::Optimize).unwrap();
        let removed = HashSet::from(["line_a-1".to_owned(), "line_b-1".to_owned()]);
        let mut shortened: Vec<_> = rows(&data["objects"])
            .filter(|o| removed.contains(o["id"].as_str().unwrap()))
            .cloned()
            .collect();
        for edge in &mut shortened {
            edge["y"] = json!(-4_200_000);
        }
        assert_eq!(shortened.len(), 2);
        assert_eq!(measure.rank(&removed, &shortened), None);
    }
}
