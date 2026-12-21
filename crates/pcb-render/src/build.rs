//! `Document` → [`DrawList`]。
//!
//! 这一层只做几何，不碰像素：出来的坐标仍是板面纳米，视口由后端施加。
//! 两个后端吃同一份指令，是 AGENT.md R2 的结构性要求。
//!
//! 唯一在这里发生的「变换」是封装位姿（旋转 + 平移）：焊盘和封装内图形
//! 在模型里是相对坐标，绘制前必须落到板面上。
//!
//! ## 旋转约定
//!
//! KiCad 的坐标系 Y 轴向下，旋转矩阵是 `[[cos, sin], [-sin, cos]]`
//! （对应 `RotatePoint` 的实现）。90° 的整数倍走精确整数路径，
//! 任意角才用三角函数 —— 前者的结果必须逐纳米精确。

// 几何代码里 x / y / w / h / s / c 是通用写法，长名字反而更难读。
#![allow(clippy::many_single_char_names, clippy::similar_names)]

use std::collections::HashMap;
use std::f64::consts::TAU;

use pcb_ir::{
    Angle, Document, EntityId, Footprint, Graphic, GraphicKind, LayerId, LayerSpec, Nm, Pad,
    PadShape, Point, Rect, TrackKind,
};

use crate::{DrawList, Drill, Item, LayerDraw};

/// 圆弧离散允许的最大弦高（纳米）。1 µm。
pub const ARC_TOLERANCE_NM: i64 = 1_000;

/// 圆的近似段数。
const CIRCLE_SEGMENTS: usize = 48;

/// 把整块板子变成绘制指令。
#[must_use]
pub fn draw_list(doc: &Document) -> DrawList {
    draw_list_with_fills(doc, &[])
}

/// Draw an imported revision using the poured copper cached for that revision.
#[must_use]
pub fn draw_list_with_fills(doc: &Document, fills: &[pcb_ir::ZoneFill]) -> DrawList {
    build_list(doc, fills, None)
}

/// Board entities owning movable artwork, indexed in final per-layer drawing order.
#[derive(Debug, Default)]
pub struct DrawingOwners {
    /// Layer id and index of the primitive within that layer.
    pub items: HashMap<(LayerId, usize), EntityId>,
    /// Electrical nets of tracks, vias, copper lands and filled islands.
    pub nets: HashMap<(LayerId, usize), EntityId>,
    /// Index of a drilled hole in the final drill pass.
    pub drills: HashMap<usize, EntityId>,
}

/// Project editable artwork from exactly the same geometry as a normal render.
#[must_use]
pub fn editable_draw_list(doc: &Document, fills: &[pcb_ir::ZoneFill]) -> (DrawList, DrawingOwners) {
    let mut owners = DrawingOwners::default();
    let list = build_list(doc, fills, Some(&mut owners));
    (list, owners)
}

fn build_list(
    doc: &Document,
    fills: &[pcb_ir::ZoneFill],
    owners: Option<&mut DrawingOwners>,
) -> DrawList {
    let mut drawing = BoardDrawing {
        buckets: Vec::new(),
        drills: Vec::new(),
        owners,
    };
    draw_zones(doc, fills, &mut drawing);

    for t in &doc.tracks {
        let points = track_points(&t.kind);
        drawing.push_with_net(
            Some(t.id),
            t.net,
            t.layer,
            Item::Polyline {
                points,
                width: t.width,
                closed: false,
            },
        );
    }

    for v in &doc.vias {
        let radius = Nm(v.diameter.raw() / 2);
        for layer in copper_span(doc, v.from, v.to) {
            drawing.push_with_net(
                None,
                v.net,
                layer,
                Item::Polygon {
                    points: circle(v.at, radius),
                },
            );
        }
        drawing.drills.push(Drill {
            center: v.at,
            size: (v.drill, v.drill),
            rotation: Angle::ZERO,
        });
    }

    for f in &doc.footprints {
        footprint(doc, &mut drawing, f);
    }

    for t in doc.texts.iter().filter(|t| !t.hidden) {
        drawing.push(
            None,
            t.layer,
            Item::Text {
                text: t.text.clone(),
                layout: crate::font::Layout {
                    at: t.at,
                    size: t.size,
                    thickness: t.thickness,
                    rotation: t.rotation,
                    mirrored: t.mirrored,
                    h_align: t.h_align,
                    v_align: t.v_align,
                },
            },
        );
    }

    for g in &doc.graphics {
        for item in graphic_items(g, |p| p) {
            drawing.push(None, g.layer, item);
        }
    }

    let layers = order(doc, &drawing.buckets);
    let mut bounds: Option<Rect> = None;
    for l in &layers {
        grow_rect(&mut bounds, l.bounds);
    }
    DrawList {
        layers,
        drills: drawing.drills,
        overlays: Vec::new(),
        bounds: bounds.unwrap_or_default(),
    }
}

