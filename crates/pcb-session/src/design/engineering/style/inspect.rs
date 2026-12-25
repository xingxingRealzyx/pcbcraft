//! Centerline measurements for unbranched walks. A plated via can join two
//! walks on different faces; a fanout with extra legs has no unique direction.
use super::{Checks, Net, Point, Step, Value, Walk, geometry, json, layer, n, width, xy};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn distance(a: Point, b: Point) -> f64 {
    (a[0].abs_diff(b[0]) as f64).hypot(a[1].abs_diff(b[1]) as f64)
}

fn delta(b: Point, a: Point) -> (i128, i128) {
    (
        i128::from(b[0]) - i128::from(a[0]),
        i128::from(b[1]) - i128::from(a[1]),
    )
}

pub(super) fn octilinear(a: Point, b: Point) -> bool {
    let (x, y) = delta(b, a);
    x == 0 || y == 0 || x.abs() == y.abs()
}

fn angle(first: (i128, i128), second: (i128, i128)) -> f64 {
    let (x, y) = (first.0 as f64, first.1 as f64);
    let (u, v) = (second.0 as f64, second.1 as f64);
    (x * v - y * u).abs().atan2(x * u + y * v).to_degrees()
}
pub(super) fn curved(o: &Value) -> bool {
    ["pts", "mid_x", "mid_y"].iter().any(|k| o.get(k).is_some())
}

#[derive(Default)]
pub(super) struct Stats {
    pub bends: usize,
    pub changes: usize,
    pub worst_ratio: Option<f64>,
    pub spans: Vec<Value>,
    pub transitions: Vec<Value>,
}
#[derive(Clone, Copy)]
struct Exit<'a> {
    step: Step<'a>,
    walk: usize,
    side: usize,
}
impl Exit<'_> {
    fn out(self) -> (i128, i128) {
        if self.side == 0 {
            delta(self.step.to, self.step.from)
        } else {
            delta(self.step.from, self.step.to)
        }
    }
}

