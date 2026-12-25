//! Sensitivity to an *ideal* AC connection of nearer supply pours. The
//! nominal solution, return-path checks and acceptance limits are untouched.
//! All coverage is measured along the centreline of actual routed sections.
use super::super::{is_ground, is_plane, is_power_or_ground, layer};
use super::{
    Branches, Line, NM, Profiles, Result, Route, Section, Stack, Value, json, rows, stackup,
};
use std::collections::{BTreeMap, BTreeSet};

type Point = [f64; 2];
type Span = (f64, f64);
const EPS: f64 = 1e-9; // mm, only for floating point ties at common polygon edges.

#[derive(Default)]
pub(super) struct Stacks {
    pub(super) main: Vec<Stack>,
    pub(super) legs: Vec<Stack>,
}

struct Polygon {
    vertices: Vec<Point>,
    lo: Point,
    hi: Point,
}
impl Polygon {
    fn parse(raw: &Value) -> Option<Self> {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        let mut vertices = Vec::new();
        for p in raw.as_array()? {
            let q = [p[0].as_i64()? as f64, p[1].as_i64()? as f64];
            for i in 0..2 {
                lo[i] = lo[i].min(q[i]);
                hi[i] = hi[i].max(q[i]);
            }
            vertices.push(q);
        }
        let origin = *vertices.first()?;
        let area = vertices
            .windows(2)
            .map(|e| {
                (e[0][0] - origin[0]) * (e[1][1] - origin[1])
                    - (e[1][0] - origin[0]) * (e[0][1] - origin[1])
            })
            .sum::<f64>();
        (vertices.len() >= 3 && area != 0.).then_some(Self { vertices, lo, hi })
    }
    // Intersect the infinite line with a ring, then clip to the segment.
    // Half-open crossings support either winding and non-convex fills.
    // Include collinear edges so touching triangles never leave a slit.
    fn project(
        &self,
        start: Point,
        end: Point,
        length: f64,
        hits: &mut Vec<Span>,
        cuts: &mut Vec<f64>,
    ) {
        if (0..2).any(|i| start[i].max(end[i]) < self.lo[i] || start[i].min(end[i]) > self.hi[i]) {
            return;
        }
        let dx = end[0] - start[0];
        let dy = end[1] - start[1];
        let local = |p: Point| {
            let x = p[0] - start[0];
            let y = p[1] - start[1];
            ((x * dx + y * dy) / (length * NM * NM), dx * y - dy * x)
        };
        let mut add = |x: f64, y: f64| {
            let lo = x.min(y).max(0.);
            let hi = x.max(y).min(length);
            if hi > lo + EPS {
                hits.push((lo, hi));
            }
        };
        cuts.clear();
        let (mut x, mut y) = local(*self.vertices.last().unwrap());
        for &point in &self.vertices {
            let (u, v) = local(point);
            if y == 0. && v == 0. {
                add(x, u);
            } else if (y > 0.) != (v > 0.) {
                cuts.push(x + (u - x) * y / (y - v));
            }
            (x, y) = (u, v);
        }
        cuts.sort_unstable_by(f64::total_cmp);
        for pair in cuts.chunks_exact(2) {
            add(pair[0], pair[1]);
        }
    }
}

struct Plane<'a> {
    index: usize,
    net: &'a str,
    ground: bool,
    polygons: Vec<Polygon>,
    edges: usize,
}
impl Plane<'_> {
    fn coverage(&self, section: Section) -> Vec<Span> {
        let [x1, y1, _, x2, y2, _] = section.xyz;
        let start = [(x1 * NM).round(), (y1 * NM).round()];
        let end = [(x2 * NM).round(), (y2 * NM).round()];
        let length = section.length();
        let mut hits = Vec::new();
        let mut cuts = Vec::new();
        for poly in &self.polygons {
            poly.project(start, end, length, &mut hits, &mut cuts);
        }
        hits.sort_unstable_by(|start, end| start.0.total_cmp(&end.0));
        let mut intervals: Vec<Span> = vec![];
        for (from, to) in hits {
            if let Some(last) = intervals.last_mut()
                && last.1 + EPS >= from
            {
                last.1 = last.1.max(to);
            } else {
                intervals.push((from, to));
            }
        }
        intervals
    }
}

