//! A* planner in physical copper order. The raster is a search accelerator only.
//! Reject any path which fails the exact geometry checks before publishing.
use super::{
    HashSet, Result, Value, connectivity, constraints::automatic_layer, dim, end, geometry, id,
    items, json, layer, layer_rule, n, pair_clearance, positive, routing, rows, text, traces,
    via_limit, xy,
};
use crate::design::{
    engineering::channel::{ChannelMap, Hit},
    routing::channels::factor,
    stackup,
};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, BinaryHeap, HashMap},
};

type Point = [i64; 2];
const BLOCK: u32 = u32::MAX;
const MAX_CELLS: i64 = 1_500_000;

const DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (0, 1),
    (-1, 0),
    (0, -1),
    (1, 1),
    (-1, 1),
    (-1, -1),
    (1, -1),
];
#[derive(Clone, PartialEq)]
struct Config {
    // Width zero means that the net cannot be routed on this layer.
    width: Vec<i64>,
    diameter: i64,
    drill: i64,
    gap: Vec<i64>,
    edge: i64,
    holes: i64,
    step: i64,
    preferred_extra: i64,
}
impl Config {
    fn new(rules: &Value, p: &Value, count: usize) -> Result<Self> {
        let diameter = positive(
            p,
            "via_diameter",
            n(rules, "min_via_diameter", 0).max(600_000),
        )?;
        let drill = positive(p, "via_drill", n(rules, "min_drill", 0).max(300_000))?;
        if count > 1
            && (diameter <= drill
                || diameter < n(rules, "min_via_diameter", 0)
                || drill < n(rules, "min_drill", 0)
                || diameter - drill < n(rules, "min_annular_ring", 0).saturating_mul(2))
        {
            return Err("换层过孔外径、钻孔或环宽不满足规则".into());
        }
        let step = positive(p, "grid_nm", 100_000)?;
        let width = positive(p, "width", 200_000)?;
        if (p.get("width").is_some() && step > width) || !(25_000..=250_000).contains(&step) {
            return Err("寻路网格须在 0.025 至 0.25 mm 内且不超过线宽".into());
        }
        let gap = dim(rules, "clearance", 150_000)?;
        Ok(Self {
            diameter,
            drill,
            width: vec![width; count],
            step,
            gap: vec![gap; count],
            edge: dim(rules, "board_edge_clearance", 250_000)?,
            holes: dim(rules, "hole_clearance", 0)?,
            preferred_extra: 0,
        })
    }
    fn for_net(mut self, data: &Value, net: &str, fixed: bool, layers: &[String]) -> Result<Self> {
        let rules = &data["rules"];
        // A reviewed application can request a larger minimum. Explicit user
        // settings still go through board validation and application DRC.
        let recommended = crate::design::application::recommended_width(data, net);
        for (i, l) in layers.iter().enumerate() {
            let rule = |key| layer_rule(rules, net, l, key);
            let max = rule("max_track_width");
            self.gap[i] = self.gap[i].max(rule("clearance"));
            if !fixed {
                self.width[i] =
                    routing::default_width(rules, net, l, self.width[i].max(recommended));
            }
            let width = self.width[i];
            if !automatic_layer(data, net, l)
                || width < rule("min_track_width")
                || (max > 0 && width > max)
                || width < 25_000
            {
                self.width[i] = 0;
            } else {
                self.step = self.step.min(width);
            }
        }
        if self.width.iter().all(|&w| w == 0) {
            return Err("没有满足线宽和网络规则的可用铜层".into());
        }
        Ok(self)
    }
}

// A sparse raster keeps empty inner planes cheap. Shared obstacles (board
// edges, through holes) need only one copy when all margins are identical.
const PAGE: usize = 256;
struct Plane(Vec<Option<Box<[u32; PAGE]>>>);
impl Plane {
    fn new(count: usize) -> Self {
        Self(vec![None; count.div_ceil(PAGE)])
    }
    fn read(&self, cell: usize) -> u32 {
        self.0[cell / PAGE]
            .as_ref()
            .map_or(0, |page| page[cell % PAGE])
    }
    fn mark(&mut self, cell: usize, token: u32) {
        let page = self.0[cell / PAGE].get_or_insert_with(|| Box::new([0; PAGE]));
        mark(&mut page[cell % PAGE], token);
    }
}
#[derive(Clone, Copy)]
struct Record {
    prev: usize,
    price: u32,
    used: u32,
}

