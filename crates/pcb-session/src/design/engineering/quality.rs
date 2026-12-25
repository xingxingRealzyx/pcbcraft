//! Quality warnings complement electrical DRC. Keep cleanup independent of
//! display precision: use integer nanometres and exact interval unions.
use super::{Result, Value, end, geometry, items, json, layer, n, routing, rows, traces, xy};
use std::collections::{BTreeMap, HashSet};

type Point = [i64; 2];

fn distance(a: Point, b: Point) -> f64 {
    (a[0].abs_diff(b[0]) as f64).hypot(a[1].abs_diff(b[1]) as f64)
}

fn difference(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn cross(a: Point, b: Point) -> i128 {
    i128::from(a[0]) * i128::from(b[1]) - i128::from(a[1]) * i128::from(b[0])
}

fn dot(a: Point, b: Point) -> i128 {
    i128::from(a[0]) * i128::from(b[0]) + i128::from(a[1]) * i128::from(b[1])
}

#[derive(PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
struct Line<'a> {
    net: &'a str,
    layer: &'a str,
    direction: Point,
    offset: i128,
}

#[derive(Clone, Copy)]
struct Span {
    start: Point,
    stop: Point,
    index: usize,
    width: i64,
}

type Lines<'a> = BTreeMap<Line<'a>, Vec<Span>>;

fn in_range(p: Point) -> bool {
    p.iter().all(|v| v.unsigned_abs() <= 2_000_000_000)
}

// For a non-zero line, lexicographic point order is a monotone parameter.
// Dividing by the GCD makes a segment and its reversed subsegments share
// exactly the same line key, even for slopes outside the 45° grid.
fn line(o: &Value, index: usize) -> Option<(Line<'_>, Span)> {
    let (a, b) = (xy(o), end(o));
    if a == b
        || !in_range(a)
        || !in_range(b)
        || o.get("pts").is_some()
        || o.get("mid_x").is_some()
        || o.get("mid_y").is_some()
    {
        return None;
    }
    let (start, stop) = (a.min(b), a.max(b));
    let [dx, dy] = difference(stop, start);
    let (mut divisor, mut remainder) = (dx.abs(), dy.abs());
    while remainder != 0 {
        (divisor, remainder) = (remainder, divisor % remainder);
    }
    let direction = [dx / divisor, dy / divisor];
    let key = Line {
        net: o["net"].as_str().unwrap_or_default(),
        layer: layer(o),
        direction,
        offset: cross(direction, start),
    };
    Some((
        key,
        Span {
            start,
            stop,
            index,
            width: n(o, "width", 250_000),
        },
    ))
}

