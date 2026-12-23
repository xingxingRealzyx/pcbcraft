//! Lossless, multi-section transmission-line screening on the actual routed path.
//! The ABCD chain is evaluated in the right half-plane, then transformed back
//! with a damped Fourier sum. Small copper fragments do not force a tiny time step.
//! Sources for the analytical models:
//! - <https://qucs.sourceforge.net/tech/node61.html> (ABCD / branch admittances)
//! - <https://qucs.sourceforge.net/tech/node75.html> (11.4–6, 11.15–18, 11.22–25)
//! - <https://download.ni.com/support/manuals/374488a.pdf#page=188> (pair correction)
//! - <https://www.columbia.edu/~ww2040/FourierSeries1992.pdf> (Laplace inversion)
use super::signal::References;
use super::{HashSet, Result, Value, geometry, json, n, power, rows, text};
use crate::design::stackup;
use std::{
    cmp::Reverse,
    collections::BinaryHeap,
    f64::consts::{E, PI, TAU},
    ops::{Add, Mul},
};

mod asymmetric;
mod reference;
#[cfg(test)]
mod reference_tests;

const C_MM_PS: f64 = 0.299_792_458;
const NM: f64 = 1e6;

#[derive(Clone, Copy)]
pub(super) struct Section {
    pub(super) xyz: [f64; 6],
    pub(super) width: f64,
    pub(super) via: bool,
}
impl Section {
    fn length(self) -> f64 {
        let [x1, y1, z1, x2, y2, z2] = self.xyz;
        (x1 - x2).hypot(y1 - y2).hypot(z1 - z2)
    }
    // Only parallel projections on the same layer have an odd-mode correction.
    // Return the interval in mm on this section and the edge-to-edge gap.
    pub(super) fn parallel(self, other: Self) -> Option<(f64, f64, f64)> {
        if self.via || other.via || (self.xyz[2] - other.xyz[2]).abs() > 1e-12 {
            return None;
        }
        let a = self.xyz;
        let b = other.xyz;
        let length = self.length();
        let nx = (a[3] - a[0]) / length;
        let ny = (a[4] - a[1]) / length;
        let normal = |i: usize| nx * (b[i + 1] - a[1]) - ny * (b[i] - a[0]);
        if (normal(3) - normal(0)).abs() > 1e-8 {
            return None;
        }
        let along = |i: usize| nx * (b[i] - a[0]) + ny * (b[i + 1] - a[1]);
        let start = along(0).min(along(3)).max(0.);
        let stop = along(0).max(along(3)).min(length);
        let gap = normal(0).abs() - 0.5 * (self.width + other.width);
        (stop > start + 1e-8).then_some((start, stop, gap))
    }
}

fn line(a: [i64; 3], b: [i64; 3], depths: &[i64]) -> [f64; 6] {
    [
        a[0] as f64 / NM,
        a[1] as f64 / NM,
        -(depths[a[2] as usize] as f64) / NM,
        b[0] as f64 / NM,
        b[1] as f64 / NM,
        -(depths[b[2] as usize] as f64) / NM,
    ]
}

/// Choose how to measure paths through equipotential pad contacts.
/// A contact inside a land contributes to the continuous field contour but
/// has no separate transmission-line section. Every barrel includes its depth.
#[derive(Clone, Copy)]
enum PathModel {
    Geometry,
    Electrical { shunt: Option<f64> },
}

fn extract(data: &Value, net: &str, from: &str, to: &str, model: PathModel) -> Result<Route> {
    extract_with_ids(data, net, from, to, model, None)
}

fn extract_with_ids(
    data: &Value,
    net: &str,
    from: &str,
    to: &str,
    model: PathModel,
    mut ids: Option<&mut Vec<String>>,
) -> Result<Route> {
    let graph = power::network(data, net)?;
    let layers = stackup::names(data);
    let depths = stackup::positions_nm(data, &layers);
    let thickness = n(
        data,
        "board_thickness_nm",
        stackup::default_thickness(layers.len()),
    );
    if !(1..=20_000_000).contains(&thickness) {
        return Err("仿真板厚须为正且不超过 20 mm".into());
    }
    let pad = |key| {
        graph
            .pads
            .get(key)
            .copied()
            .ok_or_else(|| format!("网络 {net} 未找到唯一焊盘 {key}"))
    };
    let start = pad(from)?;
    let finish = pad(to)?;
    if start == finish {
        return Err("请选择两个不同的端点焊盘".into());
    }
    let mut adj = vec![Vec::new(); graph.nodes.len()];
    for (i, link) in graph.links.iter().enumerate() {
        let a = graph.nodes[link.a];
        let b = graph.nodes[link.b];
        // Electrical length excludes ideal joints with or without branch
        // loads. The field contour and bypass measurements use physical length.
        let cost = if matches!(model, PathModel::Electrical { .. }) && link.width_nm == 0 {
            0
        } else if link.drill_nm > 0 {
            depths[a[2] as usize].abs_diff(depths[b[2] as usize])
        } else {
            (a[0].abs_diff(b[0]) as f64)
                .hypot(a[1].abs_diff(b[1]) as f64)
                .round() as u64
        };
        adj[link.a].push((link.b, i, cost));
        adj[link.b].push((link.a, i, cost));
    }
    let mut dist = vec![u64::MAX; adj.len()];
    let mut previous = vec![None; adj.len()];
    let mut queue = BinaryHeap::from([Reverse((0u64, start))]);
    dist[start] = 0;
    while let Some(Reverse((d, at))) = queue.pop() {
        if d != dist[at] {
            continue;
        }
        if at == finish {
            break;
        }
        for &(next, edge, cost) in &adj[at] {
            if d + cost < dist[next] {
                dist[next] = d + cost;
                previous[next] = Some((at, edge));
                queue.push(Reverse((dist[next], next)));
            }
        }
    }
    let mut result = Vec::new();
    let mut tips = vec![finish];
    let mut tip = finish;
    let mut last_via = None;
    let mut vias = 0;
    while tip != start {
        let (last, idx) =
            previous[tip].ok_or_else(|| format!("网络 {net} 从 {from} 到 {to} 没有连续铜路径"))?;
        let link = &graph.links[idx];
        if let Some(list) = &mut ids {
            list.push(link.object_id.clone());
        }
        let via = (link.drill_nm > 0).then_some(&link.object_id);
        vias += usize::from(via.is_some() && via != last_via);
        last_via = via;
        result.push(Section {
            xyz: line(graph.nodes[last], graph.nodes[tip], &depths),
            width: link.width_nm as f64 / NM,
            via: link.drill_nm > 0,
        });
        tip = last;
        tips.push(tip);
    }
    result.reverse();
    tips.reverse();
    let shunt = match model {
        PathModel::Electrical { shunt } => shunt,
        PathModel::Geometry => None,
    };
    let branches = shunt
        .map(|pf| Branches::build(net, &graph, &adj, &tips, &depths, pf))
        .transpose()?;
    Ok(Route {
        sections: result,
        vias,
        branches,
    })
}