struct Grid {
    cfg: Config,
    layers: Vec<String>,
    origin: Point,
    stride: usize,
    common: Plane,
    planes: Vec<Plane>,
    channels: ChannelMap,
    protected_faces: Vec<bool>,
    vias: Vec<u32>,
    nets: HashMap<String, u32>,
    active_net: String,
    budget: usize,
    limited: bool,
    // Oversized boards use a window around one airwire; another wire needs
    // its own window even when it has the same routing rules.
    local: bool,
    margin: i64,
    max_margin: i64,
}
fn half_size(o: &Value) -> Result<Point> {
    let mut size = [
        positive(o, "w", 1_800_000)? / 2,
        positive(o, "h", 1_800_000)? / 2,
    ];
    if n(o, "rotation", 0).rem_euclid(180) == 90 {
        size.swap(0, 1);
    } else if n(o, "rotation", 0).rem_euclid(90) != 0 {
        size = [size[0] + size[1]; 2];
    }
    Ok(size)
}
fn mark(slot: &mut u32, net: u32) {
    if *slot == 0 {
        *slot = net;
    } else if *slot != net {
        *slot = BLOCK;
    }
}
// All grid extents and indices are bounded by the 1,500,000-cell limit.
fn extent(value: usize) -> i32 {
    i32::try_from(value).expect("bounded routing grid")
}
impl Grid {
    // One virtual node per cell defers all outgoing via edges until
    // switching layers can actually improve the current search.
    fn depth(&self) -> usize {
        self.layers.len() + 1
    }
    fn face(&self, o: &Value) -> Option<usize> {
        stackup::index(layer(o), &self.layers)
    }
    fn new(
        data: &Value,
        cfg: Config,
        rules: &Value,
        net: &str,
        budget: usize,
        wire: &Value,
        requested_margin: i64,
    ) -> Result<Self> {
        let outline = rows(data)
            .find(|o| o["type"] == "outline")
            .ok_or("请先定义板框")?;
        let [hw, hh] = half_size(outline)?;
        let board_origin = [
            outline["x"].as_i64().ok_or("缺少中心")? - hw,
            outline["y"].as_i64().ok_or("缺少中心")? - hh,
        ];
        let dims = [2 * hw / cfg.step + 1, 2 * hh / cfg.step + 1];
        let local = i128::from(dims[0]) * i128::from(dims[1]) > i128::from(MAX_CELLS);
        let mut lo = [0, 0];
        let mut hi = [dims[0] - 1, dims[1] - 1];
        let mut margin = 0;
        let mut max_margin = 0;
        if local {
            let a = xy(&wire["from"]);
            let b = xy(&wire["to"]);
            for k in 0..2 {
                // Preserve the board grid phase while including both ends.
                lo[k] =
                    ((a[k].min(b[k]) - board_origin[k]).div_euclid(cfg.step)).clamp(0, dims[k] - 1);
                hi[k] = ((a[k].max(b[k]) - board_origin[k] + cfg.step - 1).div_euclid(cfg.step))
                    .clamp(0, dims[k] - 1);
            }
            let window = |margin: i64| {
                let left = [0, 1].map(|k| (lo[k] - margin).max(0));
                let right = [0, 1].map(|k| (hi[k] + margin).min(dims[k] - 1));
                let cells = i128::from(right[0] - left[0] + 1) * i128::from(right[1] - left[1] + 1);
                (left, right, cells)
            };
            if window(0).2 > i128::from(MAX_CELLS) {
                return Err("端点范围超出寻路预算，请分段布线或调整网格".into());
            }
            // Work out the maximum permitted window, but begin close to the
            // airwire and expand on failure. Exact checks use the full board.
            let (mut low, mut high) = (0, dims[0].max(dims[1]));
            while low < high {
                let mid = low + (high - low + 1) / 2;
                if window(mid).2 <= i128::from(MAX_CELLS) {
                    low = mid;
                } else {
                    high = mid - 1;
                }
            }
            max_margin = low;
            margin = requested_margin.min(max_margin);
            (lo, hi, _) = window(margin);
        }
        let cols = hi[0] - lo[0] + 1;
        let count = cols * (hi[1] - lo[1] + 1);
        if !(4..=MAX_CELLS).contains(&count) {
            return Err("板框或网格超出寻路预算，请调整网格".into());
        }
        let layers = connectivity::copper_layers(data);
        let (channels, protected_faces) = Self::protection(data, net, &layers);
        let mut grid = Self {
            origin: [0, 1].map(|k| board_origin[k] + lo[k] * cfg.step),
            layers,
            channels,
            protected_faces,
            planes: (0..cfg.width.len())
                .map(|_| Plane::new(count as usize))
                .collect(),
            common: Plane::new(count as usize),
            cfg,
            stride: cols as usize,
            vias: vec![0; count as usize],
            nets: HashMap::new(),
            active_net: net.to_owned(),
            budget,
            limited: false,
            local,
            margin,
            max_margin,
        };
        for o in rows(data) {
            grid.add(o, rules)?;
        }
        Ok(grid)
    }
    fn protection(data: &Value, net: &str, layers: &[String]) -> (ChannelMap, Vec<bool>) {
        let map = ChannelMap::new(data, net);
        let faces = layers
            .iter()
            .map(|l| map.bounds(l, 0).next().is_some())
            .collect();
        (map, faces)
    }
    // The grid can reuse obstacle cells across routing targets, but a net
    // must only be exempt from its own pair, including inferred pairs.
    fn retarget(&mut self, scene: &Value, net: &str) {
        if self.active_net != net {
            net.clone_into(&mut self.active_net);
            (self.channels, self.protected_faces) = Self::protection(scene, net, &self.layers);
        }
    }
    fn token(&mut self, net: &str) -> u32 {
        if net.is_empty() {
            return BLOCK;
        }
        let key = self.nets.len() as u32 + 1;
        *self.nets.entry(net.to_string()).or_insert(key)
    }
    fn node(&self, [x, y]: Point, face: usize) -> Option<usize> {
        let col = (x - self.origin[0] + self.cfg.step / 2).div_euclid(self.cfg.step);
        let row = (y - self.origin[1] + self.cfg.step / 2).div_euclid(self.cfg.step);
        if col < 0
            || row < 0
            || col as usize >= self.stride
            || row as usize >= self.vias.len() / self.stride
        {
            return None;
        }
        let result = self.depth() * (row as usize * self.stride + col as usize) + face;
        let [gx, gy] = self.point(result);
        // The route end cap must actually cover the point on the island.
        let radius = self.cfg.width[face] / 2;
        (radius > 0 && (gx - x).pow(2) + (gy - y).pow(2) <= radius.pow(2)).then_some(result)
    }
    fn point(&self, node: usize) -> Point {
        let index = node / self.depth();
        [
            self.origin[0] + i64::from(extent(index % self.stride)) * self.cfg.step,
            self.origin[1] + i64::from(extent(index / self.stride)) * self.cfg.step,
        ]
    }
    fn add_outline(&mut self, o: &Value) -> Result<()> {
        let mut path: Vec<Point> = o["points"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Some([v[0].as_i64()?, v[1].as_i64()?]))
            .collect();
        if path.is_empty() {
            let [x, y] = xy(o);
            let [hw, hh] = half_size(o)?;
            path = vec![
                [x - hw, y - hh],
                [x + hw, y - hh],
                [x + hw, y + hh],
                [x - hw, y + hh],
            ];
        }
        let edge = self.cfg.edge;
        let margins = vec![Some(edge); self.layers.len()];
        for (i, a) in path.iter().enumerate() {
            self.paint(
                *a,
                path[(i + 1) % path.len()],
                [0, 0],
                &margins,
                edge,
                BLOCK,
                0,
            );
        }
        Ok(())
    }