fn collect_lines<'a>(data: &'a Value, mut fallback: impl FnMut(&'a Value)) -> Lines<'a> {
    let mut by_line = BTreeMap::new();
    for (index, o) in rows(data).enumerate().filter(|(_, o)| o["type"] == "track") {
        if let Some((key, span)) = line(o, index).filter(|(key, _)| !key.net.is_empty()) {
            by_line.entry(key).or_insert_with(Vec::new).push(span);
        } else {
            fallback(o);
        }
    }
    for spans in by_line.values_mut() {
        spans.sort_by_key(|s| (s.start, std::cmp::Reverse(s.stop), s.index));
    }
    by_line
}

type Centerlines<'a> = BTreeMap<&'a str, Vec<(&'a str, Point, Point)>>;

/// Canonical straight copper intervals. An endpoint shared by adjacent or
/// overlapping collinear segments cannot create another routing alternative.
pub(in crate::design) fn centerlines(data: &Value) -> Centerlines<'_> {
    let mut result = Centerlines::new();
    for (line, spans) in collect_lines(data, |_| {}) {
        let intervals = result.entry(line.net).or_default();
        let mut start = spans[0].start;
        let mut stop = spans[0].stop;
        for span in spans.into_iter().skip(1) {
            if span.start > stop {
                intervals.push((line.layer, start, stop));
                start = span.start;
            }
            stop = stop.max(span.stop);
        }
        intervals.push((line.layer, start, stop));
    }
    result
}

/// Total routed centerline per net. Exact duplicates on one layer count
/// once, including partial overlaps. Keep legacy path lengths for curves.
pub(super) fn unique_lengths(data: &Value) -> BTreeMap<&str, f64> {
    let mut totals = BTreeMap::new();
    let lines = collect_lines(data, |o| {
        let pts: Vec<_> = o["pts"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some([p[0].as_i64()?, p[1].as_i64()?]))
            .collect();
        let len = if pts.len() < 2 {
            distance(xy(o), end(o))
        } else {
            pts.windows(2).map(|p| distance(p[0], p[1])).sum()
        };
        *totals
            .entry(o["net"].as_str().unwrap_or_default())
            .or_default() += len;
    });
    for (key, spans) in lines {
        let total = totals.entry(key.net).or_default();
        let mut stop = spans[0].start;
        for s in spans {
            if s.stop > stop {
                *total += distance(stop.max(s.start), s.stop);
                stop = s.stop;
            }
        }
    }
    totals
}

fn warning(o: &Value, other: Option<&Value>, code: &str, msg: &str, length: f64) -> Value {
    let net = o["net"].as_str().unwrap_or_default();
    let mut out = json!({"code":code,"severity":"warning","object_id":o["id"],"net":net,
        "message":format!("{net} {msg}（{:.4} mm）",length/1e6),"actual_nm":length.round() as i64});
    if let Some(second) = other {
        out["related_id"] = second["id"].clone();
    }
    out
}

impl Span {
    fn direction(self) -> Point {
        difference(self.stop, self.start)
    }
    fn length(self) -> f64 {
        distance(self.start, self.stop)
    }
    fn contains(self, point: Point) -> bool {
        self.start <= point
            && point <= self.stop
            && cross(self.direction(), difference(point, self.start)) == 0
    }
    fn other(self, p: Point) -> Point {
        if p == self.start {
            self.stop
        } else {
            self.start
        }
    }
    fn bounds(self, k: usize) -> (i64, i64) {
        let margin = self.width / 2 + 1;
        (
            self.start[k].min(self.stop[k]).saturating_sub(margin),
            self.start[k].max(self.stop[k]).saturating_add(margin),
        )
    }
}

// Only inspect side-by-side runs. End-cap gaps and crossing or touching
// centerlines belong to junctions. A slope difference above 5° is a bend.
fn narrow_gap(a: Span, b: Span, limit: i64) -> Option<f64> {
    let (first, second) = (a.direction(), b.direction());
    let (sin, cos) = (cross(first, second).abs(), dot(first, second).abs());
    if cos == 0 || sin as f64 > cos as f64 * 5.0_f64.to_radians().tan() {
        return None;
    }
    let mut spacing = f64::INFINITY;
    for (s, t) in [(a, b), (b, a)] {
        let direction = s.direction();
        let len_sq = dot(direction, direction);
        let delta = [t.start, t.stop].map(|p| difference(p, s.start));
        let [left, right] = delta.map(|w| dot(direction, w));
        if left.max(right) <= 0 || left.min(right) >= len_sq {
            return None;
        }
        let [p, q] = delta.map(|w| cross(direction, w));
        if p.signum() != q.signum() {
            return None;
        }
        for (pos, h) in [(left, p), (right, q)] {
            if (0..=len_sq).contains(&pos) {
                spacing = spacing.min(h.abs() as f64 / s.length());
            }
        }
    }
    let gap = spacing - (a.width as f64).midpoint(b.width as f64);
    (gap > 1e-6 && gap < limit as f64 - 1e-6).then_some(gap)
}

fn acute(a: Span, b: Span) -> bool {
    if cross(a.direction(), b.direction()) == 0 {
        return false;
    }
    // Check both end-to-end corners and a branch landing on a trace interior.
    [(a, b), (b, a)].into_iter().any(|(s, t)| {
        [s.start, s.stop].into_iter().any(|p| {
            t.contains(p)
                && [t.start, t.stop]
                    .into_iter()
                    .any(|q| dot(difference(s.other(p), p), difference(q, p)) > 0)
        })
    })
}

fn inspect_pairs(xs: &[Value], face: &mut [Span], rules: &Value, issues: &mut Vec<Value>) {
    let minimum = n(rules, "min_segment_length", 0);
    let gap = n(rules, "same_net_clearance", 0);
    let corners = rules["avoid_acute_angles"] == true;
    if minimum == 0 && gap == 0 && !corners {
        return;
    }
    face.sort_by_key(|s| s.bounds(0).0);
    for (i, &s) in face.iter().enumerate() {
        let o = &xs[s.index];
        if s.length() < minimum as f64 {
            let mut issue = warning(o, None, "SHORT_SEGMENT", "线段长度小于设定下限", s.length());
            issue["required_nm"] = json!(minimum);
            issues.push(issue);
        }
        if gap == 0 && !corners {
            continue;
        }
        let (lo, hi) = s.bounds(1);
        for &t in &face[i + 1..] {
            if t.bounds(0).0 > s.bounds(0).1.saturating_add(gap) {
                break;
            }
            let (a, b) = t.bounds(1);
            if a > hi.saturating_add(gap) || lo > b.saturating_add(gap) {
                continue;
            }
            let other = &xs[t.index];
            if corners && acute(s, t) {
                issues.push(json!({"code":"ACUTE_ANGLE","severity":"warning","object_id":o["id"],"related_id":other["id"],
                    "net":o["net"],"message":format!("{} 走线交汇处存在小于 90° 的夹角",o["net"].as_str().unwrap_or_default())}));
            }
            if gap > 0
                && let Some(g) = narrow_gap(s, t, gap)
            {
                let mut issue = warning(
                    o,
                    Some(other),
                    "SAME_NET_CLEARANCE",
                    "同网并行走线之间存在窄缝",
                    g,
                );
                issue["required_nm"] = json!(gap);
                issues.push(issue);
            }
        }
    }
}

type Faces<'a> = BTreeMap<(&'a str, &'a str), Vec<Span>>;
fn faces<'a>(lines: &Lines<'a>) -> Faces<'a> {
    let mut faces = Faces::new();
    for (key, spans) in lines {
        faces
            .entry((key.net, key.layer))
            .or_default()
            .extend_from_slice(spans);
    }
    faces
}

