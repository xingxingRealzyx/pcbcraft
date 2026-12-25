//! Native DC copper and board temperature estimates.
//! Reference material parameters: TI AN-2020, table 1
//! <https://www.ti.com/lit/an/snva419c/snva419c.pdf#page=4>
//! and the Copper Development Association, The Copper Advantage
//! <https://www.copper.org/publications/pub_list/pdf/a1360.pdf#page=9>
use super::{Result, Value, copper, end, geometry, json, layer, metal, n, rows, text, traces, xy};
use crate::design::stackup;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
mod sheet;
mod transient;

#[derive(Default)]
pub(super) struct Network {
    pub nodes: Vec<[i64; 3]>,
    pub links: Vec<Link>,
    pub pads: BTreeMap<String, usize>,
}

pub(super) struct Link {
    pub a: usize,
    pub b: usize,
    pub width_nm: i64,
    pub drill_nm: i64,
    pub object_id: String,
}

type Point = [i64; 2];

fn difference(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn cross(a: Point, b: Point) -> i128 {
    i128::from(a[0]) * i128::from(b[1]) - i128::from(a[1]) * i128::from(b[0])
}
fn dot(a: Point, b: Point) -> i128 {
    i128::from(a[0]) * i128::from(b[0]) + i128::from(a[1]) * i128::from(b[1])
}
fn distance(a: Point, b: Point) -> f64 {
    (a[0].abs_diff(b[0]) as f64).hypot(a[1].abs_diff(b[1]) as f64)
}
fn coord(p: [i64; 3]) -> Point {
    [p[0], p[1]]
}
fn number(p: &Value, k: &str, default: f64, min: f64, max: f64) -> Result<f64> {
    p.get(k)
        .map_or(Some(default), Value::as_f64)
        .filter(|x| (min..=max).contains(x))
        .ok_or_else(|| format!("{k} 超出范围 {min} 到 {max}"))
}

// Two traces may join part-way along either line. Form the physical
// centerline graph first so a branch does not double-count common copper.
struct Trace<'a> {
    object: &'a Value,
    start: Point,
    stop: Point,
    face: i64,
    cuts: BTreeSet<Point>,
    width: i64,
}
impl Trace<'_> {
    fn direction(&self) -> Point {
        difference(self.stop, self.start)
    }
    fn at(&self, t: f64) -> Point {
        let delta = self.direction();
        std::array::from_fn(|i| self.start[i] + (t * delta[i] as f64).round() as i64)
    }
    fn nearest(&self, p: Point) -> Point {
        let dir = self.direction();
        self.at((dot(difference(p, self.start), dir) as f64 / dot(dir, dir) as f64).clamp(0., 1.))
    }
    fn overlaps(&self, min: Point, max: Point, margin: i64) -> bool {
        (0..2).all(|i| {
            self.start[i].max(self.stop[i]) + margin >= min[i]
                && self.start[i].min(self.stop[i]) - margin <= max[i]
        })
    }
    fn meet(&mut self, other: &mut Self, net: &mut Builder) {
        if self.face != other.face {
            return;
        }
        let (first, second) = (self.direction(), other.direction());
        let diameter = self.width + other.width;
        if !self.overlaps(
            std::array::from_fn(|i| other.start[i].min(other.stop[i])),
            std::array::from_fn(|i| other.start[i].max(other.stop[i])),
            diameter / 2 + 1,
        ) {
            return;
        }
        let offset = difference(other.start, self.start);
        let det = cross(first, second);
        if det != 0 {
            let between = |x: i128| (det.min(0)..=det.max(0)).contains(&x);
            if between(cross(offset, second)) && between(cross(offset, first)) {
                let point = self.at(cross(offset, second) as f64 / det as f64);
                self.cuts.insert(point);
                other.cuts.insert(point);
                return;
            }
        }
        // For collinear overlap all common endpoints split both tracks.
        // If only copper edges touch, bridge their nearest centerline points.
        let choices = [
            (self.start, other.nearest(self.start)),
            (self.stop, other.nearest(self.stop)),
            (self.nearest(other.start), other.start),
            (self.nearest(other.stop), other.stop),
        ];
        let mut exact = false;
        for (a, b) in choices {
            if a == b {
                self.cuts.insert(a);
                other.cuts.insert(b);
                exact = true;
            }
        }
        if exact {
            return;
        }
        if let Some((a, b)) = choices
            .into_iter()
            .min_by(|(a, b), (c, d)| distance(*a, *b).total_cmp(&distance(*c, *d)))
            && distance(a, b) <= diameter as f64 / 2. + 1.
            && contact(self.object, other.object)
        {
            self.cuts.insert(a);
            other.cuts.insert(b);
            net.bridge(a, b, self.face, self.object);
        }
    }
}

struct Land<'a> {
    object: &'a Value,
    center: Point,
    face: i64,
    radius: i64,
}
fn contact(a: &Value, b: &Value) -> bool {
    // Only called for objects already projected onto the same copper layer.
    // A via's endpoint list does not enumerate its intermediate annuli.
    let mut pair = [a.clone(), b.clone()];
    for o in &mut pair {
        if let Some(values) = o.as_object_mut() {
            values.remove("layers");
            values.remove("end_layer");
            values.insert("layer".into(), json!("F.Cu"));
        }
    }
    let (contacts, unknown) = geometry::connectivity_contacts(&pair, &[]);
    unknown.is_empty() && !contacts.is_empty()
}