impl Checks<'_> {
    fn grid(&mut self, o: &Value, point: Point, key: &str) {
        let grid = n(self.style, key, 0);
        if grid > 0 && point.iter().any(|v| v % grid != 0) {
            self.issue(
                o,
                "STYLE_GRID",
                "中心或走线端点未对齐网格",
                json!({"grid_nm":grid,"locations_nm":[point]}),
            );
        }
    }

    fn trace(&mut self, step: Step<'_>) {
        let o = step.object;
        if self.style["octilinear"] == true && (!octilinear(step.from, step.to) || curved(o)) {
            self.issue(
                o,
                "STYLE_ANGLE",
                "走线偏离水平、垂直或 45° 方向",
                json!({"locations_nm":[step.from,step.to]}),
            );
        }
        self.grid(o, step.from, "grid_nm");
        self.grid(o, step.to, "grid_nm");
        let min = n(self.style, "min_segment_nm", 0);
        if min > 0 && width::length(o) < min as f64 - 1e-6 {
            self.issue(
                o,
                "STYLE_SHORT",
                "线段短于规定长度",
                json!({"actual_nm":width::length(o).round() as i64,"required_nm":min}),
            );
        }
    }

    fn corner(&mut self, a: Step<'_>, b: Step<'_>, stats: &mut Stats) {
        stats.changes += usize::from(width::width(a.object) != width::width(b.object));
        if curved(a.object) || curved(b.object) {
            return;
        }
        let deg = angle(delta(a.from, a.to), delta(b.to, b.from));
        if deg > 180. - 1e-8 {
            return;
        }
        stats.bends += 1;
        if let Some(min) = self.style["min_bend_deg"]
            .as_f64()
            .filter(|&min| deg + 1e-8 < min)
        {
            self.issue(a.object,"STYLE_BEND","拐弯内角过小",json!({"actual_deg":deg,"required_deg":min,"related_id":b.object["id"],"locations_nm":[a.to]}));
        }
    }

    fn exit(&mut self, o: &Value, p: Point, direction: (i128, i128), pad: &Value) {
        if self.style["pad_exit_orthogonal"] != true
            || matches!(pad["shape"].as_str(), Some("circle" | "polygon"))
            || pad["contours"].is_array()
        {
            return;
        }
        let (x, y) = geometry::rotate(direction, -n(pad, "rotation", 0).rem_euclid(360));
        if x.abs() > 1 && y.abs() > 1 {
            self.issue(
                o,
                "STYLE_PAD_EXIT",
                "引线未沿焊盘局部坐标轴出线",
                json!({"related_id":pad["id"],"locations_nm":[p]}),
            );
        }
    }

    fn uniform(&mut self, walk: &Walk<'_>, pads: [bool; 2], nominal: i64) {
        if self.style["uniform_width"] != true {
            return;
        }
        let limit = n(self.style, "neck_max_nm", 0);
        for neck in walk
            .steps
            .split(|s| width::width(s.object) == nominal)
            .filter(|v| !v.is_empty())
        {
            let first = neck[0].object;
            let last = neck.last().unwrap().object;
            let linked = (pads[0] && first["id"] == walk.steps[0].object["id"])
                || (pads[1] && last["id"] == walk.steps.last().unwrap().object["id"]);
            let len = neck.iter().map(|s| width::length(s.object)).sum::<f64>();
            if linked && limit > 0 && len <= limit as f64 + 1e-6 {
                continue;
            }
            let ids: Vec<_> = neck.iter().map(|s| &s.object["id"]).collect();
            self.issue(first,"STYLE_WIDTH","线宽与网络主干不一致，且不满足焊盘端缩颈限制",json!({"object_ids":ids,
                "actual_nm":width::width(first),"required_nm":nominal,"length_nm":len.round() as i64,"at_pad":linked,"neck_max_nm":limit}));
        }
    }

    fn layer_run(&mut self, walk: &Walk<'_>, len: f64) {
        let limit = n(self.style, "min_layer_run_nm", 0);
        if len + 1e-6 < limit as f64 {
            self.issue(
                walk.steps[0].object,
                "STYLE_LAYER_RUN",
                "两处过孔之间走线过短",
                json!({"actual_nm":len.round() as i64,"required_nm":limit,
            "object_ids":walk.steps.iter().map(|s|&s.object["id"]).collect::<Vec<_>>()}),
            );
        }
    }

    fn transition(
        &mut self,
        via: &Value,
        a: Exit<'_>,
        b: Exit<'_>,
        stats: &mut Stats,
        details: bool,
    ) {
        let (f, t) = (a.step.object, b.step.object);
        let deg = angle(a.out(), b.out());
        let change = width::width(f) != width::width(t);
        stats.changes += usize::from(change);
        if details {
            stats.transitions.push(json!({"object_id":via["id"],"at_nm":xy(via),"layers":[layer(f),layer(t)],"object_ids":[f["id"],t["id"]],
              "width_change":change,"angle_deg":deg}));
        }
        if self.style["via_straight"] == true && deg < 180. - 1e-8 {
            self.issue(via,"STYLE_VIA_EXIT","过孔进出线方向未延续",json!({"actual_deg":deg,"required_deg":180,"locations_nm":[xy(via)],"object_ids":[f["id"],t["id"]]}));
        }
    }

    fn path(&mut self, span: &Span<'_>, stats: &mut Stats, details: bool) {
        let direct = distance(span.start, span.stop);
        let ratio = (direct > 0.).then(|| span.len / direct);
        if let Some(actual) = ratio {
            stats.worst_ratio = Some(stats.worst_ratio.unwrap_or(0.).max(actual));
            if let Some(limit) = self.style["max_detour_ratio"]
                .as_f64()
                .filter(|&lim| actual > lim + 1e-9)
            {
                self.issue(span.first,"STYLE_DETOUR","连续走线路径绕行过长",json!({"locations_nm":[span.start,span.stop],"actual_ratio":actual,"required_ratio":limit,"length_nm":span.len.round() as i64}));
            }
        }
        if details {
            stats.spans.push(
                json!({"start_nm":span.start,"end_nm":span.stop,"length_nm":span.len.round() as i64,
                "direct_nm":direct.round() as i64,"detour_ratio":ratio,"walk_indices":span.walks}),
            );
        }
    }

    pub(super) fn inspect<'a>(
        &mut self,
        net: &Net<'a>,
        walks: &[Walk<'a>],
        details: bool,
    ) -> Stats {
        let mut stats = Stats::default();
        if let Some(limit) = self.style["max_vias"].as_u64() {
            for via in net.vias.iter().skip(limit as usize) {
                self.issue(
                    via,
                    "STYLE_VIA_COUNT",
                    "过孔数超出网络预算",
                    json!({"actual":net.vias.len(),"required":limit}),
                );
            }
        }
        for &o in &net.vias {
            self.grid(o, xy(o), "grid_nm");
        }
        for &o in &net.pads {
            self.grid(o, xy(o), "pad_grid_nm");
        }
        let nominal = net
            .tracks
            .values()
            .flatten()
            .map(|t| width::width(t))
            .max()
            .unwrap_or(0);
        let mut links = BTreeMap::<_, (&Value, Vec<Exit>)>::new();
        let mut lengths = Vec::new();
        for (i, walk) in walks.iter().enumerate() {
            let mut pads = [false; 2];
            let mut vias = [None; 2];
            let mut len = 0.;
            for &step in &walk.steps {
                self.trace(step);
                len += width::length(step.object);
            }
            lengths.push(len);
            let steps = &walk.steps;
            for (&a, &b) in steps
                .iter()
                .zip(steps.iter().cycle().skip(1))
                .take(steps.len() - usize::from(!walk.closed))
            {
                self.corner(a, b, &mut stats);
            }
            if !walk.closed {
                for (side, step) in [steps[0], *steps.last().unwrap()].into_iter().enumerate() {
                    let exit = Exit {
                        step,
                        walk: i,
                        side,
                    };
                    let p = if side == 0 { step.from } else { step.to };
                    let l = layer(step.object);
                    if let Some(pad) = net.contact(p, l, false) {
                        pads[side] = true;
                        self.exit(step.object, p, exit.out(), pad);
                    }
                    if let Some(via) = net.contact(p, l, true) {
                        let id = via["id"].as_str().unwrap_or_default();
                        vias[side] = Some(id);
                        links
                            .entry(id)
                            .or_insert_with(|| (via, vec![]))
                            .1
                            .push(exit);
                    }
                }
            }
            if vias[0].is_some() && vias[1].is_some() && vias[0] != vias[1] {
                self.layer_run(walk, len);
            }
            self.uniform(walk, pads, nominal);
        }
        let mut joins = vec![[None; 2]; walks.len()];
        for (_, (via, exits)) in links {
            if let &[a, b] = exits.as_slice()
                && layer(a.step.object) != layer(b.step.object)
            {
                self.transition(via, a, b, &mut stats, details);
                joins[a.walk][a.side] = Some((b.walk, b.side));
                joins[b.walk][b.side] = Some((a.walk, a.side));
            }
        }
        for span in spans(walks, &lengths, &joins) {
            self.path(&span, &mut stats, details);
        }
        stats
    }
}