fn overlaps(xs: &[Value], spans: &[Span], issues: &mut Vec<Value>) {
    let mut head = spans[0];
    for &next in &spans[1..] {
        if next.start < head.stop {
            let len = distance(next.start, next.stop.min(head.stop));
            issues.push(warning(
                &xs[next.index],
                Some(&xs[head.index]),
                "TRACK_OVERLAP",
                "同层同网走线中心线重叠",
                len,
            ));
        }
        if head.stop < next.stop {
            head = next;
        }
    }
}

// Limit loop candidates to very local shortcuts. Pours, paired signals,
// protected geometry, and junctions are never automatically thinned.
const LOCAL_NM: f64 = 2_000_000.;
#[derive(Clone)]
struct Candidate {
    net: String,
    remove: Vec<usize>,
    keep: Vec<usize>,
    ends: [Point; 2],
    length: f64,
}

fn via_loops(xs: &[Value], faces: &Faces<'_>) -> Vec<Candidate> {
    let mut result = vec![];
    let mut vias = BTreeMap::new();
    for (i, o) in xs.iter().enumerate().filter(|(_, o)| o["type"] == "via") {
        vias.entry((o["net"].as_str().unwrap_or_default(), xy(o)))
            .or_insert_with(Vec::new)
            .push(i);
    }
    let mut seen = HashSet::new();
    for (&(net, face), spans) in faces {
        let via = |p| {
            vias.get(&(net, p))?
                .iter()
                .copied()
                .find(|&i| routing::on_layer(&xs[i], face))
        };
        for &s in spans {
            let (Some(a), Some(b)) = (via(s.start), via(s.stop)) else {
                continue;
            };
            if s.length() > LOCAL_NM || seen.contains(&(a, b)) {
                continue;
            }
            let Some((others, t)) = faces.iter().find_map(|(&(n, l), others)| {
                if n != net
                    || l == face
                    || !routing::on_layer(&xs[a], l)
                    || !routing::on_layer(&xs[b], l)
                {
                    return None;
                }
                let t = others
                    .iter()
                    .find(|t| t.width == s.width && t.contains(s.start) && t.contains(s.stop))?;
                Some((others, t))
            }) else {
                continue;
            };
            let attached = |p| spans.iter().any(|t| t.index != s.index && t.contains(p));
            let (remove, keep) = if attached(s.start) && !attached(s.stop) {
                (b, a)
            } else {
                (a, b)
            };
            // Prefer the face on which a via has no further outgoing track.
            if attached(s.start)
                && attached(s.stop)
                && others
                    .iter()
                    .any(|t| t.start == s.start && t.stop == s.stop)
            {
                continue;
            }
            seen.insert((a, b));
            result.push(Candidate {
                net: net.into(),
                remove: vec![remove, s.index],
                keep: vec![keep, t.index],
                ends: [xy(&xs[keep]), xy(&xs[remove])],
                length: s.length(),
            });
        }
    }
    result
}