#[derive(Default)]
struct Builder {
    network: Network,
    node_ids: BTreeMap<[i64; 3], usize>,
    edges: BTreeMap<(usize, usize), Link>,
    ambiguous: BTreeSet<String>,
}
impl Builder {
    fn node(&mut self, p: Point, face: i64) -> usize {
        let key = [p[0], p[1], face];
        *self.node_ids.entry(key).or_insert_with(|| {
            self.network.nodes.push(key);
            self.network.nodes.len() - 1
        })
    }
    fn link(&mut self, a: usize, b: usize, width_nm: i64, drill_nm: i64, obj: &Value) {
        if a == b {
            return;
        }
        let key = (a.min(b), a.max(b));
        // Shared centerline intervals model one strip at their maximum
        // width. Overlapping pads and landing edges are ideal joints.
        if self
            .edges
            .get(&key)
            .is_some_and(|old| old.width_nm == 0 || (width_nm != 0 && old.width_nm >= width_nm))
        {
            return;
        }
        self.edges.insert(
            key,
            Link {
                a,
                b,
                width_nm,
                drill_nm,
                object_id: obj["id"].as_str().unwrap_or_default().into(),
            },
        );
    }
    fn bridge(&mut self, a: Point, b: Point, face: i64, obj: &Value) {
        let from = self.node(a, face);
        let to = self.node(b, face);
        self.link(from, to, 0, 0, obj);
    }
    fn land<'a>(
        &mut self,
        o: &'a Value,
        lands: &mut Vec<Land<'a>>,
        layers: &[String],
    ) -> Result<()> {
        let point = xy(o);
        let (lo, hi) = stackup::span(o, layers).ok_or("导电孔或焊盘层对无效")?;
        let face = terminal_layer(o, layers)?;
        let active = mask_for(o, layers)?;
        let node = self.node(point, i64::try_from(face).unwrap());
        let drill = n(o, "drill", 0);
        let via = o["type"] == "via";
        if via && (drill <= 0 || drill >= n(o, "diameter", 600_000)) {
            return Err("过孔缺少有效孔径，无法求解".into());
        }
        if o.get("contours").is_some() || o["plated"] == false || o["mount"] == "np_thru_hole" {
            return Err("此求解器不支持自定义多轮廓焊盘或非金属化导电孔".into());
        }
        if !via {
            for name in [o["name"].as_str(), o["id"].as_str()]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
            {
                if let Some(previous) = self.network.pads.insert(name.into(), node)
                    && previous != node
                {
                    self.ambiguous.insert(name.into());
                }
            }
        }
        let radius = if via {
            super::positive(o, "diameter", 600_000)?
        } else {
            super::positive(o, "w", 0)?.max(super::positive(o, "h", 0)?)
        };
        let mut previous = None;
        for index in lo..=hi {
            let face = i64::try_from(index).unwrap();
            let current = if active & bit(index) != 0 {
                lands.push(Land {
                    object: o,
                    center: point,
                    face,
                    radius,
                });
                self.node(point, face)
            } else {
                // A plated pad may omit the inner annulus. Keep a private
                // barrel node for dielectric delay without joining the sheet.
                self.network.nodes.push([point[0], point[1], face]);
                self.network.nodes.len() - 1
            };
            if let Some(before) = previous {
                self.link(before, current, radius, drill, o);
            }
            previous = Some(current);
        }
        Ok(())
    }
    fn build(mut self, mut tracks: Vec<Trace<'_>>, lands: &mut [Land<'_>]) -> Result<Network> {
        // Each plated barrel yields one annulus per layer. Keep the contact
        // search local instead of comparing all projected annuli pairwise.
        lands.sort_by_key(|l| l.face);
        let mut first = 0;
        for (i, land) in lands.iter().enumerate() {
            if land.face != lands[first].face {
                first = i;
            }
            if self.edges.len() > 32_768 {
                return Err("接触点过多，请分段求解".into());
            }
            for other in &lands[first..i] {
                if distance(land.center, other.center) <= (land.radius + other.radius) as f64
                    && contact(land.object, other.object)
                {
                    self.bridge(land.center, other.center, land.face, land.object);
                }
            }
            for t in &mut tracks {
                if t.face == land.face
                    && t.overlaps(land.center, land.center, land.radius + t.width / 2 + 1)
                    && contact(t.object, land.object)
                {
                    let hit = t.nearest(land.center);
                    t.cuts.insert(hit);
                    self.bridge(land.center, hit, land.face, land.object);
                }
            }
        }
        let mut remaining = 65_536usize;
        for index in 0..tracks.len() {
            let (first, rest) = tracks.split_at_mut(index);
            for prior in first {
                let was = prior.cuts.len();
                rest[0].meet(prior, &mut self);
                remaining = remaining
                    .checked_sub(prior.cuts.len() - was)
                    .ok_or("网络交点过多，请分段求解")?;
            }
            remaining = remaining
                .checked_sub(rest[0].cuts.len())
                .ok_or("网络交点过多，请分段求解")?;
            if self.edges.len() > 32_768 {
                return Err("接触点过多，请分段求解".into());
            }
        }
        for t in tracks {
            let dir = t.direction();
            let mut cuts: Vec<_> = t.cuts.into_iter().collect();
            cuts.sort_by_key(|&p| dot(difference(p, t.start), dir));
            for points in cuts.windows(2) {
                let first = self.node(points[0], t.face);
                let last = self.node(points[1], t.face);
                self.link(first, last, t.width, 0, t.object);
            }
        }
        for name in self.ambiguous {
            self.network.pads.remove(&name);
        }
        self.network.links = self.edges.into_values().collect();
        Ok(self.network)
    }
}

pub(super) fn terminal_layer(o: &Value, layers: &[String]) -> Result<usize> {
    let (lo, hi) = stackup::span(o, layers).ok_or("焊盘或孔未指定有效铜层")?;
    if lo != hi && n(o, "drill", 0) <= 0 {
        return Err("无钻孔的多层焊盘无法确定端口所在层，请按铜层拆分焊盘".into());
    }
    Ok(stackup::index(layer(o), layers)
        .filter(|i| (lo..=hi).contains(i) && super::routing::on_layer(o, &layers[*i]))
        .unwrap_or(lo))
}

pub(super) fn network(data: &Value, net: &str) -> Result<Network> {
    traces::safe_coords(data)?;
    stackup::validate(data)?;
    let layers = stackup::names(data);
    if rows(data)
        .filter(|o| o["net"] == net && matches!(o["type"].as_str(), Some("track" | "pad" | "via")))
        .count()
        > 4096
    {
        return Err("单网模型超过 4096 个铜图元，请分段分析".into());
    }
    let mut builder = Builder::default();
    let mut tracks = vec![];
    let mut lands = vec![];
    for o in rows(data).filter(|o| o["net"] == net) {
        match o["type"].as_str() {
            Some("track") => {
                if o.get("pts").is_some() || o.get("mid_x").is_some() {
                    return Err("当前电路模型仅支持直线分段，请先离散化曲线".into());
                }
                let (start, stop) = (xy(o), end(o));
                if start == stop {
                    continue;
                }
                tracks.push(Trace {
                    object: o,
                    start,
                    stop,
                    face: i64::try_from(stackup::index(layer(o), &layers).ok_or("走线铜层无效")?)
                        .unwrap(),
                    cuts: BTreeSet::from([start, stop]),
                    width: super::positive(o, "width", 250_000)?,
                });
            }
            Some("pad" | "via") => builder.land(o, &mut lands, &layers)?,
            Some("zone") if copper::is_plane(o) => {
                return Err(format!("网络 {net} 包含覆铜，中心线模型不能求解平面电流"));
            }
            _ => {}
        }
    }
    builder.build(tracks, &mut lands)
}