/// Review the same physical sections as tree SI without generating a waveform.
/// The graph must cover both entire nets even though only the endpoint routes
/// contribute to the mismatch.
pub(in crate::design) fn endpoint_paths(
    data: &Value,
    ends: [[&str; 3]; 2],
    reference_net: &str,
) -> Result<(Value, i64)> {
    let extract_side = |[net, from, to]: [&str; 3]| -> Result<_> {
        let mut ids = vec![to.to_owned()];
        let route = extract_with_ids(
            data,
            net,
            from,
            to,
            PathModel::Electrical { shunt: Some(0.) },
            Some(&mut ids),
        )?;
        ids.push(from.to_owned());
        ids.reverse();
        let mut seen = HashSet::new();
        ids.retain(|id| !id.is_empty() && seen.insert(id.clone()));
        Ok((route, ids))
    };
    let (main, main_ids) = extract_side(ends[0])?;
    let (other, other_ids) = extract_side(ends[1])?;
    check_pair(data, ends[0][0], ends[1][0])?;
    let profiles = Profiles::read(data, &json!({"ground_net": reference_net}))?;
    let positive = Line::build(&profiles, &main, &other.sections)?;
    let negative = Line::build(&profiles, &other, &main.sections)?;
    let describe = |route: &Route, line: &Line, ids: Vec<String>| {
        let via_nm = (route
            .sections
            .iter()
            .filter(|s| s.via)
            .map(|s| s.length())
            .sum::<f64>()
            * NM)
            .round() as i64;
        let length_nm = (line.length * NM).round() as i64;
        let roots = line
            .shunts
            .junctions
            .iter()
            .map(|&(_, id)| id)
            .collect::<HashSet<_>>();
        let count = line
            .shunts
            .legs
            .iter()
            .filter(|(id, ..)| roots.contains(id))
            .count();
        json!({"object_ids": ids, "length_nm":length_nm,
            "planar_nm":length_nm-via_nm,"via_nm":via_nm, "via_count":line.vias,
            "delay_ps":line.delay, "branch_count":count,
            "branch_nm":(line.shunts.length * NM).round() as i64})
    };
    let delta = ((positive.length - negative.length).abs() * NM).round() as i64;
    Ok((
        json!({
            "positive":describe(&main, &positive, main_ids),
            "negative":describe(&other, &negative, other_ids),
            "skew_ps":(positive.delay - negative.delay).abs(),
            "stackup":profiles.report(&main,&other)?,
            "length_delta_nm":delta,
        }),
        delta,
    ))
}

/// One extraction with the branch model visits every copper segment and
/// pad, rejecting islands and loops. No waveform is solved in DRC.
pub(super) fn supports_tree(data: &Value, net: &str, from: &str, to: &str) -> bool {
    extract(
        data,
        net,
        from,
        to,
        PathModel::Electrical { shunt: Some(0.) },
    )
    .is_ok()
}

/// Reuse the SI line extraction without running the waveform solver in DRC.
pub(super) fn timing(data: &Value, net: &str, from: &str, to: &str) -> Result<(f64, f64)> {
    let route = extract(data, net, from, to, PathModel::Geometry)?;
    let line = Line::build(&Profiles::read(data, &Value::Null)?, &route, &[])?;
    Ok((line.length * NM, line.delay))
}
pub(super) fn path(data: &Value, net: &str, from_pad: &str, to_pad: &str) -> Result<Vec<[f64; 6]>> {
    Ok(extract(data, net, from_pad, to_pad, PathModel::Geometry)?
        .sections
        .into_iter()
        .map(|s| s.xyz)
        .collect())
}

fn number(p: &Value, key: &str, default: f64, min: f64, max: f64) -> Result<f64> {
    p.get(key)
        .map_or(Some(default), Value::as_f64)
        .filter(|v| (min..=max).contains(v))
        .ok_or_else(|| format!("{key} 须在 {min} 至 {max} 范围内"))
}
#[derive(Clone, Copy)]
struct Stack {
    er: f64,
    h: f64,
    t: f64,
}
impl Stack {
    fn read(data: &Value, p: &Value) -> Result<Self> {
        let stack = &data["rules"]["stackup"];
        let er = number(p, "er", stack["er"].as_f64().unwrap_or(4.3), 1., 20.)?;
        let h = number(
            p,
            "dielectric_mm",
            stack["height"].as_f64().unwrap_or(1_500_000.) / NM,
            0.001,
            20.,
        )?;
        let t = number(
            p,
            "copper_um",
            stack["thickness"].as_f64().unwrap_or(35_000.) / 1000.,
            0.1,
            500.,
        )? / 1000.;
        let base = Self { er, h, t };
        if stackup::names(data).len() > 2 {
            // Validate after applying the physical spacing for each used layer.
            Ok(base)
        } else {
            base.checked()
        }
    }
    fn checked(self) -> Result<Self> {
        if self.t >= self.h {
            return Err("微带模型要求铜厚小于介质层厚度".into());
        }
        Ok(self)
    }
    /// Hammerstad–Jensen microstrip with finite copper-thickness correction.
    /// Return impedance in ohms and time of flight in ps/mm.
    fn strip(self, width: f64) -> Result<(f64, f64)> {
        let u = width / self.h;
        if !(0.01..=100.).contains(&u) {
            return Err("微带线宽与介质厚度比超出 0.01 到 100 的模型范围".into());
        }
        let t = self.t / self.h;
        let du = t / PI * (4. * E * (6.517 * u).sqrt().tanh().powi(2) / t).ln_1p();
        let ur = u + du * 0.5 * (1. + (self.er - 1.).sqrt().cosh().recip());
        let homogeneous = |v: f64| {
            let corr = 6. + (TAU - 6.) * (-(30.666 / v).powf(0.7528)).exp();
            60. * (corr / v + 1f64.hypot(2. / v)).ln()
        };
        let a = 1.
            + ((ur.powi(4) + (ur / 52.).powi(2)) / (ur.powi(4) + 0.432)).ln() / 49.
            + (ur / 18.1).powi(3).ln_1p() / 18.7;
        let b = 0.564 * ((self.er - 0.9) / (self.er + 3.)).powf(0.053);
        let root_eff =
            (0.5 * (self.er + 1. + (self.er - 1.) * (1. + 10. / ur).powf(-a * b))).sqrt();
        let z0 = homogeneous(ur) / root_eff;
        let delay_ps_per_mm = (homogeneous(u + du) / z0).max(1.) / C_MM_PS;
        Ok((z0, delay_ps_per_mm))
    }
}

