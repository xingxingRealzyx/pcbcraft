//! Shared differential-pair routing windows. Hard windows live strictly
//! between facing copper edges. The surrounding clearance is a routing cost,
//! never an additional board-wide copper spacing requirement.
mod components;
mod infer;
mod window;

use super::{P, Span, Trace, Value, cross, dot, end, json, layer, n, pos, rows, sub, xy};
use crate::design::{geometry, routing};
pub(in crate::design) use infer::infer_pairs;
use std::collections::{BTreeMap, BTreeSet};
use window::Window;

type Point = [i64; 2];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::design) enum Hit {
    Clear,
    Nearby,
    Component,
    Forbidden,
}

#[derive(Debug)]
pub(in crate::design) struct Channel {
    pub pair: String,
    pub positive: String,
    pub negative: String,
    pub layer: String,
    pub protected_refs: Vec<String>,
    pub bounds: [Point; 2],
    window: Window,
    other_side: Option<[String; 2]>,
}

impl Channel {
    fn new(pair: &Value, face: &str, window: Window) -> Self {
        let field = |key: &str| pair[key].as_str().unwrap_or_default().to_owned();
        Self {
            pair: field("name"),
            positive: field("positive"),
            negative: field("negative"),
            layer: face.to_owned(),
            protected_refs: Vec::new(),
            bounds: window.bounds(),
            window,
            other_side: None,
        }
    }

    fn includes(&self, net: &str) -> bool {
        self.positive == net
            || self.negative == net
            || self
                .other_side
                .as_ref()
                .is_some_and(|nets| nets.iter().any(|s| s == net))
    }

    fn hit(&self, a: Point, b: Point, width: i64, clearance: i64) -> (Hit, Span) {
        let radius = width.max(0) as f64 * 0.5;
        let limit = radius + clearance as f64;
        let margin = limit.ceil() as i64;
        if (0..2).any(|i| {
            a[i].min(b[i]) > self.bounds[1][i].saturating_add(margin)
                || a[i].max(b[i]) < self.bounds[0][i].saturating_sub(margin)
        }) {
            return (Hit::Clear, (0., 0.));
        }
        let (d2, span) = self.window.closest(a, b);
        let hit = if d2 == 0. || d2 + 1e-6 < radius * radius {
            if self.protected_refs.is_empty() {
                Hit::Forbidden
            } else {
                Hit::Component
            }
        } else if d2 < limit * limit {
            Hit::Nearby
        } else {
            Hit::Clear
        };
        (hit, span)
    }
}

/// A planner builds this once per routing target. An empty map has no
/// effect. Point queries (start == end) test a circular via on one layer.
#[derive(Debug)]
pub(in crate::design) struct ChannelMap {
    channels: Vec<Channel>,
    clearance: i64,
}
impl ChannelMap {
    pub fn new(data: &Value, net: &str) -> Self {
        Self {
            channels: channels(data)
                .into_iter()
                .filter(|c| !c.includes(net))
                .collect(),
            clearance: n(&data["rules"], "pair_channel_clearance", 300_000).clamp(0, 2_000_000_000),
        }
    }
    pub fn is_empty(&self) -> bool {
        self.channels.is_empty()
    }

    pub fn evaluate(&self, face: &str, a: Point, b: Point, width: i64) -> Hit {
        let face = geometry::layer_name(face);
        let mut best = Hit::Clear;
        for channel in &self.channels {
            if channel.layer == face {
                best = best.max(channel.hit(a, b, width, self.clearance).0);
                if best == Hit::Forbidden {
                    break;
                }
            }
        }
        best
    }

    pub fn bounds<'a>(&'a self, face: &'a str, width: i64) -> impl Iterator<Item = [i64; 4]> + 'a {
        let face = geometry::layer_name(face);
        let m = self.clearance + width.max(0).saturating_add(1) / 2;
        self.channels
            .iter()
            .filter(move |c| c.layer == face)
            .map(move |c| {
                let [[x0, y0], [x1, y1]] = c.bounds;
                [
                    x0.saturating_sub(m),
                    y0.saturating_sub(m),
                    x1.saturating_add(m),
                    y1.saturating_add(m),
                ]
            })
    }
}

fn overlap(a: &Trace<'_>, b: &Trace<'_>, pair: &Value, clearance: i64) -> Option<Window> {
    // Limit the search to local companions. A distant parallel return of
    // a serpentine does not reserve the entire space up to the next leg.
    let scale = a.width.max(b.width).max(clearance as f64);
    let gap = (4. * scale).max(n(pair, "max_gap", 0) as f64);
    let (lo, hi) = a.coupled(b, gap)?;
    let offset = sub(b.a, a.a);
    let distance = cross(a.dir, offset);
    let free = distance.abs() - (a.width + b.width) * 0.5;
    if free <= 0. || hi - lo < a.width.min(b.width) {
        return None;
    }
    let normal = [-a.dir[1], a.dir[0]].map(|v| v * distance.signum());
    let start = [0, 1].map(|i| a.a[i] + lo * a.dir[i] + normal[i] * a.width * 0.5);
    Some(Window::new(start, [a.dir, normal], [hi - lo, free]))
}