// Both DC and steady-state heat flow give a symmetric, positive definite
// network once the reference (source or air temperature) is fixed.
#[derive(Default)]
pub(super) struct Matrix {
    pub(super) diagonal: Vec<f64>,
    edges: Vec<(usize, usize, f64)>,
    pub(super) rhs: Vec<f64>,
}
impl Matrix {
    pub(super) fn new(size: usize) -> Self {
        Self {
            diagonal: vec![0.; size],
            rhs: vec![0.; size],
            edges: vec![],
        }
    }
    pub(super) fn couple(&mut self, i: usize, j: usize, weight: f64) {
        self.diagonal[i] += weight;
        self.diagonal[j] += weight;
        self.edges.push((i, j, weight));
    }
    fn mul(&self, source: &[f64], dest: &mut [f64]) {
        for (index, out) in dest.iter_mut().enumerate() {
            *out = self.diagonal[index] * source[index];
        }
        for &(i, j, weight) in &self.edges {
            dest[i] -= weight * source[j];
            dest[j] -= weight * source[i];
        }
    }
    // Jacobi-preconditioned conjugate gradients. Recompute the residual
    // explicitly before reporting convergence, even after GPU preiteration.
    pub(super) fn solve(&self, values: &mut [f64]) -> Result<(usize, f64)> {
        fn inner(a: &[f64], b: &[f64]) -> f64 {
            a.iter().zip(b).map(|(x, y)| x * y).sum()
        }
        let len = self.rhs.len();
        let mut residual = vec![0.; len];
        let mut direction = vec![0.; len];
        let mut product = vec![0.; len];
        let tol = 1e-9 * inner(&self.rhs, &self.rhs).sqrt().max(1e-12);
        let mut last = 0.;
        let mut verify = true;
        for step in 0..=(len * 4 + 8).min(10000) {
            if verify {
                self.mul(values, &mut product);
                for i in 0..len {
                    residual[i] = self.rhs[i] - product[i];
                }
                let norm = inner(&residual, &residual).sqrt();
                if norm <= tol {
                    return Ok((step, norm));
                }
                last = 0.;
            }
            let scale: f64 = residual
                .iter()
                .zip(&self.diagonal)
                .map(|(v, d)| v * v / d)
                .sum();
            let ratio = if last > 0. { scale / last } else { 0. };
            for i in 0..len {
                direction[i] = residual[i] / self.diagonal[i] + ratio * direction[i];
            }
            self.mul(&direction, &mut product);
            let denom = inner(&direction, &product);
            if denom <= 0. || !denom.is_finite() {
                break;
            }
            let alpha = scale / denom;
            for i in 0..len {
                values[i] += alpha * direction[i];
                residual[i] -= alpha * product[i];
            }
            verify = inner(&residual, &residual) <= tol * tol;
            last = scale;
        }
        Err("求解器未收敛，请检查几何、边界条件或激励".into())
    }
}

struct Loss {
    start: Point,
    stop: Point,
    watts: f64,
}
struct Supply {
    graph: Network,
    source: usize,
    group: Vec<usize>,
    reachable: Vec<bool>,
}

fn find(parents: &mut [usize], mut i: usize) -> usize {
    while i != parents[i] {
        parents[i] = parents[parents[i]];
        i = parents[i];
    }
    i
}
impl Supply {
    fn new(graph: Network, source: &str) -> Result<Self> {
        let source = *graph
            .pads
            .get(source)
            .ok_or_else(|| format!("当前网络找不到唯一的电源焊盘 {source}"))?;
        let mut group: Vec<_> = (0..graph.nodes.len()).collect();
        let mut adjacent = vec![Vec::new(); group.len()];
        for edge in &graph.links {
            adjacent[edge.a].push(edge.b);
            adjacent[edge.b].push(edge.a);
            if edge.width_nm == 0 {
                let root = find(&mut group, edge.a);
                let other = find(&mut group, edge.b);
                group[other] = root;
            }
        }
        for node in 0..group.len() {
            group[node] = find(&mut group, node);
        }
        let mut reachable = vec![false; group.len()];
        let mut queue = VecDeque::from([source]);
        reachable[source] = true;
        while let Some(from) = queue.pop_front() {
            for &next in &adjacent[from] {
                if !reachable[next] {
                    reachable[next] = true;
                    queue.push_back(next);
                }
            }
        }
        Ok(Self {
            source: group[source],
            graph,
            group,
            reachable,
        })
    }
    fn model(&self, material: &Material) -> (Matrix, Vec<(&Link, f64)>) {
        let mut matrix = Matrix::new(self.group.len());
        let mut conductors = vec![];
        for edge in &self.graph.links {
            let (first, second) = (self.group[edge.a], self.group[edge.b]);
            if first == second || !self.reachable[first] {
                continue;
            }
            let a = self.graph.nodes[edge.a][2] as usize;
            let b = self.graph.nodes[edge.b][2] as usize;
            let resistance = if edge.drill_nm > 0 {
                // Finished bore radius r, plated outward by the wall thickness.
                let area = std::f64::consts::PI
                    * material.plating
                    * (edge.drill_nm as f64 * 1e-9 + material.plating);
                resistivity(material.temp_c)
                    * material.depths[a].abs_diff(material.depths[b]) as f64
                    * 1e-9
                    / area
            } else {
                let length = distance(
                    coord(self.graph.nodes[edge.a]),
                    coord(self.graph.nodes[edge.b]),
                );
                resistivity(material.temp_c) * length
                    / (edge.width_nm as f64 * material.thickness[a])
            };
            matrix.couple(first, second, 1. / resistance);
            conductors.push((edge, resistance));
        }
        matrix
            .edges
            .retain(|&(i, j, _)| i != self.source && j != self.source);
        matrix.diagonal[self.source] = 1.;
        for value in &mut matrix.diagonal {
            if *value == 0. {
                *value = 1.;
            }
        }
        (matrix, conductors)
    }
}
const RESISTIVITY: f64 = 1.7241e-8;
// International annealed copper standard, 20 °C reference.
// https://nvlpubs.nist.gov/nistpubs/Legacy/circ/nbscircular31e2.pdf#page=18
const COPPER_ALPHA: f64 = 0.00393;
pub(super) fn resistivity(temp_c: f64) -> f64 {
    RESISTIVITY * (1. + COPPER_ALPHA * (temp_c - 20.))
}
pub(super) struct Material {
    pub(super) layers: Vec<String>,
    pub(super) depths: Vec<i64>,
    pub(super) thickness: Vec<f64>,
    substrate: f64,
    copper: f64,
    pub(super) plating: f64,
    pub(super) temp_c: f64,
}
impl Material {
    pub(super) fn new(data: &Value, p: &Value) -> Result<Self> {
        stackup::validate(data)?;
        let layers = stackup::names(data);
        let depths = stackup::positions_nm(data, &layers);
        let board = number(
            data,
            "board_thickness_nm",
            stackup::default_thickness(layers.len()) as f64,
            10_000.,
            50_000_000.,
        )? * 1e-9;
        let copper = number(p, "copper_um", 35., 1., 500.)? * 1e-6;
        let plating = number(p, "via_plating_um", 20., 1., 250.)? * 1e-6;
        let thickness: Vec<_> = layers
            .iter()
            .map(|l| stackup::copper_nm(data, l).map_or(copper, |v| v as f64 * 1e-9))
            .collect();
        let substrate = board - thickness.iter().sum::<f64>();
        // Outer depths are the board surfaces. Inner depths are copper
        // midplanes. Include user-supplied default thickness in this check.
        let extent = |i: usize| {
            if i == 0 || i + 1 == thickness.len() {
                thickness[i]
            } else {
                thickness[i] * 0.5
            }
        };
        if substrate <= 1e-15
            || depths
                .windows(2)
                .enumerate()
                .any(|(i, z)| (z[1] - z[0]) as f64 * 1e-9 <= extent(i) + extent(i + 1) + 1e-15)
        {
            return Err("叠层铜厚之和必须小于板厚，且相邻铜层不能重叠，请核对铜厚与层间距".into());
        }
        Ok(Self {
            layers,
            depths,
            thickness,
            substrate,
            copper,
            plating,
            temp_c: number(p, "copper_temp_c", 20., -100., 500.)?,
        })
    }
}

