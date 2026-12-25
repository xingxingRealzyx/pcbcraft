//! Measure copper geometry, not propagation delay. Parallel projections and
//! reference-plane coverage are unions of intervals on each trace. No sampling
//! step can accidentally skip a narrow split between filled copper polygons.
pub(in crate::design) mod channel;
mod regions;
mod return_topology;
use super::{Value, end, json, layer, n, rows, xy};
use crate::design::stackup;
use std::collections::HashMap;
type P = [f64; 2];
type Span = (f64, f64);
fn pos(p: [i64; 2]) -> P {
    [p[0] as f64, p[1] as f64]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn length(a: P) -> f64 {
    a[0].hypot(a[1])
}
struct Trace<'a> {
    object: &'a Value,
    a: P,
    b: P,
    dir: P,
    len: f64,
    width: f64,
}
impl<'a> Trace<'a> {
    fn from(o: &'a Value) -> Option<Self> {
        if o.get("pts").is_some() || o.get("mid_x").is_some() {
            return None;
        }
        Self::segment(o, xy(o), end(o))
    }
    fn segment(o: &'a Value, start: [i64; 2], stop: [i64; 2]) -> Option<Self> {
        let a = pos(start);
        let b = pos(stop);
        let v = sub(b, a);
        let len = length(v);
        if len == 0. {
            return None;
        }
        Some(Self {
            object: o,
            a,
            b,
            dir: [v[0] / len, v[1] / len],
            len,
            width: n(o, "width", 250_000) as f64,
        })
    }
    fn coupled(&self, other: &Self, gap: f64) -> Option<Span> {
        if layer(self.object) != layer(other.object) || cross(self.dir, other.dir).abs() > 1e-10 {
            return None;
        }
        let offset = sub(other.a, self.a);
        let distance = cross(offset, self.dir).abs() - (self.width + other.width) * 0.5;
        // On a 45° pair, parallel lines on the integer-nm lattice are
        // spaced 1/√2 nm apart. Count the first representable offset at
        // or above the requested limit, never the following one. This
        // affects coupling coverage only, not the copper clearance check.
        let limit = if (self.dir[0].abs() - self.dir[1].abs()).abs() < f64::EPSILON {
            let radii = (self.width + other.width) * 0.5;
            ((gap + radii) * std::f64::consts::SQRT_2).ceil() * std::f64::consts::FRAC_1_SQRT_2
                - radii
        } else {
            gap
        };
        if distance > limit + 1e-6 {
            return None;
        }
        let x = dot(offset, self.dir);
        let y = dot(sub(other.b, self.a), self.dir);
        let a = x.min(y).max(0.);
        let b = x.max(y).min(self.len);
        (b > a).then_some((a, b))
    }
    fn coverage(&self, t: &Triangle) -> Option<Span> {
        if (0..2)
            .any(|i| self.a[i].max(self.b[i]) < t.min[i] || self.a[i].min(self.b[i]) > t.max[i])
        {
            return None;
        }
        let mut lo = 0.0_f64;
        let mut hi = self.len;
        for j in 0..3 {
            let origin = t.p[j];
            let edge = sub(t.p[(j + 1) % 3], origin);
            let h = cross(edge, sub(self.a, origin));
            let k = cross(edge, self.dir);
            if k.abs() < 1e-8 {
                if h < 0. {
                    return None;
                }
            } else if k > 0. {
                lo = lo.max(-h / k);
            } else {
                hi = hi.min(-h / k);
            }
            if hi <= lo {
                return None;
            }
        }
        Some((lo, hi))
    }
}
struct Triangle {
    p: [P; 3],
    min: P,
    max: P,
}
impl Triangle {
    fn parse(poly: &Value) -> Option<Self> {
        let mut p = [[0.; 2]; 3];
        if poly.as_array()?.len() != 3 {
            return None;
        }
        for (i, a) in p.iter_mut().enumerate() {
            *a = [poly[i][0].as_i64()? as f64, poly[i][1].as_i64()? as f64];
        }
        let area = cross(sub(p[1], p[0]), sub(p[2], p[0]));
        if area == 0. {
            return None;
        }
        if area < 0. {
            p.swap(1, 2);
        }
        let min = std::array::from_fn(|i| p[0][i].min(p[1][i]).min(p[2][i]));
        let max = std::array::from_fn(|i| p[0][i].max(p[1][i]).max(p[2][i]));
        Some(Self { p, min, max })
    }
}
// Use the same interval union for numerical totals and localization. Keep
// bounded evidence in diagnostics without truncating the measured length.
#[derive(Default)]
struct Missing {
    bands: regions::Bands,
    lengths: [f64; 4],
    spans: Vec<Value>,
    count: usize,
}
impl Missing {
    fn push(&mut self, t: &Trace<'_>, lo: f64, hi: f64, reference: Option<&str>) {
        if hi - lo <= 0.5 {
            return;
        }
        if reference.is_some() {
            self.part(t, lo, hi, reference, None);
        } else {
            for (start, stop, kind) in self.bands.split(lo, hi) {
                self.lengths[kind] += stop - start;
                if stop - start > 0.5 {
                    self.part(t, start, stop, None, Some(regions::NAMES[kind]));
                }
            }
        }
    }
    fn part(
        &mut self,
        t: &Trace<'_>,
        lo: f64,
        hi: f64,
        reference: Option<&str>,
        region: Option<&str>,
    ) {
        self.count += 1;
        if self.spans.len() >= 64 {
            return;
        }
        let point = |d: f64| [0, 1].map(|k| (t.a[k] + t.dir[k] * d).round() as i64);
        let mut row = json!({"object_id":t.object["id"],"layer":layer(t.object),
            "length_nm":(hi-lo).round() as i64, "locations_nm":[point(lo),point(hi)]});
        if let Some(side) = reference {
            row["reference_layer"] = json!(side);
        }
        if let Some(name) = region {
            row["region"] = json!(name);
        }
        self.spans.push(row);
    }
    fn localize(&self, mut issue: Value, net: &str) -> Value {
        issue["net"] = json!(net);
        if let Some(span) = self.spans.first() {
            issue["object_id"] = span["object_id"].clone();
            issue["span_nm"] = span["locations_nm"].clone();
        }
        issue
    }
    fn record(self, info: &mut Value, key: &str, total: i64) {
        if key == "uncoupled" {
            info["uncoupled_by_region_nm"] = regions::totals(self.lengths, total);
        }
        info[format!("{key}_nm")] = json!(total);
        info[format!("{key}_spans")] = Value::Array(self.spans);
        info[format!("{key}_span_count")] = json!(self.count);
    }
}
fn covered(
    mut hits: Vec<Span>,
    trace: &Trace<'_>,
    missing: &mut Missing,
    side: Option<&str>,
) -> f64 {
    hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut stop: f64 = 0.;
    let mut sum = 0.;
    for (a, b) in hits {
        missing.push(trace, stop, a, side);
        sum += (b - a.max(stop)).max(0.);
        stop = stop.max(b);
    }
    missing.push(trace, stop, trace.len, side);
    sum
}
fn warning(code: &str, pair: &Value, o: Option<&Value>, msg: &str, actual: f64) -> Value {
    json!({"severity":"warning","code":code,"message":msg,"pair":pair["name"],"object_id":o.map(|v|&v["id"]),"actual_nm":actual.round() as i64})
}
fn mm(x: f64) -> String {
    format!("{:.4} mm", x / 1e6)
}