fn draw_zones(doc: &Document, fills: &[pcb_ir::ZoneFill], drawing: &mut BoardDrawing) {
    // A rule boundary can cross pads or lie outside the board. Only a cached
    // filled_polygon is copper; an unfilled zone has an editable perimeter.
    let zone_nets: HashMap<_, _> = doc
        .zones
        .iter()
        .filter_map(|z| z.net.map(|n| (z.id, n)))
        .collect();
    let mut filled_layers = std::collections::HashSet::new();
    for fill in fills {
        drawing.push_with_net(
            None,
            zone_nets.get(&fill.zone).copied(),
            fill.layer,
            Item::Zone {
                points: fill.points.clone(),
            },
        );
        filled_layers.insert((fill.zone, fill.layer));
    }
    for z in &doc.zones {
        for &layer in &z.layers {
            if !filled_layers.contains(&(z.id, layer)) && z.outline.len() >= 2 {
                drawing.push(
                    None,
                    layer,
                    Item::Polyline {
                        points: z.outline.clone(),
                        width: Nm(50_000),
                        closed: true,
                    },
                );
            }
        }
    }
}

/// Outer dimensions of the Edge.Cuts centerlines in board coordinates, including
/// milling geometry inside placed footprints. A plot pen width adds no material.
#[must_use]
pub fn board_outline_bounds(doc: &Document) -> Option<Rect> {
    let mut bounds = None;
    for path in board_outline_paths(doc) {
        for p in path {
            grow(&mut bounds, p);
        }
    }
    bounds
}

/// Centerlines for board-edge routing and sizing, including footprint-local milling.
#[must_use]
pub fn board_outline_paths(doc: &Document) -> Vec<Vec<Point>> {
    let Some(edge) = doc
        .layers
        .iter()
        .find(|l| l.name == "Edge.Cuts")
        .map(|l| l.id)
    else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    let mut push = |kind: &GraphicKind, mut path: Vec<Point>| {
        if closed(kind) && path.first() != path.last() {
            path.push(path[0]);
        }
        if path.len() >= 2 {
            paths.push(path);
        }
    };
    for g in doc.graphics.iter().filter(|g| g.layer == edge) {
        push(&g.kind, graphic_path(&g.kind, |p| p));
    }
    for f in &doc.footprints {
        for g in f.graphics.iter().filter(|g| g.layer == edge) {
            push(
                &g.kind,
                graphic_path(&g.kind, |p| place(p, f.rotation, f.at)),
            );
        }
    }
    paths
}

// ---------------------------------------------------------------- 元件

fn footprint(doc: &Document, drawing: &mut BoardDrawing, f: &Footprint) {
    for p in &f.pads {
        let contours = pad_contours(p, f);
        for layer in pad_layers(doc, p) {
            // The paste and mask apertures share their land's geometry, but carry no copper.
            let net = p.net.filter(|_| {
                doc.layers
                    .iter()
                    .any(|l| l.id == layer && l.kind == pcb_ir::LayerKind::Copper)
            });
            for points in &contours {
                drawing.push_with_net(
                    Some(f.id),
                    net,
                    layer,
                    Item::Polygon {
                        points: points.clone(),
                    },
                );
            }
        }
        if let Some(d) = &p.drill {
            if let Some(owners) = &mut drawing.owners {
                owners.drills.insert(drawing.drills.len(), f.id);
            }
            drawing.drills.push(pad_drill(d, p, f));
        }
    }

    let xf = |p: Point| place(p, f.rotation, f.at);
    for g in &f.graphics {
        for item in graphic_items(g, xf) {
            drawing.push(Some(f.id), g.layer, item);
        }
    }

    for t in f.texts.iter().filter(|t| !t.hidden) {
        drawing.push(
            Some(f.id),
            t.layer,
            Item::Text {
                text: expand_fields(&t.text, f),
                layout: crate::font::Layout {
                    at: xf(t.at),
                    size: t.size,
                    thickness: t.thickness,
                    rotation: if t.unlocked {
                        t.rotation
                    } else {
                        upright(t.rotation)
                    },
                    mirrored: t.mirrored,
                    h_align: t.h_align,
                    v_align: t.v_align,
                },
            },
        );
    }

    for p in f.properties.iter().filter(|p| !p.hidden) {
        let Some(layer) = p.layer else { continue };
        drawing.push(
            Some(f.id),
            layer,
            Item::Text {
                text: expand_fields(&p.value, f),
                layout: crate::font::Layout {
                    at: xf(p.at),
                    size: p.text_size,
                    thickness: p.text_thickness,
                    rotation: if p.unlocked {
                        p.rotation
                    } else {
                        upright(p.rotation)
                    },
                    mirrored: p.mirrored,
                    h_align: p.h_align,
                    v_align: p.v_align,
                },
            },
        );
    }
}

