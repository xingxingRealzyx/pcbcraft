//! 命中测试与高亮。
//!
//! `query.at(x, y)` 的雏形（AGENT.md §5）：点一下板子，告诉你在点哪个图元。
//! 现在是全量线性扫 —— 十万图元上一次点击也就扫十万次，够用；
//! 等有了空间索引（ROADMAP 2.1）再换。

use pcb_ir::{Document, EntityId, Nm, Point};
use pcb_render::Item;
use pcb_render::build::{pad_contours, track_points};

/// 命中的对象。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    /// 一段走线。
    Track(EntityId),
    /// 一个过孔。
    Via(EntityId),
    /// 一个焊盘。
    Pad {
        /// 所属元件。
        footprint: EntityId,
        /// 焊盘。
        pad: EntityId,
    },
}

/// 点一下，找最近的图元。
///
/// `at` 是板面坐标（毫米），`tolerance` 是允许的偏差（毫米）。
#[must_use]
pub fn pick(
    doc: &Document,
    at: [f32; 2],
    tolerance: f32,
    visible: impl Fn(pcb_ir::LayerId) -> bool,
) -> Option<Pick> {
    let point = to_mm(at);
    let tol = nm(tolerance);
    let mut best: Option<(i64, Pick)> = None;

    // 每个候选给出「到图元外沿的距离」：图元内部是 0，越远越大。
    // 只有不超过容差的才参与比较，最近的那个胜出。
    let mut consider = |d: i64, what: Pick| {
        if d > tol {
            return;
        }
        if best.as_ref().is_none_or(|(bd, _)| d < *bd) {
            best = Some((d, what));
        }
    };

    for t in &doc.tracks {
        if !visible(t.layer) {
            continue;
        }
        let centerline = track_points(&t.kind);
        let center_distance = centerline
            .windows(2)
            .map(|pair| distance_to_segment(point, pair[0], pair[1]))
            .min()
            .unwrap_or(i64::MAX);
        let d = (center_distance - t.width.raw() / 2).max(0);
        consider(d, Pick::Track(t.id));
    }
    for v in &doc.vias {
        if !pcb_render::build::copper_span(doc, v.from, v.to)
            .into_iter()
            .any(&visible)
        {
            continue;
        }
        let d = (distance(point, v.at) - v.diameter.raw() / 2).max(0);
        consider(d, Pick::Via(v.id));
    }
    for f in &doc.footprints {
        for p in &f.pads {
            if !pcb_render::build::pad_layers(doc, p)
                .into_iter()
                .any(&visible)
                && p.drill.is_none()
            {
                continue;
            }
            let d = pad_contours(p, f)
                .iter()
                .map(|ring| distance_to_polygon(point, ring))
                .min()
                .unwrap_or(i64::MAX);
            consider(
                d,
                Pick::Pad {
                    footprint: f.id,
                    pad: p.id,
                },
            );
        }
    }

    best.map(|(_, p)| p)
}

/// 人读的描述，显示在 HUD 上。
#[must_use]
pub fn describe(doc: &Document, pick: &Pick) -> String {
    let net = |id: Option<EntityId>| {
        id.and_then(|i| doc.net_name(i))
            .unwrap_or("<no net>")
            .to_string()
    };
    match pick {
        Pick::Track(id) => {
            let t = doc.tracks.iter().find(|t| t.id == *id);
            match t {
                Some(t) => format!("track {} {}um", net(t.net), t.width.raw() / 1000),
                None => "track".into(),
            }
        }
        Pick::Via(id) => {
            let v = doc.vias.iter().find(|v| v.id == *id);
            match v {
                Some(v) => format!("via {} {}um", net(v.net), v.diameter.raw() / 1000),
                None => "via".into(),
            }
        }
        Pick::Pad { footprint, pad } => {
            let f = doc.footprints.iter().find(|f| f.id == *footprint);
            match f {
                Some(f) => {
                    let p = f.pads.iter().find(|p| p.id == *pad);
                    match p {
                        Some(p) => format!("{} pad {} {}", f.reference, p.number, net(p.net)),
                        None => f.reference.clone(),
                    }
                }
                None => "pad".into(),
            }
        }
    }
}

/// 被选中图元的高亮几何。
#[must_use]
pub fn highlight(doc: &Document, pick: &Pick) -> Vec<Item> {
    match pick {
        Pick::Track(id) => doc
            .tracks
            .iter()
            .find(|t| t.id == *id)
            .map(|t| {
                vec![Item::Polyline {
                    points: track_points(&t.kind),
                    width: Nm(t.width.raw() + 300_000),
                    closed: false,
                }]
            })
            .unwrap_or_default(),
        Pick::Via(id) => doc
            .vias
            .iter()
            .find(|v| v.id == *id)
            .map(|v| {
                vec![Item::Polygon {
                    points: circle(v.at, Nm(v.diameter.raw() / 2 + 150_000)),
                }]
            })
            .unwrap_or_default(),
        Pick::Pad { footprint, pad } => doc
            .footprints
            .iter()
            .find(|f| f.id == *footprint)
            .and_then(|f| {
                f.pads.iter().find(|p| p.id == *pad).map(|p| {
                    pad_contours(p, f)
                        .into_iter()
                        .map(|points| Item::Polygon { points })
                        .collect()
                })
            })
            .unwrap_or_default(),
    }
}

// ---------------------------------------------------------------- 几何

fn nm(v: f32) -> i64 {
    (f64::from(v) * 1_000_000.0).round() as i64
}

fn to_mm(v: [f32; 2]) -> Point {
    Point::new(nm(v[0]), nm(v[1]))
}