/// Stack attributes in physical layer order, reused by the path and pair
/// models. Internal sections use the same single-reference approximation.
struct Profiles {
    refs: References,
    stacks: Vec<Stack>,
    // er[i] is the dielectric above copper i, between i-1 and i.
    er: Vec<f64>,
}
impl Profiles {
    fn read(data: &Value, p: &Value) -> Result<Self> {
        let base = Stack::read(data, p)?;
        let refs = References::new(data, p["ground_net"].as_str().unwrap_or("GND"));
        let mut stacks = vec![base; refs.layers.len()];
        for (i, name) in refs.layers.iter().enumerate() {
            if let Some(cu) = stackup::copper_nm(data, name) {
                stacks[i].t = cu as f64 / NM;
            }
            if refs.layers.len() > 2
                && let Some(j) = refs.plane[i]
            {
                stacks[i].h = refs.depths[i].abs_diff(refs.depths[j]) as f64 / NM;
            }
        }
        let er = stackup::dielectric_er(data, &refs.layers, base.er);
        for (i, stack) in stacks.iter_mut().enumerate() {
            if let Some(j) = refs.plane[i] {
                stack.er = stackup::effective_er(&refs.depths, &er, i, j);
            }
        }
        Ok(Self { refs, stacks, er })
    }
    fn at(&self, section: Section) -> Result<Stack> {
        let i = self
            .refs
            .at_mm(section.xyz[2].min(section.xyz[5]))
            .ok_or("走线高度与叠层不匹配")?;
        let mut stack = self.stacks[i];
        if section.via {
            // The barrel is already segmented at every copper layer. Use
            // only the dielectric above this link's deeper endpoint.
            stack.er = self.er[i];
            Ok(stack)
        } else if section.width <= 0. {
            Ok(stack)
        } else {
            stack.checked()
        }
    }
    fn describe(&self, i: usize) -> Value {
        let stack = self.stacks[i];
        let reference = self.refs.plane[i];
        json!({"layer":self.refs.layers[i],"z_nm":self.refs.depths[i],
            "reference_layer":reference.map(|j|&self.refs.layers[j]),
            "reference_assumed":reference.is_none_or(|j|!self.refs.filled[j]),
            "internal":i>0 && i+1<self.refs.layers.len(),
            "dielectric_mm":stack.h,"copper_um":stack.t*1000.,"er":stack.er})
    }
    fn report(&self, a: &Route, b: &Route) -> Result<Value> {
        fn sections(r: &Route) -> impl Iterator<Item = &Section> {
            r.sections.iter().chain(
                r.branches
                    .iter()
                    .flat_map(|b| b.legs.iter().map(|(_, _, s)| s)),
            )
        }
        let mut indices = std::collections::BTreeSet::new();
        for s in sections(a)
            .chain(sections(b))
            .filter(|s| !s.via && s.width > 0.)
        {
            indices.insert(self.refs.at_mm(s.xyz[2]).ok_or("走线高度与叠层不匹配")?);
        }
        let mut report = self.describe(*indices.first().ok_or("缺少可建模走线")?);
        report["sections_by_layer"] =
            Value::Array(indices.iter().map(|&i| self.describe(i)).collect());
        report["single_plane_approximation"] = json!(true);
        Ok(report)
    }
}

#[derive(Default)]
struct Route {
    vias: usize,
    sections: Vec<Section>,
    branches: Option<Branches>,
}

// A forest rooted on the selected path. Collapse equipotential pad contacts
// first, so a land touching several traces does not create a false stub.
type Adjacency = Vec<Vec<(usize, usize, u64)>>;
struct Branches {
    // Each child follows its parent. Reverse order therefore eliminates the
    // leaves first, without recursion or a dense nodal matrix.
    legs: Vec<(usize, usize, Section)>,
    junctions: Vec<(usize, usize)>,
    pf: Vec<f64>,
}
impl Branches {
    fn contact_groups(graph: &power::Network, adj: &Adjacency) -> Vec<usize> {
        let mut group = vec![usize::MAX; adj.len()];
        for start in 0..adj.len() {
            if group[start] != usize::MAX {
                continue;
            }
            group[start] = start;
            let mut stack = vec![start];
            while let Some(i) = stack.pop() {
                for &(j, e, _) in &adj[i] {
                    if graph.links[e].width_nm == 0 && group[j] == usize::MAX {
                        group[j] = start;
                        stack.push(j);
                    }
                }
            }
        }
        group
    }

    fn build(
        net: &str,
        graph: &power::Network,
        adj: &Adjacency,
        tips: &[usize],
        depths: &[i64],
        load: f64,
    ) -> Result<Self> {
        if graph.links.len() > 4096 {
            return Err("支路超过 4096 段，请分网分析".into());
        }
        let group = Self::contact_groups(graph, adj);
        let mut visited = vec![false; adj.len()];
        let mut active = vec![false; adj.len()];
        let mut queue = std::collections::VecDeque::new();
        let mut junctions = vec![];
        let mut used = vec![false; graph.links.len()];
        for (k, &node) in tips.iter().enumerate() {
            let id = group[node];
            if k > 0 {
                let prev = tips[k - 1];
                if id == group[prev] {
                    continue;
                }
                let edge = adj[prev]
                    .iter()
                    .find(|e| e.0 == node)
                    .ok_or("支路端点索引无效")?
                    .1;
                used[edge] = true;
            }
            junctions.push((k, id));
            visited[id] = true;
            queue.push_back(id);
        }
        let mut grouped = vec![vec![]; adj.len()];
        for (i, e) in graph.links.iter().enumerate() {
            let a = group[e.a];
            let b = group[e.b];
            if a != b && !used[i] {
                grouped[a].push((b, i));
                grouped[b].push((a, i));
            }
        }
        let mut pf = vec![0.; adj.len()];
        let pads = graph.pads.values().copied().collect::<HashSet<_>>();
        for pad in pads {
            let a = group[pad];
            if a != group[tips[0]] && a != group[*tips.last().unwrap()] {
                pf[a] += load;
                active[a] = load > 0.;
            }
        }
        let mut legs = vec![];
        while let Some(parent) = queue.pop_front() {
            for &(child, k) in &grouped[parent] {
                if used[k] {
                    continue;
                }
                used[k] = true;
                if visited[child] {
                    return Err("信号网有闭环或并联铜路，支路反射模型只支持树状拓扑".into());
                }
                visited[child] = true;
                active[parent] = true;
                queue.push_back(child);
                let link = &graph.links[k];
                // Follow the tree away from the root. Subdivided legs must
                // encounter the projected reference intervals in this order.
                let (a, b) = if group[link.a] == parent {
                    (link.a, link.b)
                } else {
                    (link.b, link.a)
                };
                legs.push((
                    parent,
                    child,
                    Section {
                        xyz: line(graph.nodes[a], graph.nodes[b], depths),
                        width: link.width_nm as f64 / NM,
                        via: link.drill_nm > 0,
                    },
                ));
            }
        }
        // Only group representatives are visited. Check all groups, even a
        // disconnected pad with zero capacitance and no outgoing edge.
        if let Some(i) = group.iter().position(|&root| !visited[root]) {
            let [x, y, layer] = graph.nodes[i];
            return Err(format!(
                "网络 {net} 的支路或焊盘与主路径不连通（第 {} 铜层，坐标 [{x}, {y}] nm），无法求解整网支路反射",
                layer + 1
            ));
        }
        junctions.retain(|&(_, id)| active[id]);
        Ok(Self {
            legs,
            junctions,
            pf,
        })
    }
}