fn expand_fields(mut src: &str, footprint: &Footprint) -> String {
    let mut text = String::with_capacity(src.len());
    while let Some((prefix, tail)) = src.split_once("${") {
        let Some((field, rest)) = tail.split_once('}') else {
            break;
        };
        text.push_str(prefix);
        let value = match field {
            "REFERENCE" => Some(footprint.reference.as_str()),
            "VALUE" => Some(footprint.value.as_str()),
            _ => footprint
                .properties
                .iter()
                .find(|p| p.key == field)
                .map(|p| p.value.as_str()),
        };
        if let Some(value) = value {
            text.push_str(value);
        } else {
            text.push_str("${");
            text.push_str(field);
            text.push('}');
        }
        src = rest;
    }
    text.push_str(src);
    text
}

/// 焊盘轮廓，**以焊盘中心为原点**，尚未旋转。
pub fn pad_outline(p: &Pad) -> Vec<Point> {
    let (w, h) = (p.size.0.raw(), p.size.1.raw());
    match p.shape {
        PadShape::Circle => circle(Point::default(), Nm(w / 2)),
        PadShape::Oval => stadium(w, h),
        PadShape::RoundRect => round_rect(p),
        PadShape::Trapezoid => {
            let (x, y) = (w / 2, h / 2);
            let d = p.geometry.rect_delta.unwrap_or_default();
            let (dx, dy) = (d.x.raw() / 2, d.y.raw() / 2);
            vec![
                Point::new(-x + dy, -y - dx),
                Point::new(x - dy, -y + dx),
                Point::new(x + dy, y - dx),
                Point::new(-x - dy, y + dx),
            ]
        }
        PadShape::Custom
            if p.geometry
                .custom_options
                .as_ref()
                .is_none_or(|c| !c.rectangular_anchor) =>
        {
            circle(Point::default(), Nm(w / 2))
        }
        PadShape::Rect | PadShape::Custom | PadShape::Unknown(_) => rect_points(w, h),
    }
}

fn rect_points(w: i64, h: i64) -> Vec<Point> {
    let (x, y) = (w / 2, h / 2);
    vec![
        Point::new(-x, -y),
        Point::new(x, -y),
        Point::new(x, y),
        Point::new(-x, y),
    ]
}

/// 圆角矩形。圆角半径是短边的一个比例（KiCad 的 `roundrect_rratio`）。
fn round_rect(pad: &Pad) -> Vec<Point> {
    let (w, h) = (pad.size.0.raw(), pad.size.1.raw());
    let (x, y) = (w / 2, h / 2);
    let scaled = |ratio: i64| {
        i64::try_from(i128::from(ratio.clamp(0, 500_000)) * i128::from(w.min(h)) / 1_000_000)
            .unwrap_or(0)
    };
    let r = scaled(pad.roundrect_rratio.unwrap_or(250_000));
    let bevel = scaled(pad.geometry.chamfer_ratio.unwrap_or(200_000));
    let mut out = Vec::new();
    for (name, sx, sy, quarter) in [
        ("bottom_right", 1, 1, 0),
        ("bottom_left", -1, 1, 1),
        ("top_left", -1, -1, 2),
        ("top_right", 1, -1, 3),
    ] {
        let chamfer = pad.geometry.chamfer.iter().any(|c| c == name);
        let radius = if chamfer { bevel } else { r };
        let (cx, cy) = (sx * (x - radius), sy * (y - radius));
        if radius == 0 {
            out.push(Point::new(cx, cy));
            continue;
        }
        let steps = if chamfer { 1 } else { 8 };
        for i in 0..=steps {
            let a = (f64::from(quarter) + f64::from(i) / f64::from(steps)) * TAU / 4.0;
            let (s, c) = a.sin_cos();
            out.push(Point::new(
                cx + round_f64(c * radius as f64),
                cy + round_f64(s * radius as f64),
            ));
        }
    }
    out
}