fn distance_to_polygon(p: Point, ring: &[Point]) -> i64 {
    let mut inside = false;
    let mut distance = i64::MAX;
    let Some(mut prev) = ring.last().copied() else {
        return distance;
    };
    for &next in ring {
        distance = distance.min(distance_to_segment(p, prev, next));
        if (prev.y > p.y) != (next.y > p.y) {
            let dy = i128::from(next.y.raw() - prev.y.raw());
            let lhs = i128::from(p.x.raw() - prev.x.raw()) * dy;
            let rhs =
                i128::from(next.x.raw() - prev.x.raw()) * i128::from(p.y.raw() - prev.y.raw());
            if (dy > 0 && lhs < rhs) || (dy < 0 && lhs > rhs) {
                inside = !inside;
            }
        }
        prev = next;
    }
    if inside { 0 } else { distance }
}

fn distance(a: Point, b: Point) -> i64 {
    let dx = f64::from((a.x.raw() - b.x.raw()) as f32);
    let dy = f64::from((a.y.raw() - b.y.raw()) as f32);
    (dx.hypot(dy)) as i64
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> i64 {
    let (px, py) = (p.x.raw() as f64, p.y.raw() as f64);
    let (ax, ay) = (a.x.raw() as f64, a.y.raw() as f64);
    let (bx, by) = (b.x.raw() as f64, b.y.raw() as f64);
    let (dx, dy) = (bx - ax, by - ay);
    let len2 = dx * dx + dy * dy;
    let t = if len2 <= f64::EPSILON {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (ax + dx * t, ay + dy * t);
    ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() as i64
}

fn circle(center: Point, radius: Nm) -> Vec<Point> {
    let r = f64::from(radius.raw() as f32);
    (0..32)
        .map(|i| {
            let a = f64::from(i) / 32.0 * std::f64::consts::TAU;
            let (s, c) = a.sin_cos();
            Point::new(
                center.x.raw() + (c * r).round() as i64,
                center.y.raw() + (s * r).round() as i64,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcb_ir::{Angle, Footprint};
    use pcb_ir::{Layer, LayerId, LayerKind, Net, Pad, PadShape, PadType, Track, TrackKind};

    fn doc() -> Document {
        let net = EntityId::new();
        Document {
            layers: vec![Layer {
                id: LayerId(0),
                name: "F.Cu".into(),
                kind: LayerKind::Copper,
            }],
            nets: vec![Net {
                id: net,
                name: "GND".into(),
            }],
            tracks: vec![Track {
                id: EntityId::new(),
                net: Some(net),
                layer: LayerId(0),
                width: Nm(200_000),
                kind: TrackKind::Line {
                    start: Point::new(0, 0),
                    end: Point::new(10_000_000, 0),
                },
            }],
            ..Document::default()
        }
    }

    #[test]
    fn finds_track_under_cursor() {
        let d = doc();
        let hit = pick(&d, [5.0, 0.1], 0.2, |_| true).expect("应该命中");
        assert!(matches!(hit, Pick::Track(_)));
        assert!(describe(&d, &hit).contains("GND"));
    }

    #[test]
    fn picks_and_highlights_the_copper_of_an_arc() {
        let mut d = doc();
        d.tracks[0].kind = TrackKind::Arc {
            start: Point::new(0, 0),
            mid: Point::new(5_000_000, 5_000_000),
            end: Point::new(10_000_000, 0),
        };
        let hit = pick(&d, [5.0, 5.0], 0.01, |_| true).unwrap();
        assert_eq!(hit, Pick::Track(d.tracks[0].id));
        assert!(pick(&d, [5.0, 0.0], 0.01, |_| true).is_none());
        assert!(
            matches!(&highlight(&d, &hit)[0], Item::Polyline {points, ..} if points == &track_points(&d.tracks[0].kind))
        );
    }

    #[test]
    fn misses_when_far() {
        let d = doc();
        assert!(pick(&d, [5.0, 5.0], 0.2, |_| true).is_none());
    }

    #[test]
    fn finds_pad_by_footprint_frame() {
        let mut d = doc();
        let fp = Footprint {
            id: EntityId::new(),
            library: "R:R".into(),
            reference: "R1".into(),
            value: "1k".into(),
            at: Point::new(20_000_000, 20_000_000),
            rotation: Angle::from_deg(90),
            layer: LayerId(0),
            properties: Vec::new(),
            texts: Vec::new(),
            graphics: Vec::new(),
            pads: vec![Pad {
                id: EntityId::new(),
                number: "1".into(),
                net: None,
                r#type: PadType::Smd,
                shape: PadShape::Rect,
                offset: Point::new(1_000_000, 0),
                rotation: Angle::ZERO,
                size: (Nm(1_000_000), Nm(1_000_000)),
                geometry: pcb_ir::PadGeometry::default(),
                roundrect_rratio: None,
                drill: None,
                layers: vec![pcb_ir::LayerSpec::Layer(LayerId(0))],
            }],
        };
        let pad_id = fp.pads[0].id;
        d.footprints.push(fp);
        // 封装在 (20,20) 转 90°，焊盘偏 (1,0) → 板上位置 (20, 19)
        assert!(pick(&d, [20.0, 19.0], 0.2, |_| false).is_none());
        let hit = pick(&d, [20.0, 19.0], 0.2, |_| true).expect("应该命中焊盘");
        assert_eq!(
            hit,
            Pick::Pad {
                footprint: d.footprints[0].id,
                pad: pad_id
            }
        );
    }
}