#[derive(Default)]
struct Shunts {
    legs: Vec<(usize, usize, f64, f64)>,
    junctions: Vec<(usize, usize)>,
    pf: Vec<f64>,
    length: f64,
    delay: f64,
}
impl Shunts {
    fn attach(
        &mut self,
        branches: &Branches,
        profiles: &Profiles,
        projected: Option<&reference::Stacks>,
        first_z: f64,
    ) -> Result<()> {
        self.pf.clone_from(&branches.pf);
        for (k, &(a, b, leg)) in branches.legs.iter().enumerate() {
            let stack = match projected {
                Some(s) => s.legs[k],
                None => profiles.at(leg)?,
            };
            let length = leg.length();
            let (z, ps) = if leg.via {
                (first_z, stack.er.sqrt() / C_MM_PS)
            } else {
                stack.strip(leg.width)?
            };
            self.legs.push((a, b, z, length * ps));
            self.length += length;
            self.delay += length * ps;
        }
        Ok(())
    }

    fn admittances(&self, s: Complex) -> Vec<Complex> {
        let mut y = self.pf.iter().map(|&pf| s * pf).collect::<Vec<_>>();
        // Zin = (A*Zload+B)/(C*Zload+D). Sum transformed admittances
        // at each junction to account for all reflected branches.
        for &(a, b, z, delay) in self.legs.iter().rev() {
            let (c, h) = abcd(s, delay);
            let load = y[b];
            y[a] = y[a] + (h * z.recip() + c * load) * (c + h * load * z).reciprocal();
        }
        y
    }
}

struct Line {
    shunts: Shunts,
    // (characteristic impedance in ohms, time of flight in ps)
    chain: Vec<(f64, f64)>,
    length: f64,
    delay: f64,
    coupled: f64,
    vias: usize,
    min_gap: Option<f64>,
}
impl Line {
    fn append(&mut self, length: f64, delay: f64, z: f64) {
        self.length += length;
        self.delay += delay;
        if self
            .shunts
            .junctions
            .last()
            .is_none_or(|&(k, _)| k != self.chain.len())
            && let Some((prior, time)) = self.chain.last_mut()
            && (*prior - z).abs() < 1e-8
        {
            *time += delay;
        } else {
            self.chain.push((z, delay));
        }
    }
    fn build(profiles: &Profiles, path: &Route, other: &[Section]) -> Result<Self> {
        Self::build_with(profiles, path, other, None)
    }
    fn build_with(
        profiles: &Profiles,
        path: &Route,
        other: &[Section],
        projected: Option<&reference::Stacks>,
    ) -> Result<Self> {
        let route = &path.sections;
        let mut line = Self {
            shunts: Shunts::default(),
            chain: Vec::new(),
            length: 0.,
            delay: 0.,
            coupled: 0.,
            vias: path.vias,
            min_gap: None,
        };
        if route.len() > 4096 || route.len() * other.len() > 2_000_000 {
            return Err("路径过于复杂，请按焊盘分段仿真".into());
        }
        let stack_at = |k: usize| match projected {
            Some(s) => Ok(s.main[k]),
            None => profiles.at(route[k]),
        };
        let first = route
            .iter()
            .position(|s| s.width > 0. && !s.via)
            .ok_or("该路径没有可建模的直线走线")?;
        let first_z = stack_at(first)?.strip(route[first].width)?.0;
        let mut previous_z = first_z;
        let mut points = path
            .branches
            .iter()
            .flat_map(|b| b.junctions.iter().copied())
            .peekable();
        for (index, &section) in route.iter().enumerate() {
            if let Some((_, id)) = points.next_if(|&(k, _)| k == index) {
                line.shunts.junctions.push((line.chain.len(), id));
            }
            let stack = stack_at(index)?;
            if section.via {
                let length = section.length();
                line.append(length, length * stack.er.sqrt() / C_MM_PS, previous_z);
                continue;
            }
            if section.width <= 0. {
                continue;
            }
            let (impedance, delay) = stack.strip(section.width)?;
            let spans: Vec<_> = other
                .iter()
                .filter(|s| s.width > 0.)
                .filter_map(|s| section.parallel(*s))
                .collect();
            if spans.len() > 256 {
                return Err("差分重叠区间过多，请分段复核".into());
            }
            let mut cuts = vec![0., section.length()];
            for &(lo, hi, gap) in &spans {
                if gap <= 0. {
                    return Err("差分正负线铜箔相交，不能计算耦合阻抗".into());
                }
                cuts.extend([lo, hi]);
            }
            cuts.sort_by(f64::total_cmp);
            for part in cuts.windows(2) {
                let length = part[1] - part[0];
                if length <= 1e-10 {
                    continue;
                }
                let middle = part[0].midpoint(part[1]);
                let gap = spans
                    .iter()
                    .filter(|&&(a, b, _)| a <= middle && middle <= b)
                    .map(|&(_, _, g)| g)
                    .min_by(f64::total_cmp);
                previous_z = if let Some(gap) = gap {
                    line.coupled += length;
                    line.min_gap = Some(line.min_gap.map_or(gap, |old| old.min(gap)));
                    impedance * (1. - 0.48 * (-0.96 * gap / stack.h).exp())
                } else {
                    impedance
                };
                line.append(length, length * delay, previous_z);
            }
        }
        if let Some((_, id)) = points.next() {
            line.shunts.junctions.push((line.chain.len(), id));
        }
        if let Some(branches) = &path.branches
            && !line.shunts.junctions.is_empty()
        {
            line.shunts.attach(branches, profiles, projected, first_z)?;
        }
        if line.chain.is_empty() || line.chain.len() > 1024 {
            return Err("传输线分段数量不适用，请调整端点".into());
        }
        Ok(line)
    }
    fn report(&self) -> Value {
        let (min, max) = self
            .chain
            .iter()
            .fold((f64::INFINITY, 0_f64), |(lo, hi), &(z, _)| {
                (lo.min(z), hi.max(z))
            });
        json!({"length_mm":self.length,"delay_ps":self.delay,"min_z_ohm":min,"max_z_ohm":max,
            "branch_length_mm":self.shunts.length,"branch_sections":self.shunts.legs.len(),"branch_junctions":self.shunts.junctions.len(),"coupled_mm":self.coupled,"min_gap_mm":self.min_gap,"via_count":self.vias,
            "sections":self.chain.iter().map(|&(z,d)|json!({"z_ohm":z,"delay_ps":d})).collect::<Vec<_>>()})
    }
}