/// 两个端圆之间的直边与长轴平行。
fn stadium(w: i64, h: i64) -> Vec<Point> {
    if w == h {
        return circle(Point::default(), Nm(w / 2));
    }
    let r = w.min(h) / 2;
    let dx = (w - h).abs() / 2;
    let steps = 16;
    let mut out = Vec::new();
    for (cx, start) in [(dx, -0.25), (-dx, 0.25)] {
        for i in 0..=steps {
            let a = (start + f64::from(i) / f64::from(steps) * 0.5) * TAU;
            let (s, c) = a.sin_cos();
            let (x, y) = (cx + round_f64(c * r as f64), round_f64(s * r as f64));
            out.push(if w > h {
                Point::new(x, y)
            } else {
                Point::new(-y, x)
            });
        }
    }
    out
}

fn pad_drill(d: &pcb_ir::Drill, p: &Pad, f: &Footprint) -> Drill {
    Drill {
        center: pad_anchor(p, f),
        size: d.size,
        rotation: p.rotation,
    }
}

impl Drill {
    /// 钻孔实际轮廓，含旋转槽的两个端圆。
    #[must_use]
    pub fn outline(&self) -> Vec<Point> {
        stadium(self.size.0.raw(), self.size.1.raw())
            .into_iter()
            .map(|p| place(p, self.rotation, self.center))
            .collect()
    }
}

fn circle(center: Point, radius: Nm) -> Vec<Point> {
    let r = f64::from(i32::try_from(radius.raw()).unwrap_or(i32::MAX));
    (0..CIRCLE_SEGMENTS)
        .map(|i| {
            let a = i as f64 / CIRCLE_SEGMENTS as f64 * TAU;
            let (s, c) = a.sin_cos();
            Point::new(
                center.x.raw() + round_f64(c * r),
                center.y.raw() + round_f64(s * r),
            )
        })
        .collect()
}

// ---------------------------------------------------------------- 图形

/// 非电气图形 → 指令。`xf` 负责封装位姿。
fn graphic_path(kind: &GraphicKind, xf: impl Fn(Point) -> Point) -> Vec<Point> {
    match kind {
        GraphicKind::Line { start, end } => vec![xf(*start), xf(*end)],
        GraphicKind::Rect { start, end } => {
            let r = Rect::from_points(*start, *end);
            vec![
                xf(r.min),
                xf(Point::new(r.max.x.raw(), r.min.y.raw())),
                xf(r.max),
                xf(Point::new(r.min.x.raw(), r.max.y.raw())),
                xf(r.min),
            ]
        }
        GraphicKind::Circle { center, end } => {
            let radius = i64::try_from(pcb_geom::len_sq(*center, *end).isqrt()).unwrap_or(0);
            circle(xf(*center), Nm(radius))
        }
        GraphicKind::Arc { start, mid, end } => arc_points(xf(*start), xf(*mid), xf(*end)),
        GraphicKind::Poly { points } => points.iter().copied().map(xf).collect(),
    }
}

fn closed(kind: &GraphicKind) -> bool {
    matches!(
        kind,
        GraphicKind::Rect { .. } | GraphicKind::Circle { .. } | GraphicKind::Poly { .. }
    )
}

fn graphic_items(g: &Graphic, xf: impl Fn(Point) -> Point) -> Vec<Item> {
    let points = graphic_path(&g.kind, xf);
    let mut items = Vec::new();
    if g.filled && closed(&g.kind) {
        items.push(Item::Polygon {
            points: points.clone(),
        });
    }
    if g.width.raw() > 0 || items.is_empty() {
        let width = if g.width.raw() > 0 {
            g.width
        } else {
            Nm(100_000)
        };
        items.push(Item::Polyline {
            points,
            width,
            closed: closed(&g.kind),
        });
    }
    items
}

// ---------------------------------------------------------------- 层

struct BoardDrawing<'a> {
    buckets: Vec<(LayerId, Vec<Item>)>,
    drills: Vec<Drill>,
    owners: Option<&'a mut DrawingOwners>,
}