fn uncoupled_length(
    data: &Value,
    p: &Value,
    net: &str,
    traces: &[Trace<'_>],
    other: &[Trace<'_>],
    out: &mut Vec<Value>,
) -> Option<(i64, Missing)> {
    let gap = p["max_gap"].as_i64()?;
    let mut gaps = Missing::default();
    let name = p["name"].as_str().unwrap_or_default();
    let mut total: f64 = 0.;
    let mut first = None;
    let map = regions::Map::new(data, p, net, traces);
    for (index, t) in traces.iter().enumerate() {
        gaps.bands = map.bands(t, index);
        let hits = other
            .iter()
            .filter_map(|v| t.coupled(v, gap as f64))
            .collect();
        let missing = (t.len - covered(hits, t, &mut gaps, None)).max(0.);
        if missing > 0.5 {
            first.get_or_insert(t.object);
        }
        total += missing;
    }
    let limit = n(p, "max_uncoupled", 0);
    if total.round() > limit as f64 {
        out.push(gaps.localize(
            warning(
                "PAIR_UNCOUPLED",
                p,
                first,
                &format!(
                    "{name} · {net} 有 {} 无同层平行配对，允许 {}，最大边距 {}",
                    mm(total),
                    mm(limit as f64),
                    mm(gap as f64)
                ),
                total,
            ),
            net,
        ));
    }
    Some((total.round() as i64, gaps))
}

/// Nearest filled reference by physical separation. Designating a layer as
/// ground does not add copper. Where a model needs an ideal image anyway, its
/// fallback plane is marked separately from an actual filled zone.
pub(super) struct References {
    pub(super) layers: Vec<String>,
    pub(super) depths: Vec<i64>,
    pub(super) plane: Vec<Option<usize>>,
    pub(super) filled: Vec<bool>,
}
impl References {
    pub(super) fn new(data: &Value, net: &str) -> Self {
        let layers = stackup::names(data);
        let depths = stackup::positions_nm(data, &layers);
        let mut filled = vec![false; layers.len()];
        let mut ground = vec![false; layers.len()];
        for zone in rows(data).filter(|o| {
            super::is_plane(o)
                && o["net"] == net
                && o["filled"] != false
                && o["filled_polygons"]
                    .as_array()
                    .is_some_and(|a| !a.is_empty())
        }) {
            if let Some(i) = stackup::index(layer(zone), &layers) {
                filled[i] = true;
            }
        }
        for l in data["layers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|l| l["role"] == "ground")
        {
            if let Some(i) = l["name"].as_str().and_then(|s| stackup::index(s, &layers)) {
                ground[i] = true;
            }
        }
        let plane = (0..layers.len())
            .map(|i| {
                (0..layers.len()).filter(|&j| i != j).min_by_key(|&j| {
                    (
                        !filled[j],
                        !ground[j] && !filled[j],
                        depths[i].abs_diff(depths[j]),
                    )
                })
            })
            .collect();
        Self {
            layers,
            depths,
            plane,
            filled,
        }
    }
    pub(super) fn at_mm(&self, z: f64) -> Option<usize> {
        self.depths
            .iter()
            .position(|&d| (d as f64 / 1e6 + z).abs() < 1e-9)
    }
    fn face(&self, o: &Value) -> Option<&str> {
        let index = stackup::index(layer(o), &self.layers)?;
        Some(&self.layers[self.plane[index]?])
    }
}
type Planes<'a> = HashMap<(&'a str, String), Vec<Triangle>>;
fn triangles(data: &Value, reference: &str, side: &str) -> Vec<Triangle> {
    rows(data)
        .filter(|o| {
            super::is_plane(o) && o["filled"] != false && layer(o) == side && o["net"] == reference
        })
        .flat_map(|o| o["filled_polygons"].as_array().into_iter().flatten())
        .filter_map(Triangle::parse)
        .collect()
}

// Unlike a reference projection, a conductive chord must stay on explicit
// same-net fill and cannot cross the bore of a third via or drilled pad.
pub(super) fn filled_chord(
    data: &Value,
    net: &str,
    side: &str,
) -> impl Fn([i64; 2], [i64; 2]) -> bool + use<> {
    let plane: Vec<_> = rows(data)
        .filter(|o| {
            super::is_plane(o) && o["filled"] == true && layer(o) == side && o["net"] == net
        })
        .flat_map(|o| o["filled_polygons"].as_array().into_iter().flatten())
        .filter_map(Triangle::parse)
        .collect();
    let bores: Vec<_> = rows(data)
        .filter(|o| {
            matches!(o["type"].as_str(), Some("via" | "pad"))
                && n(o, "drill", 0) > 0
                && super::routing::on_layer(o, side)
        })
        .map(|o| {
            // Bound oblong holes by their outer diameter, irrespective of rotation.
            let diameter = n(o, "drill", 0)
                .max(n(o, "drill_x", 0))
                .max(n(o, "drill_y", 0));
            (xy(o), diameter as f64 / 2.)
        })
        .collect();
    move |a, b| {
        let Some(trace) = Trace::segment(&Value::Null, a, b) else {
            return false;
        };
        if bores.iter().any(|&(p, r)| {
            if p == a || p == b {
                return false;
            }
            let delta = sub(pos(p), trace.a);
            let at = dot(delta, trace.dir).clamp(0., trace.len);
            length(sub(delta, trace.dir.map(|v| v * at))) <= r
        }) {
            return false;
        }
        let hits = plane.iter().filter_map(|t| trace.coverage(t)).collect();
        (trace.len - covered(hits, &trace, &mut Missing::default(), None)) < 0.5
    }
}

// Project candidate centerlines on an existing plane for search only. The
// final trial has to measure the refilled board again.
pub(in crate::design) fn plane_cost(
    data: &Value,
    reference: &str,
    side: &str,
) -> impl Fn(&[Value]) -> Option<i64> + use<> {
    let plane = triangles(data, reference, side);
    move |lines| {
        if plane.is_empty() {
            return None;
        }
        let mut missing = 0.;
        for line in lines {
            let trace = Trace::from(line)?;
            let hits = plane.iter().filter_map(|t| trace.coverage(t)).collect();
            missing += (trace.len - covered(hits, &trace, &mut Missing::default(), None)).max(0.);
        }
        Some(missing.round() as i64)
    }
}

fn inspect_reference<'a>(
    data: &Value,
    p: &'a Value,
    net: &str,
    traces: &[Trace<'_>],
    planes: &mut Planes<'a>,
    info: &mut Value,
    out: &mut Vec<Value>,
) {
    let Some(reference) = p["reference_net"].as_str() else {
        return;
    };
    let mut gaps = Missing::default();
    let name = p["name"].as_str().unwrap_or_default();
    let mut total: f64 = 0.;
    let mut first = None;
    let mut absent = false;
    let refs = References::new(data, reference);
    for t in traces {
        let side = refs.face(t.object).unwrap_or_default();
        let plane = planes
            .entry((reference, side.to_owned()))
            .or_insert_with(|| triangles(data, reference, side));
        absent |= plane.is_empty();
        let hits = plane.iter().filter_map(|t2| t.coverage(t2)).collect();
        let missing = (t.len - covered(hits, t, &mut gaps, Some(side))).max(0.);
        if missing > 0.5 {
            first.get_or_insert(t.object);
        }
        total += missing;
    }
    let mut issue = None;
    if total.round() > 0. {
        let msg = if absent {
            format!("{name} · {net} 邻近层缺少已填充的 {reference} 参考铜区，请复查回流")
        } else {
            format!(
                "{name} · {net} 有 {} 中心线投影未被所选参考层的 {reference} 铜区覆盖，请复查回流",
                mm(total)
            )
        };
        issue = Some(gaps.localize(warning("RETURN_PATH", p, first, &msg, total), net));
    }
    gaps.record(info, "unreferenced", total.round() as i64);
    let terminal_only = return_topology::analyze(data, net, reference, info);
    if let Some(mut issue) = issue {
        if !absent && terminal_only {
            issue["code"] = json!("TERMINAL_CLEARANCE");
            issue["severity"] = json!("info");
            issue["message"] = json!(format!(
                "{name} · {net} 的 {} 参考层缺口均位于镀通孔终端的反焊盘内",
                mm(total)
            ));
        }
        out.push(issue);
    }
}

// Only a known set of paired endpoints on two connected, solver-supported
// trees can defer skew assessment to explicit SI. This is not SI evidence.
fn branch_scope<'a>(
    data: &Value,
    conn: &Value,
    nets: [&str; 2],
    branches: &'a [Value],
) -> Option<&'a Value> {
    let task = branches
        .iter()
        .find(|t| t["nets"][0] == nets[0] && t["nets"][1] == nets[1])?;
    let connected = conn["nets"].as_array()?;
    for (net, key) in nets.into_iter().zip(["positive_id", "negative_id"]) {
        let from = task["common_terminal"][key].as_str()?;
        let to = task["terminals"][0][key].as_str()?;
        if !connected
            .iter()
            .any(|c| c["name"] == net && c["component_count"] == 1)
            || !super::si::supports_tree(data, net, from, to)
        {
            return None;
        }
    }
    Some(task)
}

