//! `DrawList` → 三角形。
//!
//! 这是 wgpu 后端的前半段：把与后端无关的指令变成顶点。用 lyon 做三角化，
//! 之后的绘制就是一次带索引的 draw call。
//!
//! 单位换成毫米（f32）。板子的纳米坐标最大到 1e8 量级，直接塞进 f32
//! 会丢掉几纳米的精度；换成毫米后 1e-7 的相对精度远够用。

use bytemuck::{Pod, Zeroable};
use lyon::math::point;
use lyon::path::Path;
use lyon::tessellation::{
    BuffersBuilder, FillOptions, FillTessellator, FillVertex, LineCap, LineJoin, StrokeOptions,
    StrokeTessellator, StrokeVertex, VertexBuffers,
};
use pcb_ir::{Document, Point};
use pcb_render::raster::Theme;
use pcb_render::{DrawList, Item};

/// 顶点：位置（毫米）+ 颜色。
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Vertex {
    /// 板面坐标，毫米。
    pub pos: [f32; 2],
    /// RGBA，0..1。
    pub color: [f32; 4],
    /// GPU net slot, zero for non-electrical artwork.
    pub net_slot: u32,
}

/// 三角化结果。
#[derive(Default)]
pub struct Mesh {
    /// 顶点。
    pub vertices: Vec<Vertex>,
    /// 索引。
    pub indices: Vec<u32>,
    /// 包围盒（毫米）。
    pub bounds: Option<([f32; 2], [f32; 2])>,
}

impl Mesh {
    /// 顶点数。
    #[must_use]
    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// 三角形数。
    #[must_use]
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }
}

/// 一层三角化后的结果。
pub struct LayerMesh {
    pub(crate) copper: Vec<crate::hover::CopperItem>,
    /// 层。
    pub layer: pcb_ir::LayerId,
    /// 这一层的网格。
    pub mesh: Mesh,
}

/// 整张图三角化后的结果。
#[derive(Default)]
pub struct Scene {
    pub(crate) net_slots: std::collections::HashMap<pcb_ir::EntityId, u32>,
    /// 逐层网格。分开存是为了能单独开关某一层。
    pub layers: Vec<LayerMesh>,
    /// 钻孔。不属于任何一层，最后画。
    pub drills: Mesh,
    /// 默认取景范围（毫米）。优先采用板框中心线，否则使用可见几何。
    pub bounds: Option<([f32; 2], [f32; 2])>,
}

/// 三角化整张图。
#[must_use]
pub fn tessellate(
    list: &DrawList,
    doc: &Document,
    theme: &Theme,
    owners: &pcb_render::build::DrawingOwners,
) -> Scene {
    let net_slots = doc
        .nets
        .iter()
        .zip(1u32..)
        .map(|(n, slot)| (n.id, slot))
        .collect();
    let mut scene = Scene {
        net_slots,
        ..Scene::default()
    };
    let mut fill = FillTessellator::new();
    let mut stroke = StrokeTessellator::new();

    for layer in &list.layers {
        let Some(rgba) = theme.color(doc, layer.layer) else {
            continue;
        };
        let color = to_f32(rgba);
        let mut mesh = Mesh::default();

        let track_copper = doc
            .layers
            .iter()
            .any(|l| l.id == layer.layer && l.kind == pcb_ir::LayerKind::Copper);
        let mut copper = Vec::new();
        for (i, item) in layer.items.iter().enumerate() {
            let first_vertex = mesh.vertices.len();
            let first_index = mesh.indices.len();
            emit(&mut mesh, &mut fill, &mut stroke, item, color);
            if track_copper {
                let net = owners.nets.get(&(layer.layer, i)).copied();
                if let Some(slot) = net.and_then(|id| scene.net_slots.get(&id)) {
                    for v in &mut mesh.vertices[first_vertex..] {
                        v.net_slot = *slot;
                    }
                }
                copper.extend(crate::hover::CopperItem::from_mesh(
                    net,
                    &mesh,
                    first_vertex,
                    first_index,
                ));
            }
        }
        if mesh.vertices.is_empty() {
            continue;
        }
        for p in &mesh.vertices {
            grow(&mut scene.bounds, p.pos);
        }
        scene.layers.push(LayerMesh {
            layer: layer.layer,
            copper,
            mesh,
        });
    }

    // 孔最后挖：和 tiny-skia 后端一样，用背景色覆盖。
    // 真挖洞要布尔运算，而「孔」在视觉上就是背景，覆盖是等价且便宜的。
    let hole = to_f32(theme.background);
    for d in &list.drills {
        let polygon = d.outline();
        fill_path(&mut scene.drills, &mut fill, &polygon, true, hole);
    }

    if let Some(outline) = pcb_render::build::board_outline_bounds(doc) {
        scene.bounds = Some((
            [mm(outline.min), mm_y(outline.min)],
            [mm(outline.max), mm_y(outline.max)],
        ));
    }
    scene
}