impl BoardDrawing<'_> {
    fn push(&mut self, owner: Option<EntityId>, layer: LayerId, item: Item) {
        self.push_with_net(owner, None, layer, item);
    }

    fn push_with_net(
        &mut self,
        owner: Option<EntityId>,
        net: Option<EntityId>,
        layer: LayerId,
        item: Item,
    ) {
        let items = if let Some(index) = self.buckets.iter().position(|(id, _)| *id == layer) {
            &mut self.buckets[index].1
        } else {
            self.buckets.push((layer, Vec::new()));
            &mut self.buckets.last_mut().expect("just pushed a layer").1
        };
        if let Some(owners) = &mut self.owners {
            let key = (layer, items.len());
            if let Some(id) = owner {
                owners.items.insert(key, id);
            }
            if let Some(id) = net {
                owners.nets.insert(key, id);
            }
        }
        items.push(item);
    }
}

/// 绘制顺序：铜层从下往上，然后丝印/板框等覆盖层。
///
/// 叠层顺序由 `Document::layers` 的位置表达（`LayerId` 不表达顺序）。
fn order(doc: &Document, buckets: &[(LayerId, Vec<Item>)]) -> Vec<LayerDraw> {
    let mut out: Vec<LayerDraw> = Vec::new();
    let by_id = |id: LayerId| {
        buckets
            .iter()
            .find(|(l, _)| *l == id)
            .map(|(_, items)| items.clone())
            .unwrap_or_default()
    };

    let mut copper: Vec<LayerId> = Vec::new();
    let mut others: Vec<LayerId> = Vec::new();
    for l in &doc.layers {
        let has = buckets.iter().any(|(id, _)| *id == l.id);
        if !has {
            continue;
        }
        if l.kind == pcb_ir::LayerKind::Copper {
            copper.push(l.id);
        } else {
            others.push(l.id);
        }
    }
    // 铜层反序：B.Cu 在最下面
    let push_layer = |out: &mut Vec<LayerDraw>, id: LayerId| {
        let items = by_id(id);
        let mut bounds = None;
        for item in &items {
            grow_item(&mut bounds, item);
        }
        out.push(LayerDraw {
            layer: id,
            items,
            bounds: bounds.unwrap_or_default(),
        });
    };

    for id in copper.into_iter().rev() {
        push_layer(&mut out, id);
    }
    for id in others {
        push_layer(&mut out, id);
    }
    out
}

/// 过孔跨过的铜层。
#[must_use]
pub fn copper_span(doc: &Document, from: LayerId, to: LayerId) -> Vec<LayerId> {
    let pos = |id: LayerId| doc.layers.iter().position(|l| l.id == id);
    let (Some(a), Some(b)) = (pos(from), pos(to)) else {
        return vec![from];
    };
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    doc.layers[lo..=hi]
        .iter()
        .filter(|l| l.kind == pcb_ir::LayerKind::Copper)
        .map(|l| l.id)
        .collect()
}

/// 焊盘落在哪些层。`*.Cu` 这类通配展开到所有铜层。
pub fn pad_layers(doc: &Document, p: &Pad) -> Vec<LayerId> {
    let bare_hole = p.r#type == pcb_ir::PadType::NpThroughHole
        && matches!(p.shape, PadShape::Circle | PadShape::Oval)
        && p.drill
            .is_some_and(|d| d.size == p.size && d.offset == Point::default());
    doc.layers
        .iter()
        .filter(|l| {
            if bare_hole && l.kind == pcb_ir::LayerKind::Copper {
                return false;
            }
            p.layers.iter().any(|s| match s {
                LayerSpec::Layer(id) => *id == l.id,
                LayerSpec::Wildcard(w) if w == "*.Cu" => l.kind == pcb_ir::LayerKind::Copper,
                LayerSpec::Wildcard(w) if w == "F&B.Cu" => {
                    matches!(l.name.as_str(), "F.Cu" | "B.Cu")
                }
                LayerSpec::Wildcard(w) => w.strip_prefix("*.").is_some_and(|suffix| {
                    l.name
                        .split_once('.')
                        .is_some_and(|(side, ty)| matches!(side, "F" | "B") && ty == suffix)
                }),
            })
        })
        .map(|l| l.id)
        .collect()
}

// ---------------------------------------------------------------- 变换

/// 绕原点旋转。90° 的整数倍走精确整数路径。
pub fn rotate(p: Point, a: Angle) -> Point {
    match a.millideg().rem_euclid(360_000) {
        0 => p,
        90_000 => Point::new(p.y.raw(), -p.x.raw()),
        180_000 => Point::new(-p.x.raw(), -p.y.raw()),
        270_000 => Point::new(-p.y.raw(), p.x.raw()),
        _ => {
            let th = f64::from(a.millideg()) * std::f64::consts::PI / 180_000.0;
            let (s, c) = th.sin_cos();
            let (x, y) = (p.x.raw() as f64, p.y.raw() as f64);
            Point::new(round_f64(x * c + y * s), round_f64(-x * s + y * c))
        }
    }
}