struct Survey<'a> {
    profiles: &'a Profiles,
    planes: Vec<Plane<'a>>,
    // Signal, route layer, index of the candidate pour.
    totals: BTreeMap<(&'a str, usize, usize), f64>,
    lengths: BTreeMap<(&'a str, usize), f64>,
    reasons: BTreeSet<String>,
    work: usize,
}

impl<'a> Survey<'a> {
    fn new(data: &'a Value, p: &Value, profiles: &'a Profiles, paths: [&Route; 2]) -> Self {
        let gnd = p["ground_net"].as_str().unwrap_or("GND");
        let refs = &profiles.refs;
        let mut candidates = BTreeMap::new();
        let mut reasons = BTreeSet::new();
        if gnd.trim().is_empty() || p["signal_net"] == gnd || p["negative_net"] == gnd {
            reasons.insert("指定地网络缺失或与信号网络重合".to_owned());
        }
        // Skip irrelevant copper, including large pours on the signal faces.
        let used: BTreeSet<_> = paths
            .iter()
            .flat_map(|r| {
                r.sections.iter().chain(
                    r.branches
                        .iter()
                        .flat_map(|b| b.legs.iter().map(|(_, _, s)| s)),
                )
            })
            .filter(|s| !s.via && s.width > 0.)
            .filter_map(|s| refs.at_mm(s.xyz[2]))
            .collect();
        for zone in rows(data).filter(|o| is_plane(o) && o["filled"] != false) {
            let Some(index) = stackup::index(layer(zone), &refs.layers) else {
                continue;
            };
            let Some(net) = zone["net"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            let ground = net == gnd;
            if !used.iter().any(|&i| {
                refs.plane[i].is_some_and(|j| {
                    refs.filled[j]
                        && if ground {
                            index == j
                        } else {
                            index != i
                                && refs.depths[i].abs_diff(refs.depths[index])
                                    < refs.depths[i].abs_diff(refs.depths[j])
                        }
                })
            }) {
                continue;
            }
            if !ground {
                if refs.layers.len() <= 2
                    || p["signal_net"] == net
                    || p["negative_net"] == net
                    || is_ground(data, net)
                    || matches!(net.to_ascii_uppercase().as_str(), "SW" | "LX")
                {
                    continue;
                }
                let power_layer = data["layers"].as_array().into_iter().flatten().any(|l| {
                    l["role"] == "power"
                        && l["name"]
                            .as_str()
                            .and_then(|n| stackup::index(n, &refs.layers))
                            == Some(index)
                });
                let power_net = data["nets"].as_array().into_iter().flatten().any(|n| {
                    n["name"] == net
                        && ["role", "kind", "type"]
                            .iter()
                            .any(|&key| matches!(n[key].as_str(), Some("power" | "supply")))
                });
                if !power_layer && !power_net && !is_power_or_ground(data, net) {
                    continue;
                }
            }
            let plane = candidates.entry((index, net)).or_insert_with(|| Plane {
                index,
                net,
                ground,
                polygons: vec![],
                edges: 0,
            });
            for raw in zone["filled_polygons"].as_array().into_iter().flatten() {
                if let Some(poly) = Polygon::parse(raw) {
                    plane.edges += poly.vertices.len();
                    plane.polygons.push(poly);
                } else {
                    reasons.insert(format!(
                        "{} 的 {net} 覆铜存在无法解析的边界",
                        refs.layers[index]
                    ));
                }
            }
        }
        Self {
            profiles,
            planes: candidates.into_values().collect(),
            reasons,
            totals: BTreeMap::new(),
            lengths: BTreeMap::new(),
            work: 0,
        }
    }
    fn split(&mut self, s: Section, signal: &'a str) -> Result<Vec<(Section, Stack)>> {
        let nominal = self.profiles.at(s)?;
        if s.via || s.width <= 0. || s.length() <= EPS {
            return Ok(vec![(s, nominal)]);
        }
        let refs = &self.profiles.refs;
        let i = refs.at_mm(s.xyz[2]).ok_or("找不到物理信号层")?;
        let layer = &refs.layers[i];
        if i > 0 && i + 1 < refs.layers.len() {
            self.reasons
                .insert(format!("{layer} 为内层，单参考面近似未考虑双侧耦合"));
        }
        let Some(j) = refs.plane[i].filter(|&j| refs.filled[j]) else {
            self.reasons.insert(format!(
                "{layer} 缺少已填充的指定地参考面，标称参考为假定值"
            ));
            return Ok(vec![(s, nominal)]);
        };
        let length = s.length();
        *self.lengths.entry((signal, i)).or_default() += length;
        let mut events = vec![];
        let depth = |k: usize| refs.depths[k].abs_diff(refs.depths[i]);
        for (k, plane) in self.planes.iter().enumerate() {
            let idx = plane.index;
            if !(plane.ground && idx == j || !plane.ground && idx != i && depth(idx) < depth(j)) {
                continue;
            }
            self.work += plane.edges;
            if self.work > 120_000_000 {
                return Err("参考铜投影过于复杂，请分段复核".into());
            }
            let spans = plane.coverage(s);
            if plane.ground {
                let covered = spans.iter().map(|(a, b)| b - a).sum::<f64>();
                if length - covered > 0.5 / NM {
                    self.reasons.insert(format!(
                        "{layer} 的指定地参考铜未完全覆盖走线投影，未建模缺口绕行"
                    ));
                }
            } else {
                for (a, b) in spans {
                    events.push((a, true, (depth(idx), k)));
                    events.push((b, false, (depth(idx), k)));
                }
            }
        }
        if events.is_empty() {
            return Ok(vec![(s, nominal)]);
        }
        // Split at coverage transitions. On overlapping projections use only
        // the closest ideal reference; do not count the same length twice.
        events.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        events.push((length, false, (0, 0)));
        let mut active = BTreeSet::<(u64, usize)>::new();
        let mut parts = vec![];
        let mut start = 0.;
        for (end, enter, key) in events {
            if end - start > EPS {
                let mut stack = nominal;
                if let Some(&(d, k)) = active.first() {
                    let idx = self.planes[k].index;
                    stack.h = d as f64 / NM;
                    stack.er = stackup::effective_er(&refs.depths, &self.profiles.er, i, idx);
                    *self.totals.entry((signal, i, k)).or_default() += end - start;
                }
                let mut piece = s;
                for axis in 0..2 {
                    let delta = (s.xyz[axis + 3] - s.xyz[axis]) / length;
                    piece.xyz[axis] = s.xyz[axis] + start * delta;
                    piece.xyz[axis + 3] = s.xyz[axis] + end * delta;
                }
                parts.push((piece, stack));
            }
            if enter {
                active.insert(key);
            } else {
                active.remove(&key);
            }
            start = end;
        }
        Ok(parts)
    }
    fn route(&mut self, original: &Route, signal: &'a str) -> Result<(Route, Stacks)> {
        let mut stacks = Stacks::default();
        let mut sections = vec![];
        let mut remap = vec![];
        for &s in &original.sections {
            remap.push(sections.len());
            for (part, stack) in self.split(s, signal)? {
                sections.push(part);
                stacks.main.push(stack.checked_if_trace(part)?);
            }
            if sections.len() > 4096 {
                return Err("参考面分段过多，无法建立主路径对照".into());
            }
        }
        remap.push(sections.len());
        let branches = if let Some(old) = &original.branches {
            let mut pf = old.pf.clone();
            let mut legs = vec![];
            for &(mut a, b, s) in &old.legs {
                let parts = self.split(s, signal)?;
                for (i, &(part, stack)) in parts.iter().enumerate() {
                    let next = if i + 1 == parts.len() {
                        b
                    } else {
                        pf.push(0.);
                        pf.len() - 1
                    };
                    legs.push((a, next, part));
                    stacks.legs.push(stack.checked_if_trace(part)?);
                    a = next;
                }
                if legs.len() > 4096 {
                    return Err("参考面分段过多，无法建立支路对照".into());
                }
            }
            let junctions = old
                .junctions
                .iter()
                .map(|&(k, id)| (remap[k], id))
                .collect();
            Some(Branches {
                legs,
                junctions,
                pf,
            })
        } else {
            None
        };
        Ok((
            Route {
                sections,
                branches,
                vias: original.vias,
            },
            stacks,
        ))
    }
}

impl Stack {
    fn checked_if_trace(self, s: Section) -> Result<Self> {
        if !s.via && s.width > 0. {
            self.checked()
        } else {
            Ok(self)
        }
    }
}

pub(super) fn analyze(
    data: &Value,
    p: &Value,
    profiles: &Profiles,
    paths: [&Route; 2],
    nominal: &Value,
    evaluate: impl FnOnce(&Line, Option<&Line>) -> Result<Value>,
) -> Value {
    let mut survey = Survey::new(data, p, profiles, paths);
    let solve = || -> Result<Value> {
        let (a, stacks) = survey.route(paths[0], p["signal_net"].as_str().unwrap_or_default())?;
        let (b, other) = survey.route(paths[1], p["negative_net"].as_str().unwrap_or_default())?;
        if survey.totals.is_empty() {
            return Ok(Value::Null);
        }
        let pos = Line::build_with(profiles, &a, &paths[1].sections, Some(&stacks))?;
        let neg = if b.sections.is_empty() {
            None
        } else {
            Some(Line::build_with(
                profiles,
                &b,
                &paths[0].sections,
                Some(&other),
            )?)
        };
        evaluate(&pos, neg.as_ref())
    };
    let result = solve();
    let alternative_failed = result.is_err();
    let alternative = result.unwrap_or_else(|e| {
        survey
            .reasons
            .insert(format!("理想交流参考面对照未能求解：{e}"));
        Value::Null
    });
    let refs = &profiles.refs;
    let mut regions = vec![];
    for (&(signal, i, k), &covered) in &survey.totals {
        let plane = &survey.planes[k];
        let length = survey.lengths[&(signal, i)];
        let d = refs.depths[i].abs_diff(refs.depths[plane.index]) as f64 / NM;
        regions.push(json!({"layer":refs.layers[i],"signal_net":signal,"net":plane.net,
            "reference_layer":refs.layers[plane.index],"nominal_reference_layer":refs.plane[i].map(|j|&refs.layers[j]),
            "coverage_pct":(100.*covered/length).min(100.),"covered_mm":covered,"length_mm":length,
            "dielectric_mm":d,"nominal_dielectric_mm":profiles.stacks[i].h}));
    }
    let mut sensitive = false;
    if !alternative.is_null() {
        for (key, max, label) in [
            ("overshoot_pct", "max_overshoot_pct", "过冲"),
            ("skew_ps", "max_skew_ps", "偏斜"),
        ] {
            let limit = nominal[max].as_f64().unwrap();
            if (nominal[key].as_f64().unwrap() <= limit)
                != (alternative[key].as_f64().unwrap() <= limit)
            {
                sensitive = true;
                survey
                    .reasons
                    .insert(format!("改变参考面假设后{label}限值判定发生变化"));
            }
        }
    }
    let status = if sensitive {
        "sensitive"
    } else if survey.reasons.is_empty() {
        "stable"
    } else {
        "uncertain"
    };
    json!({"status":status,"regions":regions,"reasons":survey.reasons,"alternative":alternative,"alternative_failed":alternative_failed,
        "assumptions":"仅在中心线投影有更近电源铜的区段，假定其为理想交流参考。未验证去耦阻抗和回流连续性，不能替代标称结果。"})
}