fn power(data: &Value, p: &Value, material: &Material, losses: &mut Vec<Loss>) -> Result<Value> {
    let net = text(p, "net")?;
    let source = text(p, "source")?;
    let requested = p["loads"]
        .as_array()
        .filter(|v| !v.is_empty() && v.len() <= 1024)
        .ok_or("需要 1 到 1024 个负载焊盘及电流")?;
    let planes = rows(data)
        .filter(|o| o["net"] == net && copper::is_plane(o))
        .count();
    if p.get("pi_model").is_some_and(|v| v != "sheet") {
        return Err("pi_model 仅支持 sheet，自动选择模型请省略该参数".into());
    }
    if planes > 0 || p.get("pi_model").is_some() || p.get("sheet_cells").is_some() {
        return sheet::solve(data, p, material, planes, losses);
    }
    let supply = Supply::new(network(data, net)?, source)?;
    let (mut matrix, edges) = supply.model(material);
    let mut loads = vec![];
    let mut missing = vec![];
    let mut total = 0.;
    for request in requested {
        let pad = text(request, "pad")?;
        let current = number(request, "current_a", -1., 0., 10000.)?;
        let id = *supply
            .graph
            .pads
            .get(pad)
            .ok_or_else(|| format!("当前网络找不到唯一的负载焊盘 {pad}"))?;
        if supply.graph.pads[source] == id {
            return Err("电源和负载不能使用同一焊盘".into());
        }
        if !supply.reachable[id] {
            missing.push(pad);
        }
        let index = supply.group[id];
        if index != supply.source {
            matrix.rhs[index] += current;
        }
        loads.push((pad, index, current));
        total += current;
    }
    let limit = number(p, "max_drop_mv", 20., 0., 1e6)?;
    if !missing.is_empty() {
        return Ok(
            json!({"model":"centerline_dc","status":"disconnected","connected":false,"passed":false,"net":net,"source":source,
            "backend":"cpu","unconnected_pads":missing,"max_drop_mv":null,"total_current_a":total,"loads":requested,
            "message":"电源与负载在中心线网络中不连通，未计算压降与焦耳热"}),
        );
    }
    let mut volts = vec![0.; matrix.rhs.len()];
    let (iterations, residual) = matrix.solve(&mut volts)?;
    let mut worst = 0.0_f64;
    let mut expected = 0.;
    let loads: Vec<_> = loads
        .into_iter()
        .map(|(pad, i, current)| {
            let drop = volts[i] * 1000.;
            worst = worst.max(drop);
            expected += current * volts[i];
            json!({"pad":pad,"node":i,"current_a":current,"drop_mv":drop,"passed":drop<=limit})
        })
        .collect();
    let mut loss = [0.; 2];
    let mut segments = vec![];
    for (edge, resistance) in edges {
        let dv = volts[supply.group[edge.a]] - volts[supply.group[edge.b]];
        let current = dv / resistance;
        let watts = current * dv;
        loss[usize::from(edge.drill_nm > 0)] += watts;
        let start = supply.graph.nodes[edge.a];
        let stop = supply.graph.nodes[edge.b];
        if watts > 0. {
            losses.push(Loss {
                start: coord(start),
                stop: coord(stop),
                watts,
            });
        }
        segments.push(
            json!({"object_id":edge.object_id,"from_node":supply.group[edge.a],"to_node":supply.group[edge.b],"from_nm":coord(start),"to_nm":coord(stop),
            "layer":if edge.drill_nm>0{"via"}else{material.layers[start[2] as usize].as_str()},
            "layer_from":material.layers[start[2] as usize],"layer_to":material.layers[stop[2] as usize],
            "z_from_nm":material.depths[start[2] as usize],"z_to_nm":material.depths[stop[2] as usize],
            "copper_um":if edge.drill_nm>0{material.plating}else{material.thickness[start[2] as usize]}*1e6,
            "resistance_ohm":resistance,"current_a":current,"loss_w":watts,"drop_mv":dv*1000.}),
        );
    }
    let sum = loss[0] + loss[1];
    if (expected - sum).abs() > expected.abs().max(1e-10) * 1e-5 {
        return Err("直流网络功率不守恒".into());
    }
    Ok(
        json!({"model":"centerline_dc","net":net,"source":source,"source_node":supply.source,"total_current_a":total,"loads":loads,"status":"solved","connected":true,
        "trace_loss_w":loss[0],"via_loss_w":loss[1],"copper_loss_w":sum,"max_drop_mv":worst,"limit_mv":limit,
        "passed":worst<=limit,"backend":"cpu","iterations":iterations,"residual_a":residual,
        "nodes":supply.graph.nodes.len(),"edges":segments.len(),"segments":segments,
        "copper_um":material.copper*1e6,"resistivity_ohm_m":resistivity(material.temp_c),"via_plating_um":material.plating*1e6,
        "copper_temp_c": material.temp_c,"copper_alpha_per_k":COPPER_ALPHA,"resistivity_20c_ohm_m":RESISTIVITY,
        "assumptions":"直流中心线电阻网，按统一铜温线性修正 20 ℃ 参考电阻率。焊盘接触视为等势，过孔按镀铜圆筒估算，单网模型忽略电源内阻、连接器、地回路、频率和局部温差。"}),
    )
}