/// 把角度归到 (-90°, 90°]，让文字始终正着看。
fn upright(a: Angle) -> Angle {
    let m = a.millideg().rem_euclid(360_000);
    Angle(if m > 90_000 && m <= 270_000 {
        m - 180_000
    } else {
        m
    })
}

/// 一个图元的包围盒。
fn grow_item(bounds: &mut Option<Rect>, item: &Item) {
    match item {
        Item::Polygon { points } | Item::Zone { points } => grow_all(bounds, points, Nm::ZERO),
        Item::Quad { corners } => grow_all(bounds, corners, Nm::ZERO),
        Item::Polyline { points, width, .. } => grow_all(bounds, points, *width),
        Item::Text { text, layout } => {
            for stroke in layout.strokes(text) {
                grow_all(bounds, &stroke, layout.thickness);
            }
        }
    }
}

fn grow_rect(bounds: &mut Option<Rect>, r: Rect) {
    grow(bounds, r.min);
    grow(bounds, r.max);
}

fn place(p: Point, rotation: Angle, at: Point) -> Point {
    let r = rotate(p, rotation);
    Point::new(r.x.raw() + at.x.raw(), r.y.raw() + at.y.raw())
}

/// 焊盘锚点（钻孔中心），相对封装定位。
fn pad_anchor(p: &Pad, f: &Footprint) -> Point {
    place(p.offset, f.rotation, f.at)
}

/// 铜形上的一点 → 板面坐标。位置在封装坐标系中，铜形方向已是板面角度。
pub fn place_pad(q: Point, p: &Pad, f: &Footprint) -> Point {
    let offset = p.drill.map(|d| d.offset).unwrap_or_default();
    place(
        Point::new(q.x.raw() + offset.x.raw(), q.y.raw() + offset.y.raw()),
        p.rotation,
        pad_anchor(p, f),
    )
}

/// 焊盘的板面实心轮廓；自定义铜形为这些轮廓的并集。
#[must_use]
pub fn pad_contours(p: &Pad, f: &Footprint) -> Vec<Vec<Point>> {
    let xf = |q| place_pad(q, p, f);
    let mut contours = vec![pad_outline(p).into_iter().map(xf).collect()];
    if let Some(primitives) = &p.geometry.primitives {
        for primitive in primitives {
            let mut points = graphic_path(&primitive.kind, xf);
            let closed = closed(&primitive.kind);
            if closed && primitive.filled {
                contours.push(points.clone());
            }
            if primitive.width.raw() > 0 {
                if closed && points.first() != points.last() {
                    points.extend(points.first().copied());
                }
                for edge in points.windows(2) {
                    contours.push(stroked_segment(edge[0], edge[1], primitive.width));
                }
            }
        }
    }
    contours
}

fn stroked_segment(a: Point, b: Point, width: Nm) -> Vec<Point> {
    let (dx, dy) = (
        (b.x.raw() - a.x.raw()) as f64,
        (b.y.raw() - a.y.raw()) as f64,
    );
    let angle = dy.atan2(dx);
    let r = width.raw() as f64 / 2.0;
    let mut points = Vec::new();
    for (center, phase) in [(b, -0.25), (a, 0.25)] {
        for i in 0..=16 {
            let (sin, cos) = (angle + TAU * (phase + f64::from(i) / 32.0)).sin_cos();
            points.push(Point::new(
                center.x.raw() + round_f64(r * cos),
                center.y.raw() + round_f64(r * sin),
            ));
        }
    }
    points
}

// ---------------------------------------------------------------- 弧

/// Board-space routing centerline, also used for probing in the editor.
#[must_use]
pub fn track_points(kind: &TrackKind) -> Vec<Point> {
    match *kind {
        TrackKind::Line { start, end } => vec![start, end],
        TrackKind::Arc { start, mid, end } => arc_points(start, mid, end),
    }
}