type Join = [Option<(usize, usize)>; 2];
struct Span<'a> {
    first: &'a Value,
    start: Point,
    stop: Point,
    len: f64,
    walks: Vec<usize>,
}

// Branches terminate the calculation, so a star never divides the sum of
// all its arms by the distance across one pair of pads. Exclude barrel depth.
fn spans<'a>(walks: &[Walk<'a>], lengths: &[f64], joins: &[Join]) -> Vec<Span<'a>> {
    let mut seen = BTreeSet::new();
    let mut spans = vec![];
    for (i, links) in joins.iter().enumerate() {
        if seen.contains(&i) {
            continue;
        }
        let Some(side) = links.iter().position(Option::is_none) else {
            continue;
        };
        let mut at = i;
        let mut side = side;
        let first = &walks[i].steps;
        let (start, object) = if side == 0 {
            (first[0].from, first[0].object)
        } else {
            let step = first.last().unwrap();
            (step.to, step.object)
        };
        let mut span = Span {
            first: object,
            start,
            stop: start,
            len: 0.,
            walks: vec![],
        };
        while seen.insert(at) {
            let steps = &walks[at].steps;
            span.walks.push(at);
            span.len += lengths[at];
            span.stop = if side == 0 {
                steps.last().unwrap().to
            } else {
                steps[0].from
            };
            if let Some(next) = joins[at][1 - side] {
                (at, side) = next;
            } else {
                break;
            }
        }
        spans.push(span);
    }
    spans
}