#[derive(Copy, Clone)]
struct Complex {
    re: f64,
    im: f64,
}
impl Complex {
    fn exp(self) -> Self {
        let (sin, cos) = self.im.sin_cos();
        Self {
            re: cos * self.re.exp(),
            im: sin * self.re.exp(),
        }
    }
    fn reciprocal(self) -> Self {
        let norm = self.re * self.re + self.im * self.im;
        Self {
            re: self.re / norm,
            im: -self.im / norm,
        }
    }
}
impl Add for Complex {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self {
            re: self.re + other.re,
            im: self.im + other.im,
        }
    }
}
impl Mul for Complex {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.im * other.re + self.re * other.im,
        }
    }
}
impl Mul<f64> for Complex {
    type Output = Self;
    fn mul(self, gain: f64) -> Self {
        Self {
            re: self.re * gain,
            im: self.im * gain,
        }
    }
}

#[derive(Clone, Copy)]
struct Stimulus {
    source: f64,
    load: f64,
    capacitance: f64,
    volts: f64,
    sigma: f64,
}
impl Stimulus {
    fn read(p: &Value) -> Result<Self> {
        Ok(Self {
            source: number(p, "source_ohm", 45., 0.01, 1e6)?,
            load: number(p, "load_ohm", 45., 0.01, 1e12)?,
            capacitance: number(p, "load_pf", 3., 0., 1e4)?,
            volts: number(p, "step_v", 3.3, 0.0001, 1000.)?,
            // Gaussian CDF step. Its 10%–90% duration is 2 Phi^-1(0.9) sigma.
            sigma: number(p, "rise_ns", 0.8, 0.001, 1e4)? * 1000. / 2.563_103_131_089_201,
        })
    }
    fn steady(self) -> f64 {
        self.volts * self.load / (self.load + self.source)
    }
}

fn abcd(s: Complex, delay: f64) -> (Complex, Complex) {
    let x = s.re * delay;
    let (sin, cos) = (s.im * delay).sin_cos();
    (
        Complex {
            re: x.cosh() * cos,
            im: x.sinh() * sin,
        },
        Complex {
            re: x.sinh() * cos,
            im: x.cosh() * sin,
        },
    )
}

/// Cascade exact lossless ABCD sections from a normalized unit load voltage.
/// s is in 1/ps, so the admittance s*C (pF) has units of siemens.
fn gain(line: &Line, drive: Stimulus, s: Complex) -> Complex {
    let mut voltage = Complex { re: 1., im: 0. };
    let mut current = Complex {
        re: drive.load.recip(),
        im: 0.,
    } + s * drive.capacitance;
    let shunt_y = line.shunts.admittances(s);
    let mut junctions = line.shunts.junctions.iter().copied().rev().peekable();
    for k in (0..=line.chain.len()).rev() {
        while let Some((_, id)) = junctions.next_if(|&(at, _)| at == k) {
            current = current + voltage * shunt_y[id];
        }
        if k == 0 {
            break;
        }
        let (z, delay) = line.chain[k - 1];
        let (c, h) = abcd(s, delay);
        (voltage, current) = (
            c * voltage + h * current * z,
            c * current + h * voltage * z.recip(),
        );
    }
    (voltage + current * drive.source).reciprocal()
}

