//! Paired-trace proposals. Follow each pad's actual copper chain, keeping
//! branches, layer changes and existing device escapes as fixed anchors.
//! All construction is in a local orthogonal frame attached to the parts.
use crate::design::{engineering, geometry};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

mod corridor;

type Point = (i64, i64);

fn items(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn layer(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}

fn coord(v: &Value) -> Option<i64> {
    v.as_i64().filter(|n| n.unsigned_abs() <= 2_000_000_000)
}

fn xy(o: &Value) -> Option<Point> {
    Some((coord(&o["x"])?, coord(&o["y"])?))
}

fn line(o: &Value) -> Option<[Point; 2]> {
    if o["type"] != "track"
        || ["mid_x", "mid_y", "pts", "points", "layers"]
            .iter()
            .any(|k| o.get(*k).is_some())
    {
        return None;
    }
    let a = xy(o)?;
    let b = (coord(&o["x2"])?, coord(&o["y2"])?);
    (a != b).then_some([a, b])
}

pub(super) use crate::design::engineering::channel::infer_pairs;

#[derive(Clone, Copy)]
struct Frame {
    x: Point,
    y: Point,
}
impl Frame {
    fn new(a: Point, b: Point, far: Point) -> Option<Self> {
        let x = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
        let y = ((far.0 - a.0).signum(), (far.1 - a.1).signum());
        (x.0.abs() + x.1.abs() == 1 && y.0.abs() + y.1.abs() == 1 && x.0 * y.0 + x.1 * y.1 == 0)
            .then_some(Self { x, y })
    }
    fn local(self, p: Point) -> Point {
        (
            p.0 * self.x.0 + p.1 * self.x.1,
            p.0 * self.y.0 + p.1 * self.y.1,
        )
    }
    fn world(self, p: Point) -> Point {
        (
            p.0 * self.x.0 + p.1 * self.y.0,
            p.0 * self.x.1 + p.1 * self.y.1,
        )
    }
    fn width(self, o: &Value) -> Option<i64> {
        let r = o["rotation"].as_i64().unwrap_or_default().rem_euclid(180);
        if r != 0 && r != 90 {
            return None;
        }
        coord(
            &o[if (r == 90) == (self.x.0 == 0) {
                "w"
            } else {
                "h"
            }],
        )
        .filter(|w| *w > 0)
    }
}

struct Chain<'a> {
    pad: &'a Value,
    edges: Vec<&'a Value>,
    points: Vec<Point>,
    width: i64,
}

// Walk from the movable land, never through a pad, via, fork, locked line
// or change in trace width. The downstream copper remains on the board.
fn follow<'a>(objects: &'a [Value], pad: &'a Value, frame: Frame) -> Option<Chain<'a>> {
    let mut edges = BTreeMap::<Point, Vec<(Point, &Value)>>::new();
    let mut stops = BTreeSet::new();
    for o in objects.iter().filter(|o| o["net"] == pad["net"]) {
        if o["type"] == "via" || o["type"] == "pad" {
            stops.insert(xy(o)?);
        } else if o["type"] == "track" && layer(o) == layer(pad) {
            let [a, b] = line(o)?;
            edges.entry(a).or_default().push((b, o));
            edges.entry(b).or_default().push((a, o));
        }
    }
    let mut at = xy(pad)?;
    let mut path: Vec<&Value> = vec![];
    let mut points = vec![frame.local(at)];
    let mut width = 0;
    while let Some(links) = edges.get(&at) {
        if links.len() != 1 + usize::from(!path.is_empty()) {
            break;
        }
        let &(next, o) = links
            .iter()
            .find(|(_, o)| path.last().is_none_or(|prev| prev["id"] != o["id"]))?;
        let w = coord(&o["width"])?;
        if !engineering::replaceable_copper(o)
            || !o["id"].is_string()
            || w <= 0
            || (width != 0 && w != width)
        {
            break;
        }
        width = w;
        path.push(o);
        points.push(frame.local(next));
        at = next;
        if stops.contains(&at) {
            break;
        }
    }
    (!path.is_empty()).then_some(Chain {
        pad,
        edges: path,
        points,
        width,
    })
}

#[derive(Default)]
struct Draft {
    remove: Vec<Value>,
    add: Vec<Value>,
    updates: Vec<Value>,
}