    fn add(&mut self, o: &Value, rules: &Value) -> Result<()> {
        let kind = o["type"].as_str().unwrap_or_default();
        if kind == "outline" {
            return self.add_outline(o);
        }
        if !matches!(kind, "pad" | "track" | "via" | "keepout") {
            return Ok(());
        }
        let net = o["net"].as_str().unwrap_or_default();
        let token = self.token(net);
        let cfg = &self.cfg;
        let centre = xy(o);
        let mut other = centre;
        let mut rect = [0, 0];
        let radius = match kind {
            "track" => {
                other = end(o);
                positive(o, "width", 250_000)? / 2
            }
            "via" => positive(o, "diameter", 600_000)? / 2,
            _ => {
                rect = half_size(o)?;
                if o["shape"] == "circle" || o["shape"] == "round" {
                    let r = rect[0].max(rect[1]);
                    rect = [0, 0];
                    r
                } else {
                    0
                }
            }
        };
        let avoid = if kind == "pad" || kind == "via" {
            n(o, "drill", 0).max(1)
        } else {
            0
        };
        let mut margins = vec![None; self.layers.len()];
        let mut barrel = 0;
        for (index, l) in self.layers.iter().enumerate() {
            if !routing::on_layer(o, l) {
                continue;
            }
            let gap = |candidate| {
                cfg.gap[index]
                    .max(pair_clearance(
                        rules,
                        &self.active_net,
                        candidate,
                        net,
                        kind,
                        l,
                    ))
                    .saturating_add(cfg.preferred_extra)
            };
            margins[index] = Some(radius + gap("track"));
            barrel = barrel.max(radius + gap("via"));
        }
        if kind == "pad" && o["shape"] == "polygon" {
            let path = geometry::pad_polygon(o).ok_or("焊盘轮廓无效")?;
            self.paint_polygon(&path, &margins, barrel, token, avoid);
        } else if kind == "track" && o["pts"].is_array() {
            let points = o["pts"].as_array().expect("checked array");
            let points = points
                .iter()
                .map(|p| Some([p[0].as_i64()?, p[1].as_i64()?]))
                .collect::<Option<Vec<_>>>()
                .ok_or("走线点坐标无效")?;
            if points.len() < 2 {
                return Err("走线至少需要两个点".into());
            }
            for segment in points.windows(2) {
                self.paint(segment[0], segment[1], rect, &margins, barrel, token, avoid);
            }
        } else {
            self.paint(centre, other, rect, &margins, barrel, token, avoid);
        }
        Ok(())
    }
    // Inflate each boundary segment with the same trace and via clearances
    // as ordinary pads. Fill the interior separately so reentrant corners
    // remain available to the search.
    fn paint_polygon(
        &mut self,
        path: &[Point],
        margins: &[Option<i64>],
        barrel: i64,
        token: u32,
        avoid: i64,
    ) {
        if margins.iter().all(Option::is_none) {
            return;
        }
        let edges = || {
            path.iter()
                .copied()
                .zip(path.iter().copied().cycle().skip(1))
        };
        for (a, b) in edges() {
            self.paint(a, b, [0, 0], margins, barrel, token, avoid);
        }
        let step = self.cfg.step;
        let row = |p: &Point| (p[1] - self.origin[1]).div_euclid(step);
        let first = path.iter().map(row).min().unwrap_or(0).max(0);
        let last = path
            .iter()
            .map(row)
            .max()
            .unwrap_or(-1)
            .min(i64::from(extent(self.vias.len() / self.stride)) - 1);
        let mut crossings = Vec::new();
        for j in first..=last {
            crossings.clear();
            let y = self.origin[1] + j * step;
            for ([ax, ay], [bx, by]) in edges() {
                if (ay > y) != (by > y) {
                    let dx = i128::from(y - ay) * i128::from(bx - ax) / i128::from(by - ay);
                    crossings.push(ax + dx as i64 - self.origin[0]);
                }
            }
            crossings.sort_unstable();
            for pair in crossings.chunks_exact(2) {
                let start = (pair[0] + step - 1).div_euclid(step).max(0);
                let end = pair[1]
                    .div_euclid(step)
                    .min(i64::from(extent(self.stride)) - 1);
                for i in start..=end {
                    let cell = j as usize * self.stride + i as usize;
                    for (plane, margin) in self.planes.iter_mut().zip(margins) {
                        if margin.is_some() {
                            plane.mark(cell, token);
                        }
                    }
                    mark(&mut self.vias[cell], BLOCK);
                }
            }
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        from: Point,
        to: Point,
        rect: Point,
        margins: &[Option<i64>],
        barrel: i64,
        token: u32,
        avoid: i64,
    ) {
        let cfg = &self.cfg;
        let mut trace: Vec<_> = margins
            .iter()
            .enumerate()
            .filter_map(|(i, gap)| Some((i, (*gap)? + cfg.width[i] / 2 + 5_000)))
            .collect();
        let Some(max_trace) = trace.iter().map(|&(_, distance)| distance).max() else {
            return;
        };
        // Store uniform masks in the common plane.
        if trace.len() == self.layers.len() && trace.iter().all(|&(_, d)| d == max_trace) {
            trace.clear();
        }
        let via = (barrel + cfg.diameter / 2 + 5_000).max(if avoid > 0 {
            (avoid + cfg.drill) / 2 + cfg.holes + 1_000
        } else {
            0
        });
        let bounds = |k: usize, size: usize| {
            let padding = rect[k] + via.max(max_trace);
            let lo = (from[k].min(to[k]) - padding - self.origin[k]) / cfg.step;
            let hi = (from[k].max(to[k]) + padding - self.origin[k]) / cfg.step;
            lo.max(0) as usize..(hi + 1).clamp(0, i64::from(extent(size))) as usize
        };
        let cols = bounds(0, self.stride);
        let lines = bounds(1, self.vias.len() / self.stride);
        let (vx, vy) = ((to[0] - from[0]) as f64, (to[1] - from[1]) as f64);
        let denom = vx * vx + vy * vy;
        for row in lines {
            let dy = (self.origin[1] + i64::from(extent(row)) * cfg.step - from[1]) as f64;
            for col in cols.clone() {
                let dx = (self.origin[0] + i64::from(extent(col)) * cfg.step - from[0]) as f64;
                let t = if denom == 0. {
                    0.
                } else {
                    ((dx * vx + dy * vy) / denom).clamp(0., 1.)
                };
                let delta_x = ((dx - t * vx).abs() - rect[0] as f64).max(0.);
                let delta_y = ((dy - t * vy).abs() - rect[1] as f64).max(0.);
                let distance = delta_x * delta_x + delta_y * delta_y;
                let cell = row * self.stride + col;
                if trace.is_empty() && distance < (max_trace as f64).powi(2) {
                    self.common.mark(cell, token);
                }
                for &(i, d) in &trace {
                    if distance < (d as f64).powi(2) {
                        self.planes[i].mark(cell, token);
                    }
                }
                if distance < (via as f64).powi(2) {
                    mark(&mut self.vias[cell], if avoid == 0 { token } else { BLOCK });
                }
            }
        }
    }
    /// Seed an entire existing trace, rather than only its two endpoints.
    /// Only land on verifiable centreline points. Curves and custom pads
    /// retain their physical airwire anchor when they are the actual target.
    fn landing_sites(&self, o: &Value, face: usize, points: &mut Vec<usize>) {
        if o.get("contours").is_some() || o.get("pts").is_some() || o.get("mid_x").is_some() {
            return;
        }
        let a = xy(o);
        points.extend(self.node(a, face));
        if o["type"] != "track" {
            return;
        }
        let b = end(o);
        points.extend(self.node(b, face));
        let delta = [b[0] - a[0], b[1] - a[1]];
        let distance = delta[0].abs().max(delta[1].abs());
        if distance == 0 || delta.iter().any(|v| *v != 0 && v.abs() != distance) {
            return;
        }
        let step = self.cfg.step;
        let direction = delta.map(i64::signum);
        // Bound the number of candidate sites even for off-board objects.
        for j in 1..=(distance / step).min(8192) {
            let candidate = [0, 1].map(|i| a[i] + j * step * direction[i]);
            points.extend(self.node(candidate, face));
        }
    }
    fn heuristic(
        cols: usize,
        depth: usize,
        to: &[usize],
        switch: u32,
    ) -> impl Fn(usize, usize) -> u32 + use<> {
        let count = depth - 1;
        // The bounding box gives a lower bound even if a long trace is
        // already attached to one of the terminals.
        let mut bounds = [usize::MAX, 0, usize::MAX, 0];
        let mut faces = vec![false; count];
        for &n in to {
            let (x, y) = (n / depth % cols, n / depth / cols);
            bounds[0] = bounds[0].min(x);
            bounds[1] = bounds[1].max(x);
            bounds[2] = bounds[2].min(y);
            bounds[3] = bounds[3].max(y);
            faces[n % depth] = true;
        }
        let target_faces = faces.iter().filter(|&&t| t).count();
        move |index: usize, previous: usize| {
            let (x, y) = (index / depth % cols, index / depth / cols);
            let dx = x.abs_diff(x.clamp(bounds[0], bounds[1])) as u32;
            let dy = y.abs_diff(y.clamp(bounds[2], bounds[3])) as u32;
            let face = index % depth;
            let another_via = if face == count {
                target_faces == 1 && faces[previous % depth]
            } else {
                !faces[face]
            };
            dx.max(dy) * 10 + dx.min(dy) * 4 + u32::from(another_via) * switch
        }
    }
    fn retrace(records: &HashMap<usize, Record>, mut cursor: usize) -> Vec<usize> {
        let mut result = vec![cursor];
        while cursor != records[&cursor].prev {
            cursor = records[&cursor].prev;
            result.push(cursor);
        }
        result.reverse();
        result
    }
    // No terminal and no foil-specific obstacles: equal-width, equal-
    // clearance planes have identical moves. Keep one representative of
    // each group, even on a fully enabled 64-layer board.
    fn enabled_planes(&self, from: &[usize], to: &[usize]) -> Vec<usize> {
        let mut terminals = vec![false; self.layers.len()];
        for &node in from.iter().chain(to) {
            terminals[node % self.depth()] = true;
        }
        let mut empty = HashSet::new();
        (0..self.layers.len())
            .filter(|&i| {
                let width = self.cfg.width[i];
                width > 0
                    && (terminals[i]
                        || self.protected_faces[i]
                        || self.planes[i].0.iter().any(Option::is_some)
                        || empty.insert((width, self.cfg.gap[i])))
            })
            .collect()
    }
    // Test complete edges, not just grid nodes. Through-vias must avoid
    // every protected copper layer, including disabled routing layers.
    fn step_cost(&self, face: usize, a: usize, b: usize, step: u32) -> Option<u32> {
        if !self.protected_faces[face] {
            return Some(step);
        }
        let hit = self.channels.evaluate(
            &self.layers[face],
            self.point(a),
            self.point(b),
            self.cfg.width[face],
        );
        Some(step * (1 + factor(hit)?))
    }

    fn via_cost(&self, at: usize, switch: u32) -> Option<u32> {
        if self.channels.is_empty() {
            return Some(switch);
        }
        let p = self.point(at);
        let mut weight = 0;
        for (face, layer) in self.layers.iter().enumerate() {
            if self.protected_faces[face] {
                weight = weight.max(factor(self.channels.evaluate(
                    layer,
                    p,
                    p,
                    self.cfg.diameter,
                ))?);
            }
        }
        Some(switch * (1 + weight))
    }

    fn path(
        &mut self,
        from: &[usize],
        to: &[usize],
        token: u32,
        via_limit: u64,
    ) -> Option<Vec<usize>> {
        let free = |s: u32| s == 0 || s == token;
        let cols = self.stride;
        let count = self.layers.len();
        let depth = self.depth();
        let open_at =
            |cell, face: usize| free(self.common.read(cell)) && free(self.planes[face].read(cell));
        let enabled = self.enabled_planes(from, to);
        // A via has the same physical penalty on fine and coarse grids.
        let switch = (9_000_000 / self.cfg.step) as u32;
        let score = Self::heuristic(cols, depth, to, switch);
        // Limit discovered states independently of the board's layer count.
        // No dense board_area × copper_count predecessor array is allocated.
        let mut records = HashMap::new();
        let mut open = BinaryHeap::new();
        for &site in from {
            if open_at(site / depth, site % depth) {
                records.insert(
                    site,
                    Record {
                        prev: site,
                        price: 0,
                        used: 0,
                    },
                );
                open.push(Reverse((score(site, site), Reverse(0), site)));
            }
        }
        let mut left = self.budget.min(260_000);
        while let Some(Reverse((_, Reverse(cost), at))) = open.pop() {
            let Record {
                prev: previous,
                price,
                used,
            } = records[&at];
            if cost != price {
                continue;
            }
            if to.binary_search(&at).is_ok() {
                return Some(Self::retrace(&records, at));
            }
            if left == 0 || records.len() >= 600_000 {
                self.limited = true;
                break;
            }
            left -= 1;
            self.budget -= 1;
            let face = at % depth;
            let cell = at / depth;
            let mut visit = |next: usize, prev: usize, inc: u32, used: u32| {
                let price = cost + inc;
                if records
                    .get(&next)
                    .is_none_or(|r| price < r.price || price == r.price && used < r.used)
                {
                    records.insert(next, Record { prev, price, used });
                    open.push(Reverse((price + score(next, prev), Reverse(price), next)));
                }
            };
            if face == count {
                // Point the destination back to the physical source. The
                // synthetic via hub must not appear twice in the result.
                for &dest in &enabled {
                    if dest != previous % depth && open_at(cell, dest) {
                        visit(cell * depth + dest, previous, 0, used);
                    }
                }
                continue;
            }
            let col = extent(cell % cols);
            let row = extent(cell / cols);
            for (dx, dy) in DIRECTIONS {
                let (x, y) = (col + dx, row + dy);
                if x < 0 || x >= extent(cols) || y < 0 || y >= extent(self.vias.len() / cols) {
                    continue;
                }
                let adj = y as usize * cols + x as usize;
                if !open_at(adj, face) {
                    continue;
                }
                let next = adj * depth + face;
                let turn = previous / depth != cell && previous + next != 2 * at;
                let step = if dx == 0 || dy == 0 { 10 } else { 14 };
                if let Some(price) = self.step_cost(face, at, next, step) {
                    visit(next, at, price + u32::from(turn) * 19, used);
                }
            }
            if enabled.len() > 1
                && u64::from(used) < via_limit
                && free(self.vias[cell])
                && let Some(price) = self.via_cost(at, switch)
            {
                visit(cell * depth + count, at, price, used + 1);
            }
        }
        None
    }
    fn segments(&self, path: &[usize], net: &str) -> Vec<Value> {
        let mut result = vec![];
        let depth = self.depth();
        let mut start = path[0];
        for (i, leg) in path.windows(2).enumerate() {
            let (a, b) = (leg[0], leg[1]);
            if a / depth == b / depth {
                let [x, y] = self.point(a);
                result.push(json!({"type":"via","id":id(),"net":net,"x":x,"y":y,"layer":self.layers[0],"end_layer":self.layers.last(),"layers":self.layers,"diameter":self.cfg.diameter,"drill":self.cfg.drill}));
            } else if path.get(i + 2).is_some_and(|&c| a + c == 2 * b) {
                continue;
            } else {
                result.push(traces::track(
                    self.point(start),
                    self.point(b),
                    net,
                    &self.layers[a % depth],
                    self.cfg.width[a % depth],
                ));
            }
            start = b;
        }
        result
    }
}
/// Airwires are a geometric minimum spanning tree. When layer changes are
/// forbidden an opposite-layer pad can be the nearest neighbour of *both*
/// same-side pads. Retain the unresolved cross-layer wire, but still route
/// accessible islands on their respective sides.
fn same_face_fallback(
    grid: &Grid,
    scene: &Value,
    net: &str,
    wire: &Value,
    groups: &HashMap<String, Vec<Option<usize>>>,
) -> Option<[Vec<usize>; 2]> {
    let mut best = None;
    for source in [&wire["from"], &wire["to"]] {
        let face = grid.face(source)?;
        let Some(group) = groups.get(source["object_id"].as_str()?)?[face] else {
            continue;
        };
        let Some(a) = grid.node(xy(source), face) else {
            continue;
        };
        for target in rows(scene).filter(|o| o["net"] == net && o["type"] == "pad") {
            let Some(other) = groups.get(target["id"].as_str()?)?[face] else {
                continue;
            };
            if other == group {
                continue;
            }
            let Some(b) = grid.node(xy(target), face) else {
                continue;
            };
            let d = xy(target)[0].abs_diff(xy(source)[0]) + xy(target)[1].abs_diff(xy(source)[1]);
            best = Some(best.map_or((d, a, b), |prior: (u64, usize, usize)| prior.min((d, a, b))));
        }
    }
    best.map(|(_, a, b)| [vec![a], vec![b]])
}

/// Refresh the two endpoints' true copper components before every expansion.
/// An earlier trace may have joined both, or put a much closer branch nearby.
fn sites(grid: &Grid, scene: &Value, wire: &Value, quota: u64) -> Result<Option<[Vec<usize>; 2]>> {
    let net = text(wire, "net")?;
    let groups = connectivity::routing_groups(scene, net)?;
    let anchors = [&wire["from"], &wire["to"]];
    let pair = anchors.map(|a| groups.get(a["object_id"].as_str()?)?[grid.face(a)?]);
    if pair[0].is_some() && pair[0] == pair[1] {
        return Ok(None);
    }
    let mut sites = anchors.map(|a| {
        grid.face(a)
            .and_then(|i| grid.node(xy(a), i))
            .into_iter()
            .collect::<Vec<_>>()
    });
    for o in rows(scene).filter(|o| o["net"] == net) {
        let Some(ids) = groups.get(o["id"].as_str().unwrap_or_default()) else {
            continue;
        };
        for (face, group) in ids.iter().enumerate() {
            if group.is_none() || grid.cfg.width[face] == 0 {
                continue;
            }
            for i in [0, 1] {
                if *group == pair[i] && sites[i].len() < 65536 {
                    grid.landing_sites(o, face, &mut sites[i]);
                }
            }
        }
    }
    for side in &mut sites {
        side.sort_unstable();
        side.dedup();
    }
    if quota == 0
        && !(0..grid.layers.len()).any(|l| {
            sites
                .iter()
                .all(|s| s.iter().any(|idx| idx % grid.depth() == l))
        })
    {
        return same_face_fallback(grid, scene, net, wire, &groups)
            .map(Some)
            .ok_or_else(|| "当前网络无可用过孔额度，无法换层".into());
    }
    if sites.iter().any(Vec::is_empty) {
        return Err("端点没有可用布线层或偏离寻路网格".into());
    }
    // Use the smaller component as the goal to tighten the A* heuristic.
    if sites[0].len() < sites[1].len() {
        sites.swap(0, 1);
    }
    Ok(Some(sites))
}
// Validate the preferred margin against actual pair rules, not just the
// net's default. One obstacle may share more than one layer with a path; using
// its largest applicable pair clearance is conservative across the path.
fn preferred_scene(
    grid: &Grid,
    scene: &Value,
    rules: &Value,
    net: &str,
    segments: &[Value],
) -> Value {
    let mut kinds = BTreeSet::new();
    for segment in segments {
        let kind = segment["type"].as_str().unwrap_or("");
        for layer in &grid.layers {
            if routing::on_layer(segment, layer) {
                kinds.insert((kind, layer.as_str()));
            }
        }
    }
    let mut checked = scene.clone();
    for object in checked["objects"].as_array_mut().into_iter().flatten() {
        let kind = object["type"].as_str().unwrap_or("");
        if !matches!(kind, "track" | "pad" | "via" | "zone") {
            continue;
        }
        let other_net = object["net"].as_str().unwrap_or("");
        let mut gap = 0;
        let mut applicable = false;
        for &(candidate_kind, layer) in &kinds {
            if routing::on_layer(object, layer) {
                applicable = true;
                let index = stackup::index(layer, &grid.layers).expect("known grid layer");
                gap = gap.max(grid.cfg.gap[index].max(pair_clearance(
                    rules,
                    net,
                    candidate_kind,
                    other_net,
                    kind,
                    layer,
                )));
            }
        }
        if applicable {
            let preferred = gap.saturating_add(grid.cfg.preferred_extra);
            object["routing_clearance"] = json!(n(object, "routing_clearance", 0).max(preferred));
        }
    }
    checked
}

fn solve(
    grid: &mut Grid,
    scene: &Value,
    rules: &Value,
    wire: &Value,
    quota: u64,
) -> Result<Vec<Value>> {
    let net = text(wire, "net")?;
    let key = grid.token(net);
    let Some([from, to]) = sites(grid, scene, wire, quota)? else {
        return Ok(Vec::new());
    };
    let path = grid
        .path(&from, &to, key, quota)
        .ok_or("在规则和搜索预算内未找到可用路径")?;
    let segments = grid.segments(&path, net);
    if segments.is_empty() {
        return Err("请减小网格".into());
    }
    let ignore = HashSet::new();
    let preferred;
    let checked = if grid.cfg.preferred_extra > 0 {
        preferred = preferred_scene(grid, scene, rules, net, &segments);
        &preferred
    } else {
        scene
    };
    let clear = geometry::route_check(checked, &ignore, *grid.cfg.gap.iter().min().unwrap_or(&0));
    if !clear(&segments)
        || segments.iter().any(|o| {
            o["type"] == "track"
                && grid
                    .channels
                    .evaluate(layer(o), xy(o), end(o), n(o, "width", 0))
                    == Hit::Forbidden
        })
    {
        return Err("精确铜间距检查未通过".into());
    }
    Ok(segments)
}

fn solve_adaptive(
    grid: &mut Option<Grid>,
    scene: &Value,
    rules: &Value,
    net: &str,
    wire: &Value,
    quota: u64,
) -> Result<Result<Vec<Value>>> {
    loop {
        let current = grid.as_mut().expect("initialized grid");
        let result = solve(current, scene, rules, wire, quota);
        let retry = matches!(result.as_ref(), Err(reason) if reason == "在规则和搜索预算内未找到可用路径" || reason == "精确铜间距检查未通过")
            && current.local
            && current.margin < current.max_margin
            && !current.limited
            && current.budget > 0;
        if !retry {
            return Ok(result);
        }
        let margin = (current.margin * 2)
            .max(current.margin + 1)
            .min(current.max_margin);
        let budget = current.budget;
        let cfg = current.cfg.clone();
        drop(grid.take());
        *grid = Some(Grid::new(scene, cfg, rules, net, budget, wire, margin)?);
    }
}

#[allow(clippy::too_many_arguments)]
fn solve_power_preference(
    grid: &mut Option<Grid>,
    scene: &Value,
    rules: &Value,
    net: &str,
    wire: &Value,
    quota: u64,
    hard_cfg: Config,
    preferred_extra: i64,
) -> Result<(Result<Vec<Value>>, bool)> {
    let current = grid.as_mut().expect("initialized grid");
    let before = current.budget;
    let allowance = if preferred_extra > 0 {
        before.min(60_000)
    } else {
        before
    };
    current.budget = allowance;
    let mut result = solve_adaptive(grid, scene, rules, net, wire, quota)?;
    let current = grid.as_mut().expect("initialized grid");
    let budget = before - (allowance - current.budget);
    current.budget = budget;
    let mut relaxed = false;
    if preferred_extra > 0 && result.is_err() && budget > 0 {
        // Search again using the original legal clearances if the roomier
        // corridor is unavailable, including on preference-budget timeout.
        drop(grid.take());
        let margin = 10_000_000 / hard_cfg.step;
        *grid = Some(Grid::new(
            scene, hard_cfg, rules, net, budget, wire, margin,
        )?);
        result = solve_adaptive(grid, scene, rules, net, wire, quota)?;
        relaxed = result.is_ok();
    }
    Ok((result, relaxed))
}

fn ordered_airwires<'a>(data: &Value, p: &Value, report: &'a Value) -> Result<Vec<&'a Value>> {
    let names = p["nets"].as_array();
    let order = |w: &Value| names.and_then(|ns| ns.iter().position(|s| s == &w["net"]));
    let mut targets: Vec<_> = report["airwires"]
        .as_array()
        .ok_or("未找到飞线")?
        .iter()
        .filter(|w| names.is_none() || order(w).is_some())
        .collect();
    targets.sort_by_key(|w| {
        let [ax, ay] = xy(&w["from"]);
        let [bx, by] = xy(&w["to"]);
        let priority = if (names.is_none() && p["power_first"] != false) || p["power_first"] == true
        {
            super::optimize::route_priority(data, w["net"].as_str().unwrap_or(""))
        } else {
            0
        };
        (priority, order(w), ax.abs_diff(bx) + ay.abs_diff(by))
    });
    Ok(targets)
}