struct Wave {
    times: Vec<f64>,
    input: Vec<f64>,
    output: Vec<f64>,
    peak: f64,
    minimum: f64,
}
fn waveform(positive: &Line, negative: Option<&Line>, drive: Stimulus) -> Result<Wave> {
    let latency = |l: &Line| l.delay + l.shunts.delay;
    let delay = latency(positive).max(negative.map_or(0., latency));
    let cap = |l: &Line| l.shunts.pf.iter().sum::<f64>();
    let rc = (drive.capacitance + cap(positive).max(negative.map_or(0., cap)))
        / (drive.source.recip() + drive.load.recip());
    let duration = 16. * drive.sigma + 24. * delay + 8. * rc;
    inverse(duration, drive, 2048, |s| {
        let first = gain(positive, drive, s);
        // Equal, opposite half steps drive the pair. The differential receiver
        // subtracts the negative leg, retaining its distinct time of flight.
        let response = negative.map_or(first, |l| (first + gain(l, drive, s)) * 0.5);
        (Complex { re: 1., im: 0. }, response)
    })
}
fn inverse(
    duration: f64,
    drive: Stimulus,
    max_terms: usize,
    transfer: impl Fn(Complex) -> (Complex, Complex),
) -> Result<Wave> {
    // The bilateral Gaussian step is below 2e-12 at t=0. Sample its Laplace
    // transform along Re(s)=7/T. Time aliasing at period 2T is damped by e^-14.
    let alpha = 7. / duration;
    let terms = (8. * duration / (PI * drive.sigma)).ceil() as usize;
    if terms > max_terms {
        return Err("指定边沿相对传播或充电时间过短，请分段或调整参数".into());
    }
    let slices = (terms * 3).max(384);
    let mut input = vec![0.; slices + 1];
    let mut output = vec![0.; slices + 1];
    for i in 0..=terms {
        let s = Complex {
            re: alpha,
            im: PI * i as f64 / duration,
        };
        let t = s * drive.sigma;
        let excitation = (t * t * 0.5 + t * (-7.)).exp()
            * s.reciprocal()
            * (drive.volts / duration * if i == 0 { 0.5 } else { 1. });
        let (near, far) = transfer(s);
        let mut incident = excitation * near;
        let mut received = excitation * far;
        let phase = Complex {
            re: 0.,
            im: PI * i as f64 / (slices as f64),
        }
        .exp();
        for (a, b) in input.iter_mut().zip(&mut output) {
            *a += incident.re;
            *b += received.re;
            incident = incident * phase;
            received = received * phase;
        }
    }
    let mut times = Vec::with_capacity(slices + 1);
    let mut peak = 0_f64;
    let mut minimum = 0_f64;
    for (i, (a, b)) in input.iter_mut().zip(&mut output).enumerate() {
        let time = duration * i as f64 / slices as f64;
        times.push(time * 0.001);
        let weight = (alpha * time).exp();
        *a *= weight;
        *b *= weight;
        if !b.is_finite() || !a.is_finite() {
            return Err("当前线路数值条件不足，请检查线宽和叠层".into());
        }
        peak = peak.max(*b);
        minimum = minimum.min(*b);
    }
    Ok(Wave {
        times,
        input,
        output,
        peak,
        minimum,
    })
}
// Steer, Microwave and RF Design II, §5.6, eqs. 2–26 (Hammerstad–Jensen).
// https://eng.libretexts.org/@go/page/41059
// Symmetric coupled microstrip, zero-thickness strips over a solid plane.
// The dielectric-free impedance uses the same homogeneous strip model as
// Stack::strip, with copper thickness set to zero analytically.
fn modes(u: f64, g: f64, er: f64) -> Result<[(f64, f64); 2]> {
    if !(0.1 - f64::EPSILON..=10. + f64::EPSILON).contains(&u)
        || !(0.01..=100.).contains(&g)
        || g <= 0.01
    {
        return Err(
            "对称微带串扰近似要求 0.1 ≤ 线宽/介质厚度 ≤ 10，0.01 < 间隙/介质厚度 ≤ 100".into(),
        );
    }
    let corr = 6. + (TAU - 6.) * (-(30.666 / u).powf(0.7528)).exp();
    let free = 60. * (corr / u + 1f64.hypot(2. / u)).ln();
    let shape = 1.
        + ((u.powi(4) + (u / 52.).powi(2)) / (u.powi(4) + 0.432)).ln() / 49.
        + (u / 18.1).powi(3).ln_1p() / 18.7;
    let exponent = -shape * 0.564 * ((er - 0.9) / (er + 3.)).powf(0.053);
    let psi = 1. + g / 1.45 + g.powf(2.09) / 3.95;
    let alpha = 0.5 * (-g).exp();
    let term = 0.2175
        + (4.113 + (20.36 / g).powi(6)).powf(-0.251)
        + (g.powi(10) / (1. + (g / 13.8).powi(10))).ln() / 323.;
    let even_phi =
        0.8645 * u.powf(0.172) / (psi * (alpha * u.powf(term) + (1. - alpha) * u.powf(-term)));
    let mu = g * (-g).exp() + u * (20. + g * g) / (10. + g * g);
    let even_fill = (1. + 10. / mu).powf(exponent);
    let theta = 1.729 + 1.175 * (0.627 / (g + 0.327 * g.powf(2.17))).ln_1p();
    let beta = 0.2306
        + (g.powi(10) / (1. + (g / 3.73).powi(10))).ln() / 301.8
        + (0.646 * g.powf(1.175)).ln_1p() / 5.3;
    let power = (1. / 17.7 + (-6.424 - 0.76 * g.ln() - (g / 0.23).powi(5)).exp())
        * ((10. + 68.3 * g * g) / (1. + 32.5 * g.powf(3.093))).ln();
    let odd_phi = even_phi - theta / psi * (beta * u.powf(power) * u.ln()).exp();
    let coeff = (-0.745 * g.powf(0.295)).exp() / g.powf(0.68).cosh();
    let ratio = 1. + 0.15 * (1. - (1. - (er - 1.).powi(2) / 8.2).exp() / (1. + g.powi(-6)));
    let prefactor =
        1. - (-0.179 * g.powf(0.15) - 0.328 * g.powf(ratio) / (E + (g / 7.).powf(2.8)).ln()).exp();
    let odd_fill = prefactor
        * (coeff * u.ln() + (-1.366 - g).exp() * (PI * u.log10()).sin()).exp()
        * (1. + 10. / u).powf(exponent);
    let mut modes = [(0., 0.); 2];
    for (i, (phi, fill)) in [(even_phi, even_fill), (odd_phi, odd_fill)]
        .into_iter()
        .enumerate()
    {
        let root = ((er + 1. + (er - 1.) * fill) / 2.).sqrt();
        let z = free / (1. - free * phi / 376.73) / root;
        if !z.is_finite() || z <= 0. || !root.is_finite() {
            return Err("偶奇模阻抗超出可解范围".into());
        }
        modes[i] = (z, root / C_MM_PS);
    }
    Ok(modes)
}

// One excited conductor and a quiet neighbor with identical source and load
// terminations. Both ports on the quiet conductor are half the modal difference.
pub(super) fn crosstalk(
    data: &Value,
    p: &Value,
    layer: &str,
    widths: [f64; 2],
    gap: f64,
    length: f64,
) -> Result<Value> {
    let profiles = Profiles::read(data, p)?;
    let i = stackup::index(layer, &profiles.refs.layers).ok_or("串扰走线不在叠层内")?;
    let stack = profiles.stacks[i].checked()?;
    let mut result = parallel_lines(stack, p, widths, gap, length)?;
    result["stackup"] = profiles.describe(i);
    Ok(result)
}
fn parallel_lines(
    stack: Stack,
    p: &Value,
    widths: [f64; 2],
    gap: f64,
    length: f64,
) -> Result<Value> {
    if (widths[0] - widths[1]).abs() > 0.5 / NM {
        return asymmetric::solve(stack, p, widths, gap, length);
    }
    let width = widths[0];
    let drive = Stimulus::read(p)?;
    let [even, odd] = modes(width / stack.h, gap / stack.h, stack.er)?;
    let rc = drive.capacitance / (drive.source.recip() + drive.load.recip());
    let duration = 16. * drive.sigma + 24. * length * even.1.max(odd.1) + 8. * rc;
    let wave = inverse(duration, drive, 256, |s| {
        let admittance = Complex {
            re: drive.load.recip(),
            im: 0.,
        } + s * drive.capacitance;
        let ports = |(z, delay): (f64, f64)| {
            let (cosh, sinh) = abcd(s, delay * length);
            let voltage = cosh + sinh * admittance * z;
            let current = sinh * z.recip() + cosh * admittance;
            let far = (voltage + current * drive.source).reciprocal();
            (voltage * far, far)
        };
        let (ne, fe) = ports(even);
        let (no, fo) = ports(odd);
        ((ne + no * (-1.)) * 0.5, (fe + fo * (-1.)) * 0.5)
    })?;
    let peak_mv = |values: &[f64]| values.iter().map(|v| v.abs()).fold(0f64, f64::max) * 1000.;
    Ok(
        json!({"model":"symmetric_microstrip_modes","width_mm":width,"even_ohm":even.0,"odd_ohm":odd.0,
        "even_delay_ps":even.1*length,"odd_delay_ps":odd.1*length,
        "next_mv":peak_mv(&wave.input),"fext_mv":peak_mv(&wave.output)}),
    )
}