fn short_loops(faces: &Faces<'_>) -> Vec<Candidate> {
    let mut result = vec![];
    for (&(net, _), spans) in faces {
        let mut links: BTreeMap<Point, Vec<Span>> = BTreeMap::new();
        let mut paths = BTreeMap::new();
        for &s in spans {
            for p in [s.start, s.stop] {
                links.entry(p).or_default().push(s);
            }
            if s.length() <= LOCAL_NM {
                paths.insert(([s.start, s.stop], s.width), vec![s.index]);
            }
        }
        for (point, edges) in links {
            let [a, b] = edges.as_slice() else { continue };
            if a.width != b.width
                || a.length() + b.length() > LOCAL_NM
                || cross(a.direction(), b.direction()) == 0
            {
                continue;
            }
            let mut ends = [a.other(point), b.other(point)];
            ends.sort_unstable();
            let remove = vec![a.index, b.index];
            if let Some(keep) = paths.get(&(ends, a.width)) {
                result.push(Candidate {
                    net: net.into(),
                    remove,
                    keep: keep.clone(),
                    ends,
                    length: a.length() + b.length(),
                });
            } else {
                paths.insert((ends, a.width), remove);
            }
        }
    }
    result
}

pub(super) fn audit(data: &Value, issues: &mut Vec<Value>) {
    let Some(xs) = data["objects"].as_array() else {
        return;
    };
    let lines = collect_lines(data, |_| {});
    for spans in lines.values() {
        overlaps(xs, spans, issues);
    }
    let mut faces = faces(&lines);
    for face in faces.values_mut() {
        inspect_pairs(xs, face, &data["rules"], issues);
    }
    for c in via_loops(xs, &faces) {
        issues.push(warning(
            &xs[c.remove[0]],
            Some(&xs[c.keep[0]]),
            "VIA_LOOP",
            "相邻过孔在两层形成并行小回路，请复核过孔用途",
            c.length,
        ));
    }
    for c in short_loops(&faces) {
        issues.push(warning(
            &xs[c.remove[0]],
            Some(&xs[c.keep[0]]),
            "TRACK_LOOP",
            "同层存在局部走线回路，请复核支路",
            c.length,
        ));
    }
}

pub(super) fn editable(o: &Value) -> bool {
    o["locked"] != true
        && o.as_object().is_some_and(|map| {
            map.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "id" | "type"
                        | "net"
                        | "layer"
                        | "locked"
                        | "x"
                        | "y"
                        | "x2"
                        | "y2"
                        | "width"
                        | "diameter"
                        | "drill"
                        | "end_layer"
                        | "via_type"
                        | "layers"
                )
            })
        })
        && (o["type"] != "track" || o.get("layers").is_none())
}

fn selected(p: &Value) -> Result<Option<HashSet<&str>>> {
    p.get("nets")
        .map(|v| {
            v.as_array()
                .ok_or("nets 应为网络名称数组")?
                .iter()
                .map(|n| {
                    n.as_str()
                        .filter(|s| !s.trim().is_empty())
                        .ok_or_else(|| "网络名称不能为空".to_owned())
                })
                .collect()
        })
        .transpose()
}