fn topology_note(pair: &Value, line: &Value, skew: f64, task: Option<&Value>) -> Value {
    let name = pair["name"].as_str().unwrap_or_default();
    let message = if task.is_some() {
        format!(
            "{name} 已连通，分支总铜长差 {} 仅供参考，需按各组端点进行 SI 评估",
            mm(skew)
        )
    } else {
        format!(
            "{name} 包含分支、断点或复杂走线，铜长差 {} 仅供参考，需按端点复核",
            mm(skew)
        )
    };
    let mut issue = warning("PAIR_TOPOLOGY", pair, Some(line), &message, skew);
    if let Some(task) = task {
        issue["severity"] = json!("info");
        issue["si_status"] = json!("required");
        issue["si_scope"] = json!({"id":task["id"], "nets":task["nets"],
            "common_terminal":task["common_terminal"], "terminals":task["terminals"]});
    }
    issue
}

pub(super) fn inspect(data: &Value, conn: &Value, out: &mut Vec<Value>) -> Vec<Value> {
    let mut reports = vec![];
    let Some(pairs) = data["rules"]["differential_pairs"]
        .as_array()
        .filter(|p| !p.is_empty())
    else {
        return reports;
    };
    let branches = std::cell::LazyCell::new(|| {
        crate::design::workflow::simulation::branch_tasks(data, pairs, &[])
    });
    let totals = super::quality::unique_lengths(data);
    let mut planes: Planes<'_> = HashMap::new();
    for p in pairs {
        let name = p["name"].as_str().unwrap_or_default();
        let nets = [
            p["positive"].as_str().unwrap_or_default(),
            p["negative"].as_str().unwrap_or_default(),
        ];
        let mut complex = false;
        let mut unsupported = false;
        let lines = nets.map(|net| {
            let mut nodes = HashMap::new();
            let mut tracks = vec![];
            let mut pads = 0;
            for o in rows(data).filter(|o| o["net"] == net) {
                if o["type"] == "pad" {
                    pads += 1;
                }
                if o["type"] == "track" {
                    if let Some(t) = Trace::from(o) {
                        for point in [xy(o), end(o)] {
                            *nodes.entry(point).or_insert(0) += 1;
                        }
                        tracks.push(t);
                    } else {
                        unsupported = true;
                    }
                }
            }
            complex |= unsupported
                || pads > 2
                || nodes.values().any(|&v| v > 2)
                || nodes.values().filter(|&&v| v == 1).count() != 2;
            tracks
        });
        let mut result = json!({"name":name,"basis":"unique_copper_length","complex_topology":complex,"nets":[]});
        let lengths = nets.map(|net| *totals.get(net).unwrap_or(&0.));
        if lines.iter().any(Vec::is_empty) {
            out.push(warning(
                "PAIR_INCOMPLETE",
                p,
                lines.iter().flatten().next().map(|t| t.object),
                &format!("{name} 缺少一侧的有效直线，无法完成差分检查"),
                0.,
            ));
            result["complete"] = json!(false);
            reports.push(result);
            continue;
        }
        result["complete"] = json!(true);
        let skew = (lengths[0] - lengths[1]).abs();
        result["length_delta_nm"] = json!(skew.round() as i64);
        if let Some(max) = p["max_skew"].as_i64() {
            if complex {
                let task = (conn["complete"] == true && !unsupported)
                    .then(|| branch_scope(data, conn, nets, &branches))
                    .flatten();
                out.push(topology_note(p, lines[0][0].object, skew, task));
            } else if skew.round() > max as f64 {
                out.push(warning(
                    "PAIR_SKEW",
                    p,
                    Some(lines[0][0].object),
                    &format!("{name} 两线铜长差 {}，超过 {}", mm(skew), mm(max as f64)),
                    skew,
                ));
            }
        }
        for i in 0..2 {
            let net = nets[i];
            let mut info = json!({"net":net,"length_nm":lengths[i].round() as i64});
            if let Some((total, gaps)) =
                uncoupled_length(data, p, net, &lines[i], &lines[1 - i], out)
            {
                gaps.record(&mut info, "uncoupled", total);
            }
            inspect_reference(data, p, net, &lines[i], &mut planes, &mut info, out);
            result["nets"].as_array_mut().unwrap().push(info);
        }
        reports.push(result);
    }
    reports
}