impl Draft {
    fn replace(
        &mut self,
        frame: Frame,
        line: &Chain<'_>,
        count: usize,
        path: &[Point],
    ) -> Option<()> {
        if count == 0 || path.last() != line.points.get(count) {
            return None;
        }
        self.reconnect(frame, line, count, path)
    }
    fn reconnect(
        &mut self,
        frame: Frame,
        line: &Chain<'_>,
        count: usize,
        path: &[Point],
    ) -> Option<()> {
        if path == &line.points[..=count] {
            return Some(());
        }
        self.remove
            .extend(line.edges[..count].iter().map(|t| t["id"].clone()));
        for ends in path.windows(2) {
            let (x, y) = frame.world(ends[0]);
            let (x2, y2) = frame.world(ends[1]);
            if x == x2 && y == y2 {
                continue;
            }
            if x != x2 && y != y2 && (x - x2).abs() != (y - y2).abs() {
                return None;
            }
            let key = format!("paired/{}/{x}/{y}/{x2}/{y2}", line.edges[0]["id"]);
            let id = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.as_bytes()).to_string();
            self.add
                .push(json!({"id":id,"type":"track","net":line.pad["net"],
                "width":line.width,"layer":layer(line.pad),"x":x,"y":y,"x2":x2,"y2":y2}));
        }
        Some(())
    }
    fn patch(self, name: &str) -> Value {
        json!({"name":name,"updates":self.updates,"remove_ids":self.remove,"add":self.add})
    }
}

#[derive(Clone, Copy)]
struct Part<'a> {
    body: &'a Value,
    pads: [&'a Value; 2],
}

fn limits(data: &Value, pair: &Value, layer: &str, kind: &str) -> Option<i64> {
    let gap = engineering::pair_clearance(
        &data["rules"],
        pair["positive"].as_str()?,
        kind,
        pair["negative"].as_str()?,
        kind,
        layer,
    );
    Some(if kind == "track" {
        gap.max(coord(&pair["min_gap"]).unwrap_or(0))
    } else {
        gap
    })
}