/// 三点定弧 → 折线。三点共线时退化成直线。
fn arc_points(start: Point, mid: Point, end: Point) -> Vec<Point> {
    // Compute around the start, so translating a short arc far from the origin
    // cannot make the circumcenter calculation lose precision.
    let relative = |p: Point| {
        (
            (p.x.raw() - start.x.raw()) as f64,
            (p.y.raw() - start.y.raw()) as f64,
        )
    };
    let (bx, by) = relative(mid);
    let (cx, cy) = relative(end);
    let cross = bx * cy - by * cx;
    if cross == 0.0 {
        return vec![start, end];
    }
    let b2 = bx * bx + by * by;
    let c2 = cx * cx + cy * cy;
    let ox = (b2 * cy - c2 * by) / (2.0 * cross);
    let oy = (bx * c2 - cx * b2) / (2.0 * cross);
    let radius = ox.hypot(oy);
    let start_angle = (-oy).atan2(-ox);
    let direction = cross.signum();
    let distance = |angle: f64| ((angle - start_angle) * direction).rem_euclid(TAU);
    let sweep = distance((cy - oy).atan2(cx - ox));
    let point_at = |d: f64| {
        let (sin, cos) = (start_angle + direction * d).sin_cos();
        Point::new(
            start.x.raw() + round_f64(ox + radius * cos),
            start.y.raw() + round_f64(oy + radius * sin),
        )
    };
    // Keep source endpoints and the mid point exact, and retain each cardinal
    // extremum for fit/measurement even when the curve is sampled coarsely.
    let mut stops = vec![(distance((by - oy).atan2(bx - ox)), mid), (sweep, end)];
    for quadrant in 0..4 {
        let d = distance(f64::from(quadrant) * TAU / 4.0);
        if d > 0.0 && d < sweep {
            stops.push((d, point_at(d)));
        }
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    let max_step = 4.0
        * (ARC_TOLERANCE_NM as f64 / (2.0 * radius))
            .min(1.0)
            .sqrt()
            .asin();
    let mut points = vec![start];
    let mut last = 0.0;
    for (d, p) in stops {
        let steps = (((d - last) / max_step).ceil() as usize).clamp(1, 65_536);
        for i in 1..steps {
            points.push(point_at(last + (d - last) * i as f64 / steps as f64));
        }
        if points.last() != Some(&p) {
            points.push(p);
        }
        last = d;
    }
    points
}

fn round_f64(v: f64) -> i64 {
    if v.is_finite() {
        #[allow(clippy::cast_possible_truncation)]
        {
            v.round() as i64
        }
    } else {
        0
    }
}

// ---------------------------------------------------------------- 包围盒

fn grow_all(bounds: &mut Option<Rect>, points: &[Point], width: Nm) {
    let half = width.raw() / 2;
    if let Some(first) = points.first() {
        grow(
            bounds,
            Point::new(first.x.raw() - half, first.y.raw() - half),
        );
        grow(
            bounds,
            Point::new(first.x.raw() + half, first.y.raw() + half),
        );
    }
    for p in points {
        grow(bounds, Point::new(p.x.raw() - half, p.y.raw() - half));
        grow(bounds, Point::new(p.x.raw() + half, p.y.raw() + half));
    }
}

/// 占用范围包括焊盘、槽孔及实体相关的封装图形。
#[must_use]
pub fn footprint_bounds(doc: &Document, f: &Footprint) -> Option<Rect> {
    let mut bounds = None;
    for p in &f.pads {
        for contour in pad_contours(p, f) {
            grow_all(&mut bounds, &contour, Nm::ZERO);
        }
        if let Some(d) = &p.drill {
            grow_all(&mut bounds, &pad_drill(d, p, f).outline(), Nm::ZERO);
        }
    }
    for g in &f.graphics {
        if doc
            .layers
            .iter()
            .find(|l| l.id == g.layer)
            .is_some_and(|l| {
                l.name.ends_with(".CrtYd")
                    || l.name.ends_with(".Fab")
                    || l.name.ends_with(".SilkS")
                    || l.name == "Edge.Cuts"
            })
        {
            grow_all(
                &mut bounds,
                &graphic_path(&g.kind, |q| place(q, f.rotation, f.at)),
                g.width,
            );
        }
    }
    bounds
}

fn grow(bounds: &mut Option<Rect>, p: Point) {
    *bounds = Some(match *bounds {
        None => Rect { min: p, max: p },
        Some(r) => Rect {
            min: Point::new(r.min.x.raw().min(p.x.raw()), r.min.y.raw().min(p.y.raw())),
            max: Point::new(r.max.x.raw().max(p.x.raw()), r.max.y.raw().max(p.y.raw())),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: i64, y: i64) -> Point {
        Point::new(x, y)
    }

    #[test]
    fn quarter_turns_are_exact() {
        let q = p(1_000_000, 0);
        assert_eq!(rotate(q, Angle::from_deg(90)), p(0, -1_000_000));
        assert_eq!(rotate(q, Angle::from_deg(180)), p(-1_000_000, 0));
        assert_eq!(rotate(q, Angle::from_deg(270)), p(0, 1_000_000));
        assert_eq!(rotate(q, Angle::from_deg(360)), q);
    }

    #[test]
    fn arc_passes_through_mid() {
        let pts = arc_points(p(-1_000_000, 0), p(0, -1_000_000), p(1_000_000, 0));
        assert!(pts.len() > 4);
        let mid = pts[pts.len() / 2];
        assert!(
            (mid.y.raw() + 1_000_000).abs() < 50_000,
            "中点应接近 (0,-1)，实际 {mid:?}"
        );
    }

    #[test]
    fn stickhub_arc_keeps_both_routing_junctions_and_source_midpoint() {
        // KiCad's F.Cu Gerber uses the same centerline to < 50 nm.
        let a = p(152_494_224, 93_454_224);
        let m = p(152_927_769, 94_103_070);
        let b = p(153_080_010, 94_868_437);
        let points = arc_points(a, m, b);
        assert_eq!(points.first(), Some(&a));
        assert_eq!(points.last(), Some(&b));
        assert!(points.contains(&m));
        assert!(points.windows(2).all(|pair| pair[0] != pair[1]));
    }

    #[test]
    fn collinear_arc_degrades_to_line() {
        let pts = arc_points(p(0, 0), p(1, 0), p(2, 0));
        assert_eq!(pts, vec![p(0, 0), p(2, 0)]);
    }

    /// 真实数据：pic_programmer 的 RV1 在 (127.635, 90.805)、转 180°，
    /// 焊盘 `(at 10.16 2.54)`。KiCad 导出的 Gerber flash 在 (117.475, -88.265)
    /// （Gerber 的 Y 轴朝上，所以取反后比）。这条断言锁的是旋转约定本身。
    #[test]
    fn placement_matches_kicad_gerber() {
        let f = Footprint {
            id: pcb_ir::EntityId::new(),
            library: "L:RV".into(),
            reference: "RV1".into(),
            value: "10k".into(),
            at: p(127_635_000, 90_805_000),
            rotation: Angle::from_deg(180),
            layer: LayerId(0),
            properties: Vec::new(),
            texts: Vec::new(),
            graphics: Vec::new(),
            pads: Vec::new(),
        };
        let pad = Pad {
            id: pcb_ir::EntityId::new(),
            number: "2".into(),
            net: None,
            r#type: pcb_ir::PadType::ThroughHole,
            shape: PadShape::Circle,
            offset: p(10_160_000, 2_540_000),
            rotation: Angle::ZERO,
            size: (Nm(1_600_000), Nm(1_600_000)),
            geometry: pcb_ir::PadGeometry::default(),
            roundrect_rratio: None,
            drill: None,
            layers: vec![LayerSpec::Layer(LayerId(0))],
        };
        assert_eq!(place_pad(p(0, 0), &pad, &f), p(117_475_000, 88_265_000));
    }

    #[test]
    fn pad_is_placed_with_footprint_rotation() {
        let f = Footprint {
            id: pcb_ir::EntityId::new(),
            library: "L:R".into(),
            reference: "R1".into(),
            value: "1k".into(),
            at: p(10_000_000, 20_000_000),
            rotation: Angle::from_deg(90),
            layer: LayerId(0),
            properties: Vec::new(),
            texts: Vec::new(),
            graphics: Vec::new(),
            pads: Vec::new(),
        };
        let pad = Pad {
            id: pcb_ir::EntityId::new(),
            number: "1".into(),
            net: None,
            r#type: pcb_ir::PadType::Smd,
            shape: PadShape::Rect,
            offset: p(1_000_000, 0),
            rotation: Angle::ZERO,
            size: (Nm(1_000_000), Nm(1_000_000)),
            geometry: pcb_ir::PadGeometry::default(),
            roundrect_rratio: None,
            drill: None,
            layers: vec![LayerSpec::Layer(LayerId(0))],
        };
        // 焊盘在封装原点右侧 1mm，封装转 90° → 落到原点上方 1mm
        assert_eq!(place_pad(p(0, 0), &pad, &f), p(10_000_000, 19_000_000));
    }
}