/// Exact gaps in the nearest filled reference zone. This projection is a geometric
/// risk indicator, not a prediction of return current.
pub(in crate::design) fn reference_gaps(
    data: &Value,
    reference: &str,
    nets: &std::collections::BTreeSet<&str>,
) -> Vec<Value> {
    let refs = References::new(data, reference);
    let mut planes: HashMap<&str, Vec<Triangle>> = HashMap::new();
    let mut gaps = vec![];
    for o in rows(data)
        .filter(|o| o["type"] == "track" && nets.contains(o["net"].as_str().unwrap_or_default()))
    {
        let Some(t) = Trace::from(o) else { continue };
        let face = refs.face(o).unwrap_or_default();
        let plane = planes
            .entry(face)
            .or_insert_with(|| triangles(data, reference, face));
        let mut spans: Vec<_> = plane.iter().filter_map(|v| t.coverage(v)).collect();
        spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let point = |d: f64| [0, 1].map(|k| (t.a[k] + t.dir[k] * d).round() as i64);
        let mut last = 0.;
        for (lo, hi) in spans.into_iter().chain(std::iter::once((t.len, t.len))) {
            if lo - last > 0.5 {
                gaps.push(json!({"net":o["net"],"object_id":o["id"],"layer":layer(o),"reference_layer":refs.face(o),"reference_net":reference,
                  "plane_missing":plane.is_empty(),"length_nm":(lo-last).round() as i64,"locations_nm":[point(last),point(lo)]}));
            }
            last = hi.max(last);
        }
    }
    gaps
}

#[cfg(test)]
mod coupling_grid {
    use super::*;

    #[test]
    fn only_first_representable_diagonal_spacing_counts() {
        let copper = json!({"layer":"F.Cu","width":200_000});
        let line = |offset: i64, d: i64| {
            Trace::segment(&copper, [0, offset], [3_000_000, offset + d]).unwrap()
        };
        let a = line(0, 3_000_000);
        assert!(a.coupled(&line(565_686, 3_000_000), 200_000.).is_some());
        assert!(a.coupled(&line(565_687, 3_000_000), 200_000.).is_none());
        assert!(line(0, 0).coupled(&line(400_001, 0), 200_000.).is_none());
    }
}