/// 高亮用的网格：把一批图元按给定颜色三角化。
#[must_use]
pub fn tessellate_items(items: &[Item], color: [u8; 4]) -> Mesh {
    let mut mesh = Mesh::default();
    let mut fill = FillTessellator::new();
    let mut stroke = StrokeTessellator::new();
    let color = to_f32(color);
    for item in items {
        emit(&mut mesh, &mut fill, &mut stroke, item, color);
    }
    mesh
}

fn emit(
    mesh: &mut Mesh,
    fill: &mut FillTessellator,
    stroke: &mut StrokeTessellator,
    item: &Item,
    color: [f32; 4],
) {
    match item {
        Item::Polygon { points } => fill_path(mesh, fill, points, true, color),
        Item::Quad { corners } => fill_path(mesh, fill, corners, true, color),
        Item::Zone { points } => {
            let mut translucent = color;
            translucent[3] = 90.0 / 255.0;
            fill_path(mesh, fill, points, true, translucent);
        }
        Item::Polyline {
            points,
            width,
            closed,
        } => stroke_path(mesh, stroke, points, *closed, *width, color),
        Item::Text { text, layout } => {
            for poly in layout.strokes(text) {
                stroke_path(mesh, stroke, &poly, false, layout.thickness, color);
            }
        }
    }
}

fn grow(bounds: &mut Option<([f32; 2], [f32; 2])>, p: [f32; 2]) {
    *bounds = Some(match *bounds {
        None => (p, p),
        Some((min, max)) => (
            [min[0].min(p[0]), min[1].min(p[1])],
            [max[0].max(p[0]), max[1].max(p[1])],
        ),
    });
}

/// sRGB 8 位 → 线性 f32。
///
/// 渲染目标是 sRGB 格式，写进去的值必须是线性空间，否则会被再编码一次，
/// 整张图发白（第一次跑出来就是这个德行）。
#[must_use]
pub fn to_f32(c: [u8; 4]) -> [f32; 4] {
    [
        srgb_to_linear(f32::from(c[0]) / 255.0),
        srgb_to_linear(f32::from(c[1]) / 255.0),
        srgb_to_linear(f32::from(c[2]) / 255.0),
        f32::from(c[3]) / 255.0,
    ]
}

/// 单个通道的 sRGB → 线性。
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn mm(p: Point) -> f32 {
    p.x.raw() as f32 / 1_000_000.0
}

fn mm_y(p: Point) -> f32 {
    p.y.raw() as f32 / 1_000_000.0
}

fn lyon_path(points: &[Point], closed: bool) -> Option<Path> {
    let first = points.first()?;
    let mut builder = Path::builder();
    builder.begin(point(mm(*first), mm_y(*first)));
    for p in &points[1..] {
        builder.line_to(point(mm(*p), mm_y(*p)));
    }
    builder.end(closed);
    Some(builder.build())
}

fn note(bounds: &mut Option<([f32; 2], [f32; 2])>, p: Point) {
    let v = [mm(p), mm_y(p)];
    *bounds = Some(match *bounds {
        None => (v, v),
        Some((min, max)) => (
            [min[0].min(v[0]), min[1].min(v[1])],
            [max[0].max(v[0]), max[1].max(v[1])],
        ),
    });
}

fn fill_path(
    mesh: &mut Mesh,
    tess: &mut FillTessellator,
    points: &[Point],
    closed: bool,
    color: [f32; 4],
) {
    // 先记包围盒：即使三角化失败（自交多边形等），内容也确实存在，
    // 取景不能因此把这块裁掉
    for p in points {
        note(&mut mesh.bounds, *p);
    }
    let Some(path) = lyon_path(points, closed) else {
        return;
    };

    let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    let mut geometry: VertexBuffers<Vertex, u32> = VertexBuffers::new();
    if tess
        .tessellate_path(
            &path,
            &FillOptions::even_odd(),
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex<'_>| Vertex {
                pos: v.position().to_array(),
                color,
                net_slot: 0,
            }),
        )
        .is_err()
    {
        return;
    }
    mesh.vertices.extend_from_slice(&geometry.vertices);
    mesh.indices
        .extend(geometry.indices.iter().map(|i| i + base));
}