// One temperature per planar cell, with local sheet conductance based on
// board coverage and copper fill. Supersampling forms unions rather than
// summing intersecting artwork, including the tessellated copper pours.
pub(super) const SAMPLE: usize = 4;
// The low 64 bits are independent copper masks. Board occupancy and
// subtractive stamps must not alias the last physical copper plane.
pub(super) type Raster = u128;
pub(super) const MASK: Raster = 1 << stackup::MAX_COPPER;
pub(super) const ERASE: Raster = MASK << 1;
pub(super) fn bit(face: usize) -> Raster {
    1 << face
}
pub(super) fn mask_for(o: &Value, layers: &[String]) -> Result<Raster> {
    let (lo, hi) = stackup::span(o, layers).ok_or("铜层或层对无效")?;
    if o["type"] == "pad" && o["layers"].is_array() {
        let mask = (lo..=hi)
            .filter(|&i| super::routing::on_layer(o, &layers[i]))
            .fold(0, |v, i| v | bit(i));
        if mask == 0 {
            return Err("无铜层的焊盘".into());
        }
        return Ok(mask);
    }
    Ok(bit(hi + 1) - bit(lo))
}
pub(super) fn drill_mask(o: &Value, layers: &[String]) -> Result<Raster> {
    if o["mount"] == "np_thru_hole" || o["plated"] == false {
        return Ok(0);
    }
    let (lo, hi) = stackup::span(o, layers).ok_or("孔缺少有效铜层跨度")?;
    let faces = bit(hi + 1) - bit(lo);
    Ok(if faces == bit(layers.len()) - 1 {
        0
    } else {
        ERASE | faces
    })
}
const FR4_K: f64 = 0.23;
const CU_K: f64 = 400.;
const WARMUP: usize = 2500;
type Position = [f64; 2];
fn pos(p: Point) -> Position {
    p.map(|v| v as f64)
}

pub(super) struct Mesh {
    pub(super) cols: usize,
    pub(super) rows: usize,
    pub(super) origin: Position,
    pub(super) step: Position,
    area: Vec<f64>,
    sheet: Vec<f64>,
    copper_area: Vec<f64>,
}