fn check_style(scene: &Value, net: &str, parts: Vec<Value>) -> Result<Vec<Value>> {
    if scene["rules"].get("routing_style").is_some() && !parts.is_empty() {
        let mut attempt = scene.clone();
        items(&mut attempt)?.extend(parts.iter().cloned());
        if let Some(issue) = super::style::new_violation(scene, &attempt, |name| name == net) {
            return Err(format!(
                "{} · {}",
                issue["code"].as_str().unwrap_or("STYLE"),
                issue["message"].as_str().unwrap_or("风格检查未通过")
            ));
        }
    }
    Ok(parts)
}

fn per_net_grid(rules: &Value) -> bool {
    rules.get("routing_groups").is_some()
        || rules["differential_pairs"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
}

pub(super) fn route(data: &mut Value, p: &Value) -> Result<Value> {
    traces::safe_coords(data)?;
    let rules = &data["rules"];
    let layers = stackup::names(data);
    let base = Config::new(rules, p, layers.len())?;
    let mut scene = traces::copper(data);
    let report = connectivity::inspect(data);
    let targets = ordered_airwires(data, p, &report)?;
    let exact_pair = per_net_grid(rules);
    let mut failed = Vec::new();
    let mut added = Vec::new();
    let mut relaxed_power_clearance = Vec::new();
    let mut attempted = 0;
    let mut reused = 0;
    let mut budget = 4_000_000;
    let mut limited = false;
    let mut grid: Option<Grid> = None;
    for wire in targets
        .into_iter()
        .take(positive(p, "limit", 64)?.min(256) as usize)
    {
        if budget == 0 {
            break;
        }
        attempted += 1;
        let net = text(wire, "net")?;
        let failure = |reason: String| json!({"net":net,"reason":{"message":reason},"from":wire["from"],"to":wire["to"]});
        let mut cfg = match base
            .clone()
            .for_net(data, net, p.get("width").is_some(), &layers)
        {
            Ok(cfg) => cfg,
            Err(reason) => {
                failed.push(failure(reason));
                continue;
            }
        };
        // Treat additional room around supply/return copper as a routing preference,
        // not an electrical rule. Preserve the selected width on fallback.
        let preferred_extra = if super::optimize::route_priority(data, net) <= 1 {
            (cfg.width.iter().copied().max().unwrap_or(0) / 2).clamp(200_000, 500_000)
        } else {
            0
        };
        let hard_cfg = cfg.clone();
        cfg.preferred_extra = preferred_extra;
        if grid.as_ref().is_none_or(|g| {
            g.local || g.cfg != cfg || ((exact_pair || preferred_extra > 0) && g.active_net != net)
        }) {
            // Drop the previous allocation before constructing another large grid.
            drop(grid.take());
            let margin = 10_000_000 / cfg.step;
            grid = Some(Grid::new(
                &scene,
                cfg.clone(),
                rules,
                net,
                budget,
                wire,
                margin,
            )?);
        }
        if let Some(active) = grid.as_mut() {
            active.retarget(&scene, net);
        }
        let quota = via_limit(&scene, net);
        let (result, relaxed) = solve_power_preference(
            &mut grid,
            &scene,
            rules,
            net,
            wire,
            quota,
            hard_cfg,
            preferred_extra,
        )?;
        let grid = grid.as_mut().expect("initialized grid");
        budget = grid.budget;
        limited |= grid.limited;
        match result.and_then(|parts| check_style(&scene, net, parts)) {
            Ok(parts) if parts.is_empty() => reused += 1,
            Ok(parts) => {
                if relaxed {
                    relaxed_power_clearance.push(json!({"net":net,"from":wire["from"],"to":wire["to"],"preferred_extra_nm":preferred_extra}));
                }
                for line in &parts {
                    grid.add(line, rules)?;
                }
                items(&mut scene)?.extend(parts.iter().cloned());
                added.extend(parts);
            }
            Err(reason) => failed.push(failure(reason)),
        }
    }
    items(data)?.extend(added.iter().cloned());
    Ok(
        json!({"attempted":attempted,"connected":attempted-failed.len(),"reused":reused,
        "failed":failed,"segments":added,"power_clearance_relaxed":relaxed_power_clearance,
        "budget_exhausted":limited || budget==0}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polygon_raster_keeps_a_clear_recess_and_blocks_copper_and_edges() {
        let data = json!({"rules":{"clearance":100_000},"objects":[
            {"type":"outline","id":"edge","x":0,"y":0,"w":14_000_000,"h":10_000_000},
            {"type":"pad","id":"p","net":"OTHER","layer":"F.Cu","shape":"polygon",
             "x":0,"y":0,"w":4_000_000,"h":4_000_000,
             "polygon_nm":[[-2_000_000,-2_000_000],[2_000_000,-2_000_000],[2_000_000,-1_000_000],
               [200_000,-1_000_000],[200_000,1_000_000],[2_000_000,1_000_000],[2_000_000,2_000_000],[-2_000_000,2_000_000]]}
        ]});
        let rules = &data["rules"];
        let cfg = Config::new(rules, &json!({}), 2).unwrap();
        let grid = Grid::new(&data, cfg, rules, "control", 2_000, &json!({}), 0).unwrap();
        for (x, free) in [(-1_000_000, false), (300_000, false), (1_000_000, true)] {
            let cell = grid.node([x, 0], 0).unwrap() / grid.depth();
            assert_eq!(grid.planes[0].read(cell) == 0, free);
            assert_eq!(grid.planes[1].read(cell), 0);
            assert_eq!(grid.vias[cell] == 0, free);
        }
    }

    #[test]
    fn reused_raster_recomputes_pair_exemptions_and_checks_a_vias_full_span() {
        let data = json!({"rules":{"clearance":100_000},"objects":[
            {"type":"outline","id":"edge","x":0,"y":0,"w":14_000_000,"h":10_000_000},
            {"type":"track","id":"a","net":"FAST_DP","layer":"F.Cu","width":200_000,
             "x":-4_000_000,"x2":4_000_000,"y":-500_000,"y2":-500_000},
            {"type":"track","id":"b","net":"FAST_DM","layer":"F.Cu","width":200_000,
             "x":-4_000_000,"x2":4_000_000,"y":500_000,"y2":500_000}
        ]});
        let rules = &data["rules"];
        let cfg = Config::new(
            rules,
            &json!({"via_diameter":300_000,"via_drill":150_000}),
            2,
        )
        .unwrap();
        let mut grid = Grid::new(&data, cfg, rules, "FAST_DP", 2_000, &json!({}), 0).unwrap();
        let center = grid.node([0, 0], 0).unwrap();
        let next = grid.node([100_000, 0], 0).unwrap();
        assert_eq!(grid.step_cost(0, center, next, 10), Some(10));
        assert_eq!(grid.via_cost(center, 90), Some(90));
        grid.retarget(&data, "control");
        assert_eq!(grid.step_cost(0, center, next, 10), None);
        assert_eq!(grid.step_cost(1, center + 1, next + 1, 10), Some(10));
        assert_eq!(grid.via_cost(center + 1, 90), None);
        grid.retarget(&data, "FAST_DM");
        assert_eq!(grid.via_cost(center, 90), Some(90));
    }
}