fn stroke_path(
    mesh: &mut Mesh,
    tess: &mut StrokeTessellator,
    points: &[Point],
    closed: bool,
    width: pcb_ir::Nm,
    color: [f32; 4],
) {
    for p in points {
        note(&mut mesh.bounds, *p);
    }
    let Some(path) = lyon_path(points, closed) else {
        return;
    };

    let base = u32::try_from(mesh.vertices.len()).unwrap_or(u32::MAX);
    #[allow(clippy::cast_precision_loss)]
    let options = StrokeOptions::default()
        .with_line_width(width.raw() as f32 / 1_000_000.0)
        .with_line_cap(LineCap::Round)
        .with_line_join(LineJoin::Round);

    let mut geometry: VertexBuffers<Vertex, u32> = VertexBuffers::new();
    if tess
        .tessellate_path(
            &path,
            &options,
            &mut BuffersBuilder::new(&mut geometry, |v: StrokeVertex<'_, '_>| Vertex {
                pos: v.position().to_array(),
                color,
                net_slot: 0,
            }),
        )
        .is_err()
    {
        return;
    }
    mesh.vertices.extend_from_slice(&geometry.vertices);
    mesh.indices
        .extend(geometry.indices.iter().map(|i| i + base));
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcb_ir::{Layer, LayerId, LayerKind};

    fn doc() -> Document {
        Document {
            layers: vec![Layer {
                id: LayerId(0),
                name: "F.Cu".into(),
                kind: LayerKind::Copper,
            }],
            ..Document::default()
        }
    }

    #[test]
    fn polygon_becomes_triangles() {
        let list = DrawList {
            layers: vec![pcb_render::LayerDraw {
                layer: LayerId(0),
                bounds: pcb_ir::Rect::default(),
                items: vec![Item::Polygon {
                    points: vec![
                        Point::new(0, 0),
                        Point::new(1_000_000, 0),
                        Point::new(1_000_000, 1_000_000),
                        Point::new(0, 1_000_000),
                    ],
                }],
            }],
            ..DrawList::default()
        };
        let scene = tessellate(
            &list,
            &doc(),
            &Theme::default(),
            &pcb_render::build::DrawingOwners::default(),
        );
        assert_eq!(scene.layers.len(), 1);
        let mesh = &scene.layers[0].mesh;
        assert!(
            mesh.triangle_count() >= 2,
            "三角形数 {}",
            mesh.triangle_count()
        );
        assert!(mesh.vertex_count() >= 4);
        let (min, max) = mesh.bounds.expect("有包围盒");
        assert!((min[0]).abs() < 1e-5 && (min[1]).abs() < 1e-5);
        assert!((max[0] - 1.0).abs() < 1e-5 && (max[1] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn copper_islands_keep_their_linked_holes_after_tessellation() {
        fn area_matches(points: Vec<Point>) {
            let twice_area_nm2 = points
                .iter()
                .zip(points.iter().cycle().skip(1))
                .map(|(a, b)| {
                    i128::from(a.x.raw()) * i128::from(b.y.raw())
                        - i128::from(b.x.raw()) * i128::from(a.y.raw())
                })
                .sum::<i128>()
                .abs();
            let expected_mm2 = twice_area_nm2 as f64 / 2e12;
            let mesh = tessellate_items(&[Item::Zone { points }], [100, 10, 10, 255]);
            let mut area = 0.0;
            for tri in mesh.indices.chunks_exact(3) {
                let [a, b, c] =
                    [tri[0], tri[1], tri[2]].map(|i| mesh.vertices[i as usize].pos.map(f64::from));
                area += ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs() / 2.0;
            }
            assert!(
                (area - expected_mm2).abs() < expected_mm2 * 1e-4,
                "{area} vs {expected_mm2} mm²"
            );
        }
        let ring = [
            (0, 0),
            (8, 0),
            (8, 8),
            (0, 8),
            (0, 0),
            (2, 2),
            (2, 6),
            (6, 6),
            (6, 2),
            (2, 2),
        ];
        area_matches(
            ring.iter()
                .map(|&(x, y)| Point::new(x * 1_000_000, y * 1_000_000))
                .collect(),
        );
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../corpus/boards/StickHub.kicad_pcb");
        if path.exists() {
            for fill in pcb_io::read_kicad_pcb(&path).unwrap().zone_fills {
                area_matches(fill.points);
            }
        }
    }

    #[test]
    fn skip_layers_without_color() {
        let mut d = doc();
        d.layers[0].kind = LayerKind::Other;
        d.layers[0].name = "Cmts.User".into();
        let list = DrawList {
            layers: vec![pcb_render::LayerDraw {
                layer: LayerId(0),
                bounds: pcb_ir::Rect::default(),
                items: vec![Item::Polygon {
                    points: vec![Point::new(0, 0), Point::new(1, 0), Point::new(0, 1)],
                }],
            }],
            ..DrawList::default()
        };
        let scene = tessellate(
            &list,
            &d,
            &Theme::default(),
            &pcb_render::build::DrawingOwners::default(),
        );
        assert!(scene.layers.is_empty());
    }
}