fn change_ends(o: &mut Value, low: Point, high: Point) {
    let (a, b) = if xy(o) < end(o) {
        (low, high)
    } else {
        (high, low)
    };
    o["x"] = json!(a[0]);
    o["y"] = json!(a[1]);
    o["x2"] = json!(b[0]);
    o["y2"] = json!(b[1]);
}

fn chosen(filter: Option<&HashSet<&str>>, net: &str) -> bool {
    filter.is_none_or(|ns| ns.contains(net))
}

fn combine(data: &mut Value, filter: Option<&HashSet<&str>>) -> Result<usize> {
    let mut groups = vec![];
    for (key, spans) in collect_lines(data, |_| {}) {
        if !chosen(filter, key.net) {
            continue;
        }
        let mut widths = BTreeMap::new();
        for s in spans {
            widths.entry(s.width).or_insert_with(Vec::new).push(s);
        }
        groups.extend(widths.into_values().filter(|v| v.len() > 1));
    }
    let xs = items(data)?;
    let mut removed = HashSet::new();
    for spans in groups {
        let mut head = spans[0];
        for mut s in spans.into_iter().skip(1) {
            if head.stop < s.start {
                head = s;
                continue;
            }
            let a = &xs[head.index];
            let b = &xs[s.index];
            // Never turn an explicit junction into the interior of a segment.
            // The set of endpoints of a same-width union is a subset of the
            // original endpoints, so no rounding or new copper is involved.
            let tap = |p| {
                xs.iter().enumerate().any(|(i, o)| {
                    i != head.index
                        && i != s.index
                        && !removed.contains(&i)
                        && o["net"] == a["net"]
                        && match o["type"].as_str() {
                            Some("pad" | "via") => xy(o) == p && routing::on_layer(o, layer(a)),
                            Some("track") => layer(o) == layer(a) && (xy(o) == p || end(o) == p),
                            _ => false,
                        }
                })
            };
            if s.stop <= head.stop {
                if editable(b)
                    && (head.start < s.start && s.stop < head.stop
                        || !(s.start != head.start && tap(s.start)
                            || s.stop != head.stop && tap(s.stop)))
                {
                    removed.insert(s.index);
                } else if editable(a) && s.start == head.start && s.stop == head.stop {
                    removed.insert(head.index);
                    head = s;
                } else if editable(a) && s.start == head.start && head.stop > s.stop {
                    change_ends(&mut xs[head.index], s.stop, head.stop);
                    head.start = s.stop;
                } else if editable(a) && head.start < s.start && head.stop == s.stop {
                    change_ends(&mut xs[head.index], head.start, s.start);
                    head = s;
                }
                continue;
            }
            let head_tap = tap(head.stop);
            let next_tap = tap(s.start);
            if editable(a) && editable(b) && !head_tap && !next_tap {
                head.stop = s.stop;
                change_ends(&mut xs[head.index], head.start, head.stop);
                removed.insert(s.index);
            } else {
                if head.stop > s.start {
                    if editable(b) && !next_tap {
                        s.start = head.stop;
                        change_ends(&mut xs[s.index], s.start, s.stop);
                    } else if editable(a) && !head_tap {
                        change_ends(&mut xs[head.index], head.start, s.start);
                    }
                }
                head = s;
            }
        }
    }
    retain(xs, &removed);
    Ok(removed.len())
}

fn retain(xs: &mut Vec<Value>, removed: &HashSet<usize>) {
    let mut i = 0;
    xs.retain(|_| {
        i += 1;
        !removed.contains(&(i - 1))
    });
}

fn touches(a: &Value, b: &Value) -> bool {
    let (hits, unknown) = geometry::connectivity_contacts(&[a.clone(), b.clone()], &[]);
    !unknown.is_empty() || !hits.is_empty()
}