impl Mesh {
    pub(super) fn new(data: &Value) -> Result<(Self, Vec<Raster>)> {
        Self::with_cells(data, Some(64))
    }
    fn with_cells(data: &Value, long_edge: Option<usize>) -> Result<(Self, Vec<Raster>)> {
        let outline: Vec<_> = copper::board(data)?
            .iter()
            .map(|p| [p.x as f64, p.y as f64])
            .collect();
        let (min, max) = box_of(&outline);
        let span = [max[0] - min[0], max[1] - min[1]];
        let length = span[0].max(span[1]);
        let divisions =
            long_edge.unwrap_or_else(|| ((length / 100_000.).ceil() as usize).clamp(96, 384));
        let pitch = length / divisions as f64;
        if pitch <= 0. || span[0].min(span[1]) < pitch / 2. {
            return Err("板框无效或长宽比过大".into());
        }
        let [cols, rows] = span.map(|d| ((d / pitch).ceil() as usize).min(divisions));
        let mut raster = vec![0; cols * rows * SAMPLE * SAMPLE];
        let mesh = Self {
            cols,
            rows,
            origin: [min[0], max[1]],
            step: [span[0] / cols as f64, span[1] / rows as f64],
            area: vec![0.; cols * rows],
            sheet: vec![0.; cols * rows],
            copper_area: vec![],
        };
        mesh.polygon(&mut raster, &outline, MASK);
        Ok((mesh, raster))
    }
    fn grid(&self, p: Position) -> Position {
        [
            (p[0] - self.origin[0]) / self.step[0],
            (self.origin[1] - p[1]) / self.step[1],
        ]
    }
    pub(super) fn center(&self, i: usize) -> Position {
        [
            self.origin[0] + (i % self.cols) as f64 * self.step[0] + self.step[0] / 2.,
            self.origin[1] - (i / self.cols) as f64 * self.step[1] - self.step[1] / 2.,
        ]
    }
    fn bounds(&self, min: Position, max: Position) -> [usize; 4] {
        let indices = |p| {
            let [col, row] = self.grid(p);
            [
                (col * SAMPLE as f64) as usize,
                (row * SAMPLE as f64) as usize,
            ]
        };
        let [left, bottom] = indices(min);
        let [right, top] = indices(max);
        [
            left,
            top,
            (right.saturating_add(1)).min(self.cols * SAMPLE),
            (bottom.saturating_add(1)).min(self.rows * SAMPLE),
        ]
    }
    pub(super) fn polygon(&self, raster: &mut [Raster], path: &[Position], value: Raster) {
        if path.len() < 3 {
            return;
        }
        let (min, max) = box_of(path);
        let [_, top, _, bottom] = self.bounds(min, max);
        let mut hits = Vec::with_capacity(path.len());
        for row in top..bottom {
            let y = self.origin[1] - (row as f64 + 0.5) * self.step[1] / SAMPLE as f64;
            hits.clear();
            let mut prev = path[path.len() - 1];
            for &next in path {
                if (prev[1] > y) != (next[1] > y) {
                    let x = prev[0] + (y - prev[1]) * (next[0] - prev[0]) / (next[1] - prev[1]);
                    let col =
                        ((x - self.origin[0]) / self.step[0] * SAMPLE as f64 - 0.5).ceil() as usize;
                    hits.push(col.min(self.cols * SAMPLE));
                }
                prev = next;
            }
            hits.sort_unstable();
            for pair in hits.chunks_exact(2) {
                let begin = row * self.cols * SAMPLE;
                for cell in &mut raster[begin + pair[0]..begin + pair[1]] {
                    *cell |= value;
                }
            }
        }
    }
    pub(super) fn stamp(
        &self,
        raster: &mut [Raster],
        a: Position,
        b: Position,
        r: f64,
        value: Raster,
    ) {
        let min = std::array::from_fn(|i| a[i].min(b[i]) - r);
        let max = std::array::from_fn(|i| a[i].max(b[i]) + r);
        let [left, top, right, bottom] = self.bounds(min, max);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let squared = (dx * dx + dy * dy).max(1.);
        for row in top..bottom {
            let ry = self.origin[1] - (row as f64 + 0.5) * self.step[1] / SAMPLE as f64 - a[1];
            for col in left..right {
                let rx = self.origin[0] + (col as f64 + 0.5) * self.step[0] / SAMPLE as f64 - a[0];
                let t = ((rx * dx + ry * dy) / squared).clamp(0., 1.);
                if (rx - dx * t).powi(2) + (ry - dy * t).powi(2) <= r * r {
                    let cell = &mut raster[row * self.cols * SAMPLE + col];
                    if value == 0 {
                        *cell = 0;
                    } else if value & ERASE != 0 {
                        *cell &= !value;
                    } else {
                        *cell |= value;
                    }
                }
            }
        }
    }
    fn coverage(
        &mut self,
        data: &Value,
        mut raster: Vec<Raster>,
        material: &Material,
    ) -> Result<()> {
        self.copper_area = vec![0.; material.layers.len()];
        for o in rows(data).filter(|o| {
            matches!(o["type"].as_str(), Some("zone" | "track" | "pad" | "via"))
                && o["mount"] != "np_thru_hole"
                && o["plated"] != false
        }) {
            let side = mask_for(o, &material.layers)?;
            let center = pos(xy(o));
            match o["type"].as_str() {
                Some("zone") => {
                    let polygons = o["filled_polygons"]
                        .as_array()
                        .ok_or("请先重铺铜区再运行热仿真")?;
                    for poly in polygons {
                        let path = poly
                            .as_array()
                            .ok_or("铜区轮廓无效")?
                            .iter()
                            .map(|p| Some([p[0].as_f64()?, p[1].as_f64()?]))
                            .collect::<Option<Vec<_>>>()
                            .ok_or("铜区顶点无效")?;
                        self.polygon(&mut raster, &path, side);
                    }
                }
                Some("track") => {
                    if o.get("pts").is_some() || o.get("mid_x").is_some() {
                        return Err("热网格暂不支持圆弧走线，请先离散化".into());
                    }
                    self.stamp(
                        &mut raster,
                        center,
                        pos(end(o)),
                        n(o, "width", 250_000) as f64 / 2.,
                        side,
                    );
                }
                Some("via") => self.stamp(
                    &mut raster,
                    center,
                    center,
                    n(o, "diameter", 600_000) as f64 / 2.,
                    side,
                ),
                Some("pad") if o["shape"] == "polygon" => {
                    let path = geometry::pad_polygon(o).ok_or("热网格的焊盘轮廓无效")?;
                    self.polygon(
                        &mut raster,
                        &path.into_iter().map(pos).collect::<Vec<_>>(),
                        side,
                    );
                }
                Some("pad") if o["mount"] != "np_thru_hole" => {
                    self.polygon(&mut raster, &rectangle(o)?, side);
                }
                _ => {}
            }
        }
        for o in rows(data)
            .filter(|o| matches!(o["type"].as_str(), Some("pad" | "via")) && n(o, "drill", 0) > 0)
        {
            let here = pos(xy(o));
            self.stamp(
                &mut raster,
                here,
                here,
                n(o, "drill", 0) as f64 / 2.,
                drill_mask(o, &material.layers)?,
            );
        }
        let portion = 1. / (SAMPLE * SAMPLE) as f64;
        for (i, &sample) in raster.iter().enumerate().filter(|(_, s)| **s & MASK != 0) {
            let cell =
                i / (self.cols * SAMPLE * SAMPLE) * self.cols + i % (self.cols * SAMPLE) / SAMPLE;
            let area = portion * self.step[0] * self.step[1] * 1e-18;
            let mut faces = sample & (MASK - 1);
            let mut copper = 0.;
            while faces != 0 {
                let index = faces.trailing_zeros() as usize;
                faces &= faces - 1;
                self.copper_area[index] += area;
                copper += material.thickness[index];
            }
            self.area[cell] += area;
            self.sheet[cell] += portion * (material.substrate * FR4_K + copper * CU_K);
        }
        if !self.area.iter().any(|x| *x > 0.) {
            return Err("热网格无有效板面".into());
        }
        Ok(())
    }
    fn matrix(&self, convection: f64) -> Matrix {
        let mut matrix = Matrix::new(self.area.len());
        for (i, &area) in self.area.iter().enumerate() {
            if area == 0. {
                matrix.diagonal[i] = 1.;
                continue;
            }
            matrix.diagonal[i] += 2. * convection * area;
            let mut connect = |j, axis: usize| {
                if self.area[j] > 0. {
                    let harmonic = 2. / (1. / self.sheet[i] + 1. / self.sheet[j]);
                    matrix.couple(i, j, harmonic * self.step[1 - axis] / self.step[axis]);
                }
            };
            if i % self.cols > 0 {
                connect(i - 1, 0);
            }
            if i >= self.cols {
                connect(i - self.cols, 1);
            }
        }
        matrix
    }
    fn nearest_cell(&self, point: Position) -> Result<usize> {
        let [x, y] = self.grid(point);
        if x < 0. || y < 0. || x > self.cols as f64 || y > self.rows as f64 {
            return Err("热源位于板框以外".into());
        }
        let index = (y as usize).min(self.rows - 1) * self.cols + (x as usize).min(self.cols - 1);
        let dest = if self.area[index] > 0. {
            index
        } else {
            let dist = |i| {
                let p = self.center(i);
                (p[0] - point[0]).hypot(p[1] - point[1])
            };
            (0..self.area.len())
                .filter(|&i| self.area[i] > 0. && dist(i) < self.step[0].max(self.step[1]) * 2.)
                .min_by(|&a, &b| dist(a).total_cmp(&dist(b)))
                .ok_or("热源位于板框外或空洞内")?
        };
        Ok(dest)
    }
    fn load(
        &self,
        data: &Value,
        p: &Value,
        losses: &[Loss],
        rhs: &mut [f64],
        packages: &mut [f64],
    ) -> Result<f64> {
        for loss in losses {
            let pieces = (distance(loss.start, loss.stop) / self.step[0].min(self.step[1]) * 2.)
                .ceil()
                .max(1.) as usize;
            if pieces > 10_000 {
                return Err("热源超出网格范围".into());
            }
            for part in 0..pieces {
                let ratio = (part as f64 + 0.5) / pieces as f64;
                let center = std::array::from_fn(|i| {
                    loss.start[i] as f64 + ratio * (loss.stop[i] - loss.start[i]) as f64
                });
                rhs[self.nearest_cell(center)?] += loss.watts / pieces as f64;
            }
        }
        let mut total = 0.;
        let mut names = BTreeSet::new();
        if let Some(list) = p.get("heat_sources") {
            for source in list
                .as_array()
                .filter(|v| v.len() <= 1024)
                .ok_or("热源应为最多 1024 项的数组")?
            {
                let name = text(source, "reference")?;
                if !names.insert(name) {
                    return Err(format!("热源 {name} 重复，请先合并同一器件的耗散功率"));
                }
                let mut parts =
                    rows(data).filter(|o| o["type"] == "footprint" && o["name"] == name);
                let part = parts
                    .next()
                    .ok_or_else(|| format!("未找到热源器件 {name}"))?;
                if parts.next().is_some() {
                    return Err(format!("热源位号 {name} 不唯一"));
                }
                let watts = number(source, "watts", -1., 0., 1e4)?;
                let capacity = number(source, "heat_capacity_j_k", 0., 0., 1e4)?;
                total += watts;
                let mut area = vec![0; self.area.len() * SAMPLE * SAMPLE];
                self.polygon(&mut area, &rectangle(part)?, MASK);
                let mut weights = vec![0.; self.area.len()];
                for (i, _) in area.iter().enumerate().filter(|(_, s)| **s != 0) {
                    let cell = i / (self.cols * SAMPLE * SAMPLE) * self.cols
                        + i % (self.cols * SAMPLE) / SAMPLE;
                    weights[cell] += self.area[cell];
                }
                let sum = weights.iter().sum::<f64>();
                if sum == 0. {
                    let at = self.nearest_cell(pos(xy(part)))?;
                    rhs[at] += watts;
                    packages[at] += capacity;
                } else {
                    for ((load, extra), fraction) in
                        rhs.iter_mut().zip(packages.iter_mut()).zip(weights)
                    {
                        *load += watts * fraction / sum;
                        *extra += capacity * fraction / sum;
                    }
                }
            }
        }
        Ok(total)
    }
}
fn box_of(path: &[Position]) -> (Position, Position) {
    path.iter().fold(
        ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
        |(lo, hi), pt| {
            (
                std::array::from_fn(|i| lo[i].min(pt[i])),
                std::array::from_fn(|i| hi[i].max(pt[i])),
            )
        },
    )
}
pub(super) fn rectangle(o: &Value) -> Result<[Position; 4]> {
    let w = i128::from(super::positive(o, "w", 0)?) / 2;
    let h = i128::from(super::positive(o, "h", 0)?) / 2;
    let center = pos(xy(o));
    Ok([(-w, -h), (w, -h), (w, h), (-w, h)].map(|pt| {
        let (dx, dy) = geometry::rotate(pt, n(o, "rotation", 0));
        [center[0] + dx as f64, center[1] + dy as f64]
    }))
}