pub(in crate::design) fn channels(data: &Value) -> Vec<Channel> {
    let rules = &data["rules"];
    if rules["pair_channel_protection"] == false {
        return vec![];
    }
    let inferred = infer::infer(data, true);
    let pairs: Vec<_> = rules["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
        .chain(&inferred)
        .collect();
    if pairs.is_empty() {
        return vec![];
    }
    let mut traces = BTreeMap::<&str, Vec<_>>::new();
    for pair in &pairs {
        for net in [pair["positive"].as_str(), pair["negative"].as_str()]
            .into_iter()
            .flatten()
        {
            traces.entry(net).or_default();
        }
    }
    for o in rows(data).filter(|o| o["type"] == "track") {
        let Some(lines) = o["net"].as_str().and_then(|net| traces.get_mut(net)) else {
            continue;
        };
        if let Some(t) = Trace::from(o) {
            lines.push(t);
        } else if o["pts"].is_array() {
            lines.extend(
                path(o)
                    .windows(2)
                    .filter_map(|p| Trace::segment(o, p[0], p[1])),
            );
        }
    }
    let mut out = components::windows(data, &pairs);
    let clearance = n(rules, "clearance", 0);
    for pair in pairs {
        let lines = |k: &str| traces.get(pair[k].as_str()?);
        let (Some(positive), Some(negative)) = (lines("positive"), lines("negative")) else {
            continue;
        };
        for a in positive {
            for b in negative {
                if let Some(window) = overlap(a, b, pair, clearance) {
                    out.push(Channel::new(pair, layer(a.object), window));
                }
            }
        }
    }
    out
}

fn path(o: &Value) -> Vec<Point> {
    if o["type"] == "via" {
        return vec![xy(o); 2];
    }
    if let Some(pts) = o["pts"].as_array() {
        return pts
            .iter()
            .map(|p| Some([p[0].as_i64()?, p[1].as_i64()?]))
            .collect::<Option<_>>()
            .unwrap_or_default();
    }
    if let Some(x) = o["mid_x"].as_i64()
        && let Some(y) = o["mid_y"].as_i64()
    {
        use pcb_ir::{Point as Pt, TrackKind};
        let pt = |[a, b]: Point| Pt::new(a, b);
        return pcb_render::build::track_points(&TrackKind::Arc {
            start: pt(xy(o)),
            mid: Pt::new(x, y),
            end: pt(end(o)),
        })
        .into_iter()
        .map(|p| [p.x.raw(), p.y.raw()])
        .collect();
    }
    vec![xy(o), end(o)]
}

pub(in crate::design::engineering) fn audit(data: &Value, issues: &mut Vec<Value>) {
    let protected = channels(data);
    if protected.is_empty() {
        return;
    }
    for o in rows(data).filter(|o| matches!(o["type"].as_str(), Some("track" | "via"))) {
        let net = o["net"].as_str().unwrap_or_default();
        let width = if o["type"] == "via" {
            n(o, "diameter", 600_000)
        } else {
            n(o, "width", 250_000)
        };
        let points = path(o);
        let mut reported = BTreeSet::new();
        for c in &protected {
            if c.includes(net) || !routing::on_layer(o, &c.layer) {
                continue;
            }
            for ab in points.windows(2) {
                let (hit, (lo, hi)) = c.hit(ab[0], ab[1], width, 0);
                let (code, severity, description) = match hit {
                    Hit::Forbidden => (
                        "PAIR_CHANNEL_CROSSING",
                        "error",
                        format!("进入 {} 与 {} 的差分走线之间", c.positive, c.negative),
                    ),
                    Hit::Component => (
                        "PAIR_COMPONENT_CROSSING",
                        "warning",
                        format!(
                            "穿过差分串联器件 {} 的焊盘间隙",
                            c.protected_refs.join("、")
                        ),
                    ),
                    _ => continue,
                };
                if !reported.insert((&c.pair, &c.layer, &c.protected_refs)) {
                    break;
                }
                let position = |t: f64| {
                    [0, 1].map(|i| {
                        (ab[0][i] as f64 + t * (ab[1][i] as f64 - ab[0][i] as f64)).round() as i64
                    })
                };
                let span = [position(lo), position(hi)];
                issues.push(json!({"code":code,"severity":severity,"pair":c.pair,
                    "net":net,"line_net":net,"object_id":o["id"],"object_ids":[o["id"]],"layer":c.layer,
                    "positive":c.positive,"negative":c.negative,"protected_refs":c.protected_refs,
                    "span_nm":span,"locations_nm":span,
                    "message":format!("{} 层网络 {net} {description}", c.layer)}));
                break;
            }
        }
    }
}

/// Apply only newly introduced hard errors in interactive route guards.
/// Changes to the order of traces, nearby warnings or unrelated legacy
/// crossings do not prevent an otherwise valid incremental edit.
pub(in crate::design::engineering) fn new_crossing(before: &Value, after: &Value) -> Option<Value> {
    let mut next = Vec::new();
    audit(after, &mut next);
    next.retain(|d| d["severity"] == "error");
    if next.is_empty() {
        return None;
    }
    let mut old = Vec::new();
    audit(before, &mut old);
    next.into_iter().find(|d| {
        !old.iter().any(|prev| {
            ["code", "layer", "net", "object_id", "positive", "negative"]
                .iter()
                .all(|k| d[*k] == prev[*k])
        })
    })
}