fn prunable(xs: &[Value], rules: &Value, c: &Candidate) -> bool {
    if rules["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|p| p["positive"] == c.net || p["negative"] == c.net)
    {
        return false;
    }
    if !c.remove.iter().chain(&c.keep).all(|&i| editable(&xs[i])) {
        return false;
    }
    let via = xs[c.remove[0]]["type"] == "via";
    let mut anchors = [false; 2];
    for (i, o) in xs.iter().enumerate().filter(|(_, o)| o["net"] == c.net) {
        if c.remove.contains(&i) || c.keep.contains(&i) {
            continue;
        }
        if super::is_plane(o) {
            return false;
        }
        if !matches!(o["type"].as_str(), Some("track" | "pad" | "via")) {
            continue;
        }
        if via && touches(&xs[c.remove[0]], o) {
            return false;
        }
        let mut at_end = false;
        for (j, p) in c.ends.iter().enumerate() {
            if (xy(o) == *p || (o["type"] == "track" && end(o) == *p))
                && c.keep.iter().chain(&c.remove).any(|&i| touches(&xs[i], o))
            {
                anchors[j] = true;
                at_end = true;
            }
        }
        if c.remove.iter().any(|&j| touches(&xs[j], o)) {
            if o["locked"] == true {
                return false;
            }
            if o["type"] == "pad" && c.keep.iter().any(|&j| touches(&xs[j], o)) {
                if let Some(p) = c.ends.iter().position(|&p| {
                    if o["shape"] == "polygon" {
                        return geometry::covers(o, p);
                    }
                    distance(xy(o), p) <= n(o, "w", 0).max(n(o, "h", 0)) as f64 * 0.5
                }) {
                    anchors[p] = true;
                    continue;
                }
            }
            if !at_end || o["type"] == "pad" {
                return false;
            }
        }
    }
    // Do not dismantle an isolated loop or a stitch. The surviving via must
    // have a real continuation, and the short branch no other attached copper.
    anchors[0] && (via || anchors[1])
}

fn prune(data: &mut Value, filter: Option<&HashSet<&str>>) -> Result<()> {
    let lines = collect_lines(data, |_| {});
    let faces = faces(&lines);
    let xs = data["objects"].as_array().ok_or("缺少图元")?;
    let mut reserved = HashSet::new();
    let mut removed = HashSet::new();
    for c in via_loops(xs, &faces).into_iter().chain(short_loops(&faces)) {
        if chosen(filter, &c.net)
            && c.keep
                .iter()
                .chain(&c.remove)
                .all(|i| !reserved.contains(i))
            && prunable(xs, &data["rules"], &c)
        {
            reserved.extend(c.remove.iter().chain(&c.keep).copied());
            removed.extend(c.remove);
        }
    }
    retain(items(data)?, &removed);
    Ok(())
}

fn warnings(data: &Value, filter: Option<&HashSet<&str>>) -> Vec<Value> {
    let mut issues = vec![];
    audit(data, &mut issues);
    issues.retain(|i| chosen(filter, i["net"].as_str().unwrap_or_default()));
    geometry::locate_diagnostics(data, &mut issues);
    issues
}

pub(super) fn cleanup(data: &mut Value, p: &Value) -> Result<Value> {
    traces::safe_coords(data)?;
    let filter = selected(p)?;
    let before = warnings(data, filter.as_ref());
    let original: Vec<_> = rows(data)
        .filter(|o| matches!(o["type"].as_str(), Some("track" | "via")))
        .cloned()
        .collect();
    let merged = combine(data, filter.as_ref())?;
    prune(data, filter.as_ref())?;
    let current: BTreeMap<_, _> = rows(data)
        .filter_map(|o| Some((o["id"].as_str()?, o)))
        .collect();
    let mut removed = vec![];
    let mut changed = vec![];
    let mut vias = 0;
    for o in &original {
        let id = o["id"].as_str().ok_or("图元缺少标识")?;
        if let Some(new) = current.get(id) {
            if *new != o {
                changed.push(id);
            }
        } else {
            removed.push(id);
            vias += usize::from(o["type"] == "via");
        }
    }
    Ok(
        json!({"removed_tracks":removed.len()-vias,"merged_tracks":merged,"removed_vias":vias,
        "removed_ids":removed,"changed_ids":changed,"before_diagnostics":before,"diagnostics":warnings(data,filter.as_ref())}),
    )
}