fn gpu(mesh: &Mesh, m: &Matrix) -> Result<Vec<f64>> {
    let mut blocks = vec![[0.; 6]; mesh.area.len()];
    for &(i, j, k) in &m.edges {
        let axis = if i == j + 1 && mesh.cols > 1 { 0 } else { 2 };
        blocks[i][axis] = k as f32;
        blocks[j][axis + 1] = k as f32;
    }
    for (i, row) in blocks.iter_mut().enumerate() {
        if mesh.area[i] > 0. {
            row[4] = m.diagonal[i].recip() as f32;
            row[5] = m.rhs[i] as f32;
        }
    }
    Ok(metal::solve(mesh.cols, mesh.rows, &blocks, WARMUP)?
        .into_iter()
        .map(f64::from)
        .collect())
}

/// One operating point, with the solved copper losses of all participating
/// rails. The caller selects mutually compatible supply paths before summing.
pub(super) fn thermal_with_segments(data: &Value, p: &Value, segments: &[Value]) -> Result<Value> {
    traces::safe_coords(data)?;
    let mut losses = Vec::new();
    for seg in segments {
        let watts = number(seg, "loss_w", -1., 0., f64::MAX)?;
        if watts > 0. {
            let point = |key: &str| {
                serde_json::from_value::<Point>(seg[key].clone())
                    .ok()
                    .filter(|p| p.iter().all(|v| v.unsigned_abs() <= 2_000_000_000))
                    .ok_or_else(|| format!("导体损耗段的 {key} 坐标无效"))
            };
            losses.push(Loss {
                start: point("from_nm")?,
                stop: point("to_nm")?,
                watts,
            });
        }
    }
    thermal(data, p, &Material::new(data, p)?, &losses)
}