fn route(data: &Value, p: &Value, keys: [&str; 3]) -> Result<Route> {
    extract(
        data,
        text(p, keys[0])?,
        text(p, keys[1])?,
        text(p, keys[2])?,
        PathModel::Electrical {
            shunt: p
                .get("branch_load_pf")
                .map(|_| number(p, "branch_load_pf", 0., 0., 1e4))
                .transpose()?,
        },
    )
}

// The center-line networks are built separately. Detect cross-layer barrel
// contacts, crossing traces and pad shorts before treating them as a pair.
fn check_pair(data: &Value, positive: &str, negative: &str) -> Result<()> {
    let copper = |o: &&Value| matches!(o["type"].as_str(), Some("pad" | "via" | "track"));
    let objects: Vec<_> = rows(data)
        .filter(copper)
        .filter(|o| o["net"] == negative)
        .cloned()
        .collect();
    let obstacles = json!({"objects":objects,"layers":data["layers"]});
    let ignore = HashSet::new();
    let clear = geometry::route_check(&obstacles, &ignore, 0);
    if rows(data)
        .filter(copper)
        .filter(|o| o["net"] == positive)
        .any(|o| !clear(std::slice::from_ref(o)))
    {
        return Err("差分网络存在铜箔接触或几何无效，请先检查短路".into());
    }
    Ok(())
}