/// Identify an actual shared approach by overlap, not by a segment index.
/// Points are stored from the part towards the far end of each net.
fn approach(input: &[Chain<'_>; 2], min: i64, max: i64) -> Option<[usize; 2]> {
    let mut best = None;
    for (i, a) in input[0].points.windows(2).enumerate() {
        if a[0].0 != a[1].0 || a[0].1 <= a[1].1 {
            continue;
        }
        for (j, b) in input[1].points.windows(2).enumerate() {
            let pitch = b[0].0 - a[0].0;
            if b[0].0 != b[1].0 || !(min..=max).contains(&pitch) {
                continue;
            }
            let overlap = a[0].1.min(b[0].1) - a[1].1.max(b[1].1);
            if overlap > 0 {
                best = best.max(Some((overlap, [i + 1, j + 1])));
            }
        }
    }
    best.map(|(_, ends)| ends)
}

/// Shift both legs in one 45-degree jog and split symmetrically at the
/// component lands. Offset the outer bend so the diagonal gap does not neck.
fn trunk(
    frame: Frame,
    input: &[Chain<'_>; 2],
    ends: [usize; 2],
    xs: [i64; 2],
    bias: i64,
) -> Option<Draft> {
    let [a, b] = [input[0].points[ends[0]], input[1].points[ends[1]]];
    let pitch = b.0 - a.0;
    let spread = xs[1] - xs[0] - pitch;
    if spread < 0 {
        return None;
    }
    let shift = xs[0] + spread / 2 - a.0;
    let y = input[0].points[0].1;
    let lead = if shift == 0 {
        0
    } else {
        ((std::f64::consts::SQRT_2 - 1.) * pitch as f64).ceil() as i64
    };
    let start = a.1.max(b.1);
    let room = y - (spread + 1) / 2 - lead - shift.abs() - start;
    if room < 2 * input[0].width {
        return None;
    }
    let bend = start + room * bias / 4;
    let mut draft = Draft::default();
    for (i, origin) in [a, b].into_iter().enumerate() {
        let lane = origin.0 + shift;
        let knee = bend + if (shift < 0) == (i == 1) { lead } else { 0 };
        let mut path = vec![(xs[i], y), (lane, y - (lane - xs[i]).abs())];
        if shift != 0 {
            path.extend([(lane, knee + shift.abs()), (origin.0, knee)]);
        }
        path.push(origin);
        draft.replace(frame, &input[i], ends[i], &path)?;
    }
    Some(draft)
}

/// When the two sink pads are staggered, retain the longer line's existing
/// approach past the nearer pad. For pads abreast, converge on their midpoint.
struct Sink {
    lanes: [i64; 2],
    ends: [usize; 2],
    join_y: Option<i64>,
}

impl Sink {
    fn new(output: &[Chain<'_>; 2], pitch: i64) -> Option<Self> {
        let mut ends = [output[0].edges.len(), output[1].edges.len()];
        let [a, b] = [output[0].points[ends[0]], output[1].points[ends[1]]];
        let mut join_y = None;
        let left = if (a.1 - b.1).abs() >= pitch {
            let far = usize::from(b.1 > a.1);
            let (index, run) = output[far]
                .points
                .windows(2)
                .enumerate()
                .filter(|(_, s)| s[0].0 == s[1].0 && s[1].1 >= a.1.min(b.1) && s[1].1 > s[0].1)
                .max_by_key(|(_, s)| s[1].1 - s[0].1)?;
            ends[far] = index + 1;
            join_y = Some(run[0].1);
            run[0].0 - if far == 1 { pitch } else { 0 }
        } else {
            if b.0 <= a.0 {
                return None;
            }
            (a.0 + b.0 - pitch) / 2
        };
        Some(Self {
            lanes: [left, left + pitch],
            ends,
            join_y,
        })
    }

    fn connect(
        &self,
        frame: Frame,
        draft: &mut Draft,
        output: &[Chain<'_>; 2],
        xs: [i64; 2],
    ) -> Option<()> {
        for i in 0..2 {
            let y = output[i].points[0].1;
            let lane = self.lanes[i];
            let end = output[i].points[self.ends[i]];
            let leave = end.1 - (end.0 - lane).abs();
            let run = (xs[i] - lane).abs();
            let join = self.join_y.filter(|_| end.0 == lane).unwrap_or(y + run);
            if join < y + run || leave < join + output[i].width {
                return None;
            }
            let path = [
                (xs[i], y),
                (xs[i], join - run),
                (lane, join),
                (lane, leave),
                end,
            ];
            draft.replace(frame, &output[i], self.ends[i], &path)?;
        }
        Some(())
    }
}

fn minimum_span(
    frame: Frame,
    parts: &[Part<'_>; 2],
    data: &Value,
    pairs: [&Value; 2],
    face: &str,
) -> Option<i64> {
    let mut floor = (frame.width(parts[0].body)? + frame.width(parts[1].body)? + 1) / 2;
    for (i, pair) in pairs.iter().enumerate() {
        let gap = limits(data, pair, face, "pad")?;
        floor = floor
            .max((frame.width(parts[0].pads[i])? + frame.width(parts[1].pads[i])? + 1) / 2 + gap);
    }
    Some(floor)
}

struct Search<'a> {
    data: &'a Value,
    movable: &'a BTreeSet<String>,
    allowed: Option<&'a BTreeSet<String>>,
    limit: usize,
    patches: Vec<Value>,
}

impl Search<'_> {
    fn allowed(&self, pad: &Value) -> bool {
        pad["net"].as_str().is_some_and(|n| {
            !n.is_empty()
                && self.allowed.is_none_or(|nets| nets.contains(n))
                && !engineering::is_power_or_ground(self.data, n)
        })
    }

    fn push(&mut self, draft: Draft) {
        let kind = if draft.updates.is_empty() {
            "route"
        } else {
            "layout"
        };
        let name = format!("pair-{kind}-{}", self.patches.len() + 1);
        self.patches.push(draft.patch(&name));
    }

    fn aligned(&mut self, channel: &corridor::Channel<'_, '_>, width: i64) {
        for bias in [2, 1, 3] {
            if let Some(draft) = channel.aligned(width / 10, bias) {
                let name = format!("差分焊盘对齐 · {bias}");
                let patch = draft.patch(&name);
                let refined = super::coupled::after_placement(self.data, channel.pairs[1], &patch);
                for proposal in refined.into_iter().chain([patch]) {
                    self.patches.push(proposal);
                    if self.patches.len() >= self.limit {
                        return;
                    }
                }
            }
        }
    }

    fn movable(&self, part: &Part<'_>) -> bool {
        self.allowed(part.pads[1])
            && part.body["locked"] != true
            && part.body["name"]
                .as_str()
                .is_some_and(|name| self.movable.contains(name))
            && part.pads.iter().all(|pad| pad["locked"] != true)
    }

    fn explore(&mut self, parts: [Part<'_>; 2], pairs: [&Value; 2]) -> Option<()> {
        let objects = items(&self.data["objects"]);
        let [left, right] = parts;
        let frame = Frame::new(xy(left.pads[0])?, xy(right.pads[0])?, xy(left.pads[1])?)?;
        let (x0, _) = frame.local(xy(left.pads[0])?);
        let (x1, _) = frame.local(xy(right.pads[0])?);
        let (_, y1) = frame.local(xy(left.pads[1])?);
        let face = layer(left.pads[0]);
        if frame.local(xy(right.pads[1])?) != (x1, y1)
            || parts
                .iter()
                .any(|p| p.pads.iter().any(|o| layer(o) != face) || !self.allowed(p.pads[0]))
        {
            return None;
        }
        let chains = |i: usize| {
            let lines = [
                follow(objects, left.pads[i], frame)?,
                follow(objects, right.pads[i], frame)?,
            ];
            (lines[0].width == lines[1].width).then_some(lines)
        };
        let input = chains(0)?;
        let min = limits(self.data, pairs[0], face, "track")?;
        let max = coord(&pairs[0]["max_gap"]).unwrap_or(input[0].width.max(min));
        let approach = approach(&input, min + input[0].width, max + input[0].width);
        if let Some(ends) = approach
            && let Some(control) = trunk(frame, &input, ends, [x0, x1], 2)
            && !control.add.is_empty()
        {
            self.push(control);
        }
        if self.patches.len() >= self.limit || !parts.iter().all(|p| self.movable(p)) {
            return None;
        }
        let output = chains(1)?;
        let width = output[0].width;
        let min = limits(self.data, pairs[1], face, "track")?;
        let max = coord(&pairs[1]["max_gap"]).unwrap_or(width.max(min));
        if min > max {
            return None;
        }
        let floor = minimum_span(frame, &parts, self.data, pairs, face)?;
        let channel = corridor::Channel {
            data: self.data,
            frame,
            parts,
            pairs,
            input: &input,
            output: &output,
            floor,
        };
        self.aligned(&channel, width);
        if self.patches.len() >= self.limit {
            return Some(());
        }
        let ends = approach?;
        let pitch = input[1].points[ends[1]].0 - input[0].points[ends[0]].0;
        let sink = Sink::new(&output, pitch.clamp(width + min, width + max))?;
        // Leave pad clearance margin. Vary pitch, offset and bend position
        // independently. The workflow evaluates full-board DRC and quality.
        let mut seen = BTreeSet::new();
        for bias in [2, 3, 1] {
            for span in [
                floor + width / 2,
                floor + width,
                floor + 3 * width / 2,
                x1 - x0,
            ] {
                for offset in [0, -width, width] {
                    let x = sink.lanes[0] + offset;
                    let xs = [x, x + span];
                    if span < floor || xs == [x0, x1] || !seen.insert((xs, bias)) {
                        continue;
                    }
                    let Some(mut draft) = trunk(frame, &input, ends, xs, bias) else {
                        continue;
                    };
                    if sink.connect(frame, &mut draft, &output, xs).is_none() {
                        continue;
                    }
                    for (part, delta) in parts.iter().zip([x - x0, x + span - x1]) {
                        if delta == 0 {
                            continue;
                        }
                        let (cx, cy) = xy(part.body)?;
                        let (dx, dy) = frame.world((delta, 0));
                        draft
                            .updates
                            .push(json!({"id":part.body["id"],"changes":{"x":cx+dx,"y":cy+dy}}));
                    }
                    self.push(draft);
                    if self.patches.len() >= self.limit {
                        return Some(());
                    }
                }
            }
        }
        Some(())
    }
}

/// Find two equal, two-terminal components bridging the same two differential
/// pairs, with consistent polarity. Neither reference letters nor a particular
/// naming scheme are needed for explicitly defined differential pairs.
pub(super) fn proposals(
    data: &Value,
    pairs: &[Value],
    movable: &BTreeSet<String>,
    nets: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    let mut search = Search {
        data,
        movable,
        allowed: nets,
        limit,
        patches: vec![],
    };
    if limit == 0 || pairs.len() < 2 {
        return vec![];
    }
    let mut by_net = BTreeMap::new();
    for (index, pair) in pairs.iter().enumerate() {
        for (polarity, key) in ["positive", "negative"].iter().enumerate() {
            if let Some(net) = pair[*key].as_str() {
                by_net.insert(net, (index, polarity));
            }
        }
    }
    let objects = items(&data["objects"]);
    let mut pads = BTreeMap::<_, Vec<_>>::new();
    for o in objects.iter().filter(|o| o["type"] == "pad") {
        if let Some(id) = o["parent"].as_str() {
            pads.entry(id).or_default().push(o);
        }
    }
    let mut bridges = BTreeMap::<_, [Vec<Part<'_>>; 2]>::new();
    for body in objects.iter().filter(|o| o["type"] == "footprint") {
        let Some(&[left, right]) = body["id"]
            .as_str()
            .and_then(|id| pads.get(id))
            .map(Vec::as_slice)
        else {
            continue;
        };
        let key = |pad: &Value| by_net.get(pad["net"].as_str()?).copied();
        let (Some((input, first)), Some((output, second))) = (key(left), key(right)) else {
            continue;
        };
        if input == output || first != second {
            continue;
        }
        for (src, dst, pads) in [
            (input, output, [left, right]),
            (output, input, [right, left]),
        ] {
            bridges.entry((src, dst)).or_default()[first].push(Part { body, pads });
        }
    }
    for ((input, output), [positive, negative]) in bridges {
        for left in &positive {
            for right in &negative {
                if left.body["value"] == right.body["value"]
                    && left.body["library"] == right.body["library"]
                {
                    search.explore([*left, *right], [&pairs[input], &pairs[output]]);
                    if search.patches.len() >= limit {
                        return search.patches;
                    }
                }
            }
        }
    }
    search.patches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inference_requires_complementary_names_and_real_parallel_copper() {
        let mut data = json!({"rules":{"clearance":100_000},
            "layers":[{"name":"L2","role":"ground"}],
            "objects":[{"type":"zone","layer":"L2","net":"RETURN"},
                {"type":"track","x":0,"y":0,"x2":2_000_000,"y2":0,"width":200_000},
                {"type":"track","x":1_000_000,"y":350_000,"x2":0,"y2":350_000,"width":200_000}]});
        for (a, b) in [("BUS_DP", "BUS_DM"), ("LANE+", "LANE-"), ("TX_P", "TX_N")] {
            data["objects"][1]["net"] = json!(a);
            data["objects"][2]["net"] = json!(b);
            let found = infer_pairs(&data);
            assert_eq!(found.len(), 1);
            assert_eq!(found[0]["positive"], a);
            assert_eq!(found[0]["negative"], b);
            assert_eq!(found[0]["reference_net"], "RETURN");
            assert_eq!(found[0]["max_gap"], 200_000);
            assert!(found[0].get("min_gap").is_none());
        }
        for (key, value) in [
            ("layer", json!("B.Cu")),
            ("x", json!(200_000)),
            ("net", json!("OTHER_N")),
            ("y2", json!(300_000)),
            ("width", json!(150_000)),
        ] {
            let mut changed = data.clone();
            changed["objects"][2][key] = value;
            assert!(infer_pairs(&changed).is_empty());
        }
        data["rules"]["differential_pairs"] =
            json!([{"name":"explicit","positive":"TX_N","negative":"OTHER"}]);
        assert!(infer_pairs(&data).is_empty());
    }

    // Explicit declarations need no naming convention. Generate the same
    // pair on the back layer under all orthogonal rotations/reflections.
    fn fixture(frame: Frame) -> (Value, Vec<Value>, BTreeSet<String>) {
        let mut objects = vec![];
        let world = |u: i64, v: i64| frame.world(((u + 375) * 1_000, (v - 250) * 1_000));
        for (name, front, back, land_x, input_x) in
            [("A", "a", "c", 0, 3000), ("B", "b", "d", 1600, 3400)]
        {
            let (x, y) = world(land_x, 600);
            objects.push(json!({"id":name,"name":name,"type":"footprint","x":x,"y":y,
                "w":600_000,"h":600_000,"layer":"B.Cu","value":"equal"}));
            for (net, height) in [(front, 0), (back, 1200)] {
                let (x, y) = world(land_x, height);
                objects.push(json!({"id":net,"parent":name,"type":"pad","net":net,
                    "w":600_000,"h":600_000,"layer":"B.Cu","x":x,"y":y}));
            }
            let mut track = |net, (start_x, start_y), (end_x, end_y)| {
                let (x, y) = world(start_x, start_y);
                let (x2, y2) = world(end_x, end_y);
                objects.push(
                    json!({"id":format!("seg-{}",objects.len()),"type":"track","net":net,
                    "layer":"B.Cu","width":200_000,"x":x,"y":y,"x2":x2,"y2":y2}),
                );
            };
            let knee = -1200 - (input_x - land_x);
            track(front, (land_x, 0), (land_x, -1200));
            track(front, (input_x, knee), (land_x, -1200));
            if land_x == 0 {
                track(front, (input_x, knee), (input_x, -9000));
                track(front, (input_x, -9000), (input_x, -10000));
            } else {
                track(front, (input_x, knee), (input_x, -10000));
            }
            track(back, (land_x, 1200), (land_x, 6000));
        }
        let pairs = vec![
            json!({"name":"input","positive":"a","negative":"b"}),
            json!({"name":"output","positive":"c","negative":"d"}),
        ];
        (
            json!({"objects":objects,"rules":{"clearance":150_000}}),
            pairs,
            BTreeSet::from(["A".into(), "B".into()]),
        )
    }

    #[test]
    fn shared_corridor_is_independent_of_orientation_names_and_segment_count() {
        for sign in [-1, 1] {
            for (u, v) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let frame = Frame {
                    x: (u, v),
                    y: (sign * v, -sign * u),
                };
                let (data, pairs, movable) = fixture(frame);
                let found = proposals(&data, &pairs, &movable, None, 3);
                assert_eq!(found.len(), 3);
                assert_eq!(found[0]["updates"], json!([]));
                assert_ne!(found[1]["updates"], found[2]["updates"]);
                assert_eq!(items(&found[1]["updates"]).len(), 2);
                for patch in &found {
                    let added = items(&patch["add"]);
                    let nets: BTreeSet<_> =
                        added.iter().map(|o| o["net"].as_str().unwrap()).collect();
                    assert_eq!(
                        nets.len(),
                        if patch["updates"] == json!([]) { 2 } else { 4 }
                    );
                    for o in added {
                        let [a, b] = line(o).unwrap();
                        assert!(a.0 == b.0 || a.1 == b.1 || a.0.abs_diff(b.0) == a.1.abs_diff(b.1));
                        assert_eq!(o["layer"], "B.Cu");
                        assert_eq!(o["width"], 200_000);
                    }
                }
            }
        }
    }

    #[test]
    fn align_series_lands_even_without_an_existing_parallel_trunk() {
        for frame in [
            Frame {
                x: (1, 0),
                y: (0, 1),
            },
            Frame {
                x: (0, -1),
                y: (-1, 0),
            },
        ] {
            let (mut data, mut pairs, movable) = fixture(frame);
            let objects = data["objects"].as_array_mut().unwrap();
            objects.retain(|o| o["type"] != "track");
            for o in objects.iter_mut().filter(|o| o["type"] == "pad") {
                o["shape"] = json!("rect");
                o["mount"] = json!("smd");
            }
            let rotation = if frame.x.0 == 0 { 90 } else { 0 };
            // Keep both original inputs far apart. The two output lands
            // turn by 90 degrees with respect to the row of series parts.
            for (net, from, to, wide) in [
                ("a", (375, -250), (375, -10250), false),
                ("b", (1975, -250), (1975, -10250), false),
                ("c", (375, 950), (375, 5750), true),
                ("d", (1975, 950), (375, 7000), true),
            ] {
                let (x, y) = frame.world((from.0 * 1000, from.1 * 1000));
                let (x2, y2) = frame.world((to.0 * 1000, to.1 * 1000));
                let w = if wide { 1_500_000 } else { 600_000 };
                objects.push(
                    json!({"id":format!("{net}-pad"),"type":"pad","shape":"rect",
                    "mount":"smd","net":net,"w":w,"h":900_000,"layer":"B.Cu",
                    "x":x2,"y":y2,"rotation":rotation}),
                );
                objects.push(json!({"id":format!("{net}-line"),"type":"track","net":net,
                    "width":200_000,"layer":"B.Cu","x":x,"y":y,"x2":x2,"y2":y2}));
            }
            for rule in &mut pairs {
                rule["max_gap"] = json!(250_000);
            }
            let drafts = proposals(&data, &pairs, &movable, None, 3);
            assert!(!drafts.is_empty());
            let draft = &drafts[0];
            assert_eq!(items(&draft["updates"]).len(), 2);
            assert_eq!(items(&draft["remove_ids"]).len(), 4);
            let traces = items(&draft["add"]);
            for o in traces {
                let [a, b] = line(o).unwrap();
                assert!(a.0 == b.0 || a.1 == b.1 || (a.0 - b.0).abs() == (a.1 - b.1).abs());
                assert_eq!(o["width"], 200_000);
            }
            let lanes = ["c", "d"].map(|n| {
                let [a, b] = traces
                    .iter()
                    .filter(|o| o["net"] == n)
                    .map(|o| line(o).unwrap().map(|p| frame.local(p)))
                    .max_by_key(|[a, b]| a.1.abs_diff(b.1))
                    .unwrap();
                assert_eq!(a.0, b.0);
                assert!(a.1.max(b.1) >= 5_750_000 && a.1.min(b.1) <= 1_140_000);
                a.0
            });
            assert!((350_000..=450_000).contains(&(lanes[1] - lanes[0])));
            assert_eq!(traces.iter().filter(|t| t["net"] == "c").count(), 1);
            data["objects"][0]["locked"] = json!(true);
            assert!(proposals(&data, &pairs, &movable, None, 3).is_empty());
        }
    }

    #[test]
    fn staggered_sink_retains_existing_escape_and_respects_minimum_gap() {
        let (mut data, mut pairs, movable) = fixture(Frame {
            x: (1, 0),
            y: (0, 1),
        });
        // The far pin extends beyond the near pin with an extra diagonal.
        // Its escape must survive arbitrary changes to the approach route.
        data["objects"].as_array_mut().unwrap().push(json!({
            "id":"tail","type":"track","net":"d","width":200_000,"layer":"B.Cu",
            "x":1_975_000,"y":5_750_000,"x2":975_000,"y2":6_750_000
        }));
        // Give the far leg enough room to converge onto its existing lane.
        let far = data["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["net"] == "d" && o["type"] == "track")
            .unwrap();
        far["y"] = json!(2_950_000);
        data["objects"].as_array_mut().unwrap().push(json!({
            "id":"launch","type":"track","net":"d","width":200_000,"layer":"B.Cu",
            "x":1_975_000,"y":950_000,"x2":1_975_000,"y2":2_950_000
        }));
        let found = proposals(&data, &pairs, &movable, None, 2);
        assert_eq!(found.len(), 2);
        let removed = items(&found[1]["remove_ids"]);
        assert!(removed.contains(&json!("launch")));
        assert!(!removed.contains(&json!("tail")));
        pairs[0]["min_gap"] = json!(210_000);
        assert!(proposals(&data, &pairs, &movable, None, 2).is_empty());
    }

    #[test]
    fn respects_scope_lock_and_via_boundaries() {
        let (mut data, pairs, movable) = fixture(Frame {
            x: (1, 0),
            y: (0, 1),
        });
        let input = BTreeSet::from(["a".into(), "b".into()]);
        let only = proposals(&data, &pairs, &movable, Some(&input), 3);
        assert_eq!(only.len(), 1);
        assert_eq!(only, proposals(&data, &pairs, &BTreeSet::new(), None, 3));
        assert!(proposals(&data, &pairs, &movable, None, 0).is_empty());
        assert!(proposals(&data, &pairs, &movable, Some(&BTreeSet::new()), 3).is_empty());
        data["objects"][3]["locked"] = json!(true);
        assert!(proposals(&data, &pairs, &movable, None, 3).is_empty());
        data["objects"][3]["locked"] = json!(false);
        let t = &data["objects"][3];
        let via = json!({"type":"via","net":"a","x":t["x2"],"y":t["y2"]});
        data["objects"].as_array_mut().unwrap().push(via);
        assert!(proposals(&data, &pairs, &movable, None, 3).is_empty());
    }
}