// A footprint without a specified loss is unknown, not a zero-watt source.
fn heat_coverage(data: &Value, p: &Value, mesh: &Mesh, temperatures: &[f64]) -> Value {
    let sources = p["heat_sources"].as_array().map_or(&[][..], Vec::as_slice);
    let known: BTreeSet<_> = sources
        .iter()
        .filter_map(|s| s["reference"].as_str())
        .collect();
    let mut unmodeled = Vec::new();
    let mut samples = Vec::new();
    for part in rows(data).filter(|o| o["type"] == "footprint") {
        let name = part["name"].as_str().unwrap_or_default();
        let board_temp = mesh
            .nearest_cell(pos(xy(part)))
            .ok()
            .map(|i| temperatures[i]);
        samples.push(
            json!({"reference":name,"board_at_center_c":board_temp,"modeled":known.contains(name)}),
        );
        if !known.contains(name) {
            unmodeled.push(if name.is_empty() {
                part["id"].as_str().unwrap_or("未命名器件")
            } else {
                name
            });
        }
    }
    unmodeled.sort_unstable();
    json!({
        "footprints":known.len()+unmodeled.len(),"modeled":known.len(),
        "sources":sources,"samples":samples,"unmodeled":unmodeled,"complete":unmodeled.is_empty(),
        "scope":"只统计器件耗散功率的录入情况。未录入的器件不作为热源，温度估计可能偏低。读数为稳态封装中心附近的板温，不代表结温。"
    })
}

fn thermal(data: &Value, p: &Value, material: &Material, losses: &[Loss]) -> Result<Value> {
    let ambient = number(p, "ambient_c", 25., -100., 250.)?;
    let limit = number(p, "max_temp_c", 70., -100., 500.)?;
    let convection = number(p, "convection_w_m2k", 10., 0.1, 5000.)?;
    let (mut mesh, raster) = Mesh::new(data)?;
    mesh.coverage(data, raster, material)?;
    let mut matrix = mesh.matrix(convection);
    let mut packages = vec![0.; mesh.area.len()];
    let components = mesh.load(data, p, losses, &mut matrix.rhs, &mut packages)?;
    let copper_loss = losses.iter().map(|v| v.watts).sum::<f64>();
    let total = components + copper_loss;
    let backend = p["backend"].as_str().unwrap_or("auto");
    let mut note = None;
    let zero = || vec![0.; mesh.area.len()];
    let (mut rise, device) = if backend == "cpu" {
        (zero(), "cpu")
    } else {
        match gpu(&mesh, &matrix) {
            Ok(values) => (values, "metal"),
            Err(e) if backend == "auto" => {
                note = Some(e);
                (zero(), "cpu")
            }
            Err(e) => return Err(e),
        }
    };
    let (iterations, residual) = matrix.solve(&mut rise)?;
    let weighted = mesh.area.iter().zip(&rise).map(|(a, d)| a * d).sum::<f64>();
    let area = mesh.area.iter().sum::<f64>();
    let balance = (total - 2. * convection * weighted).abs();
    if balance > 1e-6 * total.max(1e-8) {
        return Err("热平衡未收敛".into());
    }
    let (index, &peak) = rise
        .iter()
        .enumerate()
        .filter(|(i, _)| mesh.area[*i] > 0.)
        .max_by(|a, b| a.1.total_cmp(b.1))
        .ok_or("温度场为空")?;
    let temperatures: Vec<_> = rise.iter().map(|v| v + ambient).collect();
    let mask: Vec<_> = mesh.area.iter().map(|a| *a > 0.).collect();
    let bounds = [
        mesh.origin[0],
        mesh.origin[1] - mesh.step[1] * mesh.rows as f64,
        mesh.origin[0] + mesh.step[0] * mesh.cols as f64,
        mesh.origin[1],
    ]
    .map(|v| v / 1e6);
    let coverage:Vec<_>=material.layers.iter().enumerate().map(|(i,name)|json!({"layer":name,"z_nm":material.depths[i],"copper_um":material.thickness[i]*1e6,"copper_area_mm2":mesh.copper_area[i]*1e6})).collect();
    let mut report = json!({"layer_coverage":coverage,"backend":device,"model":"steady_state_2d_fvm","fallback":note,"iterations":iterations,"residual_w":residual,
        "gpu_iterations":if device=="metal"{WARMUP}else{0},"rows":mesh.rows,"cols":mesh.cols,"active_mask":mask,
        "temperatures_c":temperatures,"max_temp_c":peak+ambient,"mean_temp_c":ambient+weighted/area,
        "hotspot_mm":mesh.center(index).map(|v|v/1e6),"bounds_mm":bounds,"ambient_c":ambient,"convection_w_m2k":convection,
        "component_power_w":components,"copper_loss_w":copper_loss,"total_power_w":total,"balance_error_w":balance,
        "area_mm2":area*1e6,"fr4_w_mk":FR4_K,"copper_w_mk":CU_K,"copper_um":material.copper*1e6,
        "limit_c":limit,"passed":peak+ambient<=limit,"coverage":heat_coverage(data,p,&mesh,&temperatures),
        "assumptions":"二维稳态有限体积热网格，厚度方向各铜层等温、双面对流、板边绝热。按板框、孔、焊盘外接矩形、走线及覆铜估算面内导热，器件功耗在封装投影内分布。不含封装结温、辐射和气流场。启用 Metal 时先执行 GPU 预迭代，再用双精度 CPU 校正。"});
    if let Some(series) = transient::run(p, &mesh, &matrix, material, &rise, &packages)? {
        report["transient"] = series;
    }
    Ok(report)
}

pub(super) fn solve(data: &Value, p: &Value) -> Result<Value> {
    traces::safe_coords(data)?;
    let mut losses = vec![];
    let material = Material::new(data, p)?;
    let thermal_only = p["mode"] == "thermal"
        && (p.get("loads").is_none() || p["loads"].as_array().is_some_and(Vec::is_empty));
    let pi = if thermal_only {
        Value::Null
    } else {
        power(data, p, &material, &mut losses)?
    };
    let mut out = json!({"pi":pi});
    if p["mode"] != "pi" {
        let mut result = thermal(data, p, &material, &losses)?;
        if !thermal_only && out["pi"]["connected"] == false {
            result["passed"] = json!(false);
            result["message"] = json!("供电路径断开，热结果仅计入指定的器件功耗");
        }
        out["thermal"] = result;
    }
    Ok(out)
}