pub(super) fn solve(data: &Value, p: &Value) -> Result<Value> {
    let profiles = Profiles::read(data, p)?;
    let drive = Stimulus::read(p)?;
    let max_over = number(p, "max_overshoot_pct", 10., 0., 1e6)?;
    let max_skew = number(p, "max_skew_ps", 20., 0., 1e9)?;
    let main = route(data, p, ["signal_net", "from_pad", "to_pad"])?;
    let other = if p.get("negative_net").is_some() {
        if p["negative_net"] == p["signal_net"] {
            return Err("差分两线必须使用不同网络".into());
        }
        let second = route(
            data,
            p,
            ["negative_net", "negative_from_pad", "negative_to_pad"],
        )?;
        check_pair(data, text(p, "signal_net")?, text(p, "negative_net")?)?;
        second
    } else {
        Route::default()
    };
    let positive = Line::build(&profiles, &main, &other.sections)?;
    let negative = if other.sections.is_empty() {
        None
    } else {
        Some(Line::build(&profiles, &other, &main.sections)?)
    };
    let evaluate = |positive: &Line, negative: Option<&Line>| -> Result<(Wave, Value)> {
        let wave = waveform(positive, negative, drive)?;
        let steady = drive.steady();
        let over = (wave.peak / steady - 1.).max(0.) * 100.;
        let under = (-wave.minimum / steady).max(0.) * 100.;
        let skew = negative.map_or(0., |s| (positive.delay - s.delay).abs());
        let delay = negative.map_or(positive.delay, |s| s.delay.max(positive.delay));
        let metrics = json!({"steady_v":steady,"peak_v":wave.peak,
            "overshoot_pct":over,"undershoot_pct":under,"skew_ps":skew,"delay_ps":delay,
            "max_overshoot_pct":max_over,"max_skew_ps":max_skew,
            "passed":over<=max_over && skew<=max_skew});
        Ok((wave, metrics))
    };
    let (wave, metrics) = evaluate(&positive, negative.as_ref())?;
    let analysis = reference::analyze(data, p, &profiles, [&main, &other], &metrics, |a, b| {
        evaluate(a, b).map(|(_, v)| v)
    });
    let mut report = json!({
        "model":"microstrip_abcd","backend":"cpu","differential":negative.is_some(),
        "assumptions":"端点间最短铜路径，焊盘接点等势，忽略支路、损耗、连接器、封装和返回面不连续。按线宽与叠层分段，平行重合段用实际边距估算奇模阻抗，未求解串扰。过孔按实际跨度、介电常数及相邻线阻抗近似。源阻、负载及电容按每线给定，阶跃幅度为总量，上升时间为 10% 至 90%。延时为较慢线路的传播时间，偏斜为两线传播时间差。通过只表示在模拟时间窗内满足过冲和偏斜限值。",
        "stackup":profiles.report(&main,&other)?,
        "positive":positive.report(),"reference_analysis":analysis,
        "time_ns":wave.times,"input_v":wave.input,"voltage_v":wave.output
    });
    report
        .as_object_mut()
        .unwrap()
        .extend(metrics.as_object().unwrap().clone());
    if let Some(pf) = p.get("branch_load_pf") {
        report["model"] = json!("microstrip_abcd_tree");
        report["branch_load_pf"] = pf.clone();
        report["assumptions"] = json!(
            "主路径按分段微带线级联。树状支路按输入导纳并联，额外焊盘按指定电容端接，零电容代表开路。仅主路径考虑同层平行差分线奇模阻抗，过孔沿用走线阻抗近似。未计算器件行为、铜损、回流面缺口及完整串扰。判据限于过冲及偏斜。"
        );
    }
    if profiles.refs.layers.len() != 2 {
        let note = report["assumptions"].as_str().unwrap_or_default();
        report["assumptions"] = json!(format!(
            "{note} 单层使用假定外部参考面。多层按最近的已铺参考铜层间距筛查，无铺铜则用假定参考面。内层采用单参考面等效微带，不含双参考面带状线及跨层耦合。"
        ));
    }
    if let Some(second) = negative {
        report["negative"] = second.report();
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_and_odd_match_steer_5_6_example_one() {
        let [even, odd] = modes(1., 0.5, 10.).unwrap();
        assert!((even.0 - 59.).abs() < 1.5, "{even:?}");
        assert!((odd.0 - 37.).abs() < 1.5, "{odd:?}");
        assert!(even.1 > odd.1);
        assert!(modes(1., 0., 10.).is_err());
    }

    fn matched() -> (Line, Stimulus) {
        (
            Line {
                shunts: Shunts::default(),
                chain: vec![(50., 100.)],
                length: 18.,
                delay: 100.,
                coupled: 0.,
                vias: 0,
                min_gap: None,
            },
            Stimulus {
                source: 50.,
                load: 50.,
                capacitance: 0.,
                volts: 1.,
                sigma: 150.,
            },
        )
    }

    #[test]
    fn matched_trace_delays_and_halves_the_step() {
        // A 4.8 ns record with 384 intervals puts 100 ps exactly 8 samples apart.
        let (mut line, drive) = matched();
        let w = waveform(&line, None, drive).unwrap();
        assert!((w.times[8] - 0.1).abs() < 1e-10);
        assert!(
            w.output[8..]
                .iter()
                .zip(&w.input)
                .all(|(out, input)| (out - 0.5 * input).abs() < 1e-8)
        );
        assert!((w.peak - 0.5).abs() < 1e-6);
        line.chain = vec![(50., 30.), (50., 70.)];
        let split = waveform(&line, None, drive).unwrap();
        assert!(
            split
                .output
                .iter()
                .zip(w.output)
                .all(|(a, b)| (a - b).abs() < 1e-9)
        );
    }

    #[test]
    fn open_receiver_reflects_and_capacitance_slows_the_step() {
        let (line, mut drive) = matched();
        drive.sigma = 20.;
        drive.source = 5.;
        drive.load = 1e9;
        let reflected = waveform(&line, None, drive).unwrap();
        // High impedance receiver doubles the 50/(50+5) V launch.
        assert!((reflected.peak - 100. / 55.).abs() < 1e-4);
        drive.source = 50.;
        drive.load = 50.;
        drive.capacitance = 10.;
        let rc = waveform(&line, None, drive).unwrap();
        let middle = rc.times.partition_point(|t| *t < 0.24);
        assert!(rc.output[middle] < 0.05);
        assert!((rc.output.last().unwrap() - drive.steady()).abs() < 1e-5);
        drive.sigma = 0.1;
        assert!(waveform(&line, None, drive).is_err());
    }

    pub(super) fn differential() -> (Value, Value) {
        let pad = |name: &str, net: &str, x, y| {
            json!({
                "id":format!("pad-{name}"),"name":name,"net":net,"layer":"Top Layer","type":"pad",
                "x":x,"y":y,"w":400_000,"h":400_000
            })
        };
        let data = json!({"board_thickness_nm":1_200_000,"objects":[
            pad("P1","P",0,0),pad("P2","P",10_000_000,0),
            pad("N1","N",0,500_000),pad("N2","N",12_000_000,500_000),
            {"id":"P0","type":"track","layer":"Top Layer","net":"P","x":0,"y":0,"x2":10_000_000,"y2":0,"width":150_000},
            {"id":"N0","type":"track","layer":"Top Layer","net":"N","x":12_000_000,"y":500_000,"x2":0,"y2":500_000,"width":150_000},
            {"id":"tap","type":"track","layer":"Top Layer","net":"P","x":5_000_000,"y":0,"x2":5_000_000,"y2":-1_000_000,"width":150_000}
        ]});
        let params = json!({
            "signal_net":"P","from_pad":"pad-P1","to_pad":"P2",
            "negative_net":"N","negative_from_pad":"N1","negative_to_pad":"N2",
            "max_skew_ps":5.
        });
        (data, params)
    }

    #[test]
    fn coupled_intervals_exclude_branch_and_account_for_skew() {
        let (data, mut params) = differential();
        let report = solve(&data, &params).unwrap();
        assert_eq!(report["backend"], "cpu");
        assert_eq!(report["passed"], false);
        assert_eq!(report["positive"]["length_mm"], 10.);
        assert_eq!(report["negative"]["length_mm"], 12.);
        assert_eq!(report["negative"]["coupled_mm"], 10.);
        assert!((report["positive"]["min_gap_mm"].as_f64().unwrap() - 0.35).abs() < 1e-9);
        let negative = &report["negative"];
        assert!(negative["min_z_ohm"].as_f64().unwrap() < negative["max_z_ohm"].as_f64().unwrap());
        let skew = report["skew_ps"].as_f64().unwrap();
        assert!((10.0..13.0).contains(&skew));
        assert!((6. * skew - report["delay_ps"].as_f64().unwrap()).abs() < 1e-9);
        assert_eq!(
            report["time_ns"].as_array().unwrap().len(),
            report["voltage_v"].as_array().unwrap().len()
        );
        params["max_skew_ps"] = json!(20.);
        assert_eq!(solve(&data, &params).unwrap()["passed"], true);
    }

    #[test]
    fn via_crosses_actual_board_thickness_and_open_paths_fail() {
        let (mut data, _) = differential();
        let p = json!({"signal_net":"P","from_pad":"P1","to_pad":"P2"});
        data["objects"][1]["layer"] = json!("Bottom Layer");
        assert!(solve(&data, &p).is_err());
        data["objects"].as_array_mut().unwrap().extend([
            json!({"id":"jump","type":"via","net":"P","layer":"Top Layer","x":5_000_000,"y":0,"drill":200_000,"diameter":450_000}),
            json!({"id":"back","type":"track","layer":"Bottom Layer","net":"P","x":5_000_000,"y":0,"x2":10_000_000,"y2":0,"width":200_000})
        ]);
        let segments = path(&data, "P", "P1", "P2").unwrap();
        assert_eq!(segments.len(), 3);
        assert!(
            segments[1]
                .iter()
                .zip([5., 0., 0., 5., 0., -1.2])
                .all(|(a, b)| (a - b).abs() < 1e-12)
        );
        let report = solve(&data, &p).unwrap();
        assert_eq!(report["positive"]["via_count"], 1);
        assert_eq!(report["positive"]["length_mm"], 11.2);
        assert_eq!(report["differential"], false);
        assert!(path(&data, "P", "P1", "P1").is_err());
        assert!(path(&data, "P", "P1", "N1").is_err());
    }

    #[test]
    fn rejects_shorted_or_ill_defined_pairs() {
        let (mut data, mut params) = differential();
        // A crossing tap is not part of either shortest path, but it shorts the pair.
        data["objects"][6]["y2"] = json!(1_000_000);
        assert!(solve(&data, &params).unwrap_err().contains("短路"));
        params["negative_net"] = json!("P");
        assert!(solve(&data, &params).unwrap_err().contains("不同网络"));
        params["source_ohm"] = json!("45");
        assert!(solve(&data, &params).unwrap_err().contains("source_ohm"));
    }

    #[test]
    fn stackup_values_use_document_units_and_explicit_overrides() {
        let data =
            json!({"rules":{"stackup":{"height":1_500_000.0,"thickness":35_000.0,"er":4.3}}});
        let stack = Stack::read(&data, &Value::Null).unwrap();
        let (z0, delay) = stack.strip(3.).unwrap();
        assert!((48.0..51.0).contains(&z0));
        assert!((5.8..6.3).contains(&delay));
        let air = Stack::read(&data, &json!({"er":1.})).unwrap();
        let (air_z, air_delay) = air.strip(3.).unwrap();
        assert!((air_delay * C_MM_PS - 1.).abs() < 1e-10);
        assert!(air_z > z0);
        assert!(stack.strip(0.001).is_err());
        assert!(Stack::read(&data, &json!({"dielectric_mm":0.03})).is_err());
    }
}
