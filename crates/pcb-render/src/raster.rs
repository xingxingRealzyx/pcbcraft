//! `tiny-skia` 光栅后端。
//!
//! 离屏渲染的意义（AGENT.md R2）：CI 里没有 GPU，无头进程也没有窗口，
//! 但「agent 看到的」必须等于「人看到的」。所以指令列表只有一份，
//! 这个后端只负责把纳米坐标映射到像素。
//!
//! 为什么视口不放进指令列表：同一份指令要能被任意缩放、任意区域复用，
//! 相机是后端的参数，不是几何的属性。

use pcb_ir::{Document, LayerKind, Point, Rect};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};

use crate::{DrawList, Item};

/// 板面 → 像素。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    /// 视口左上角对应的板面坐标（纳米）。
    pub origin: Point,
    /// 每像素多少纳米。
    pub nm_per_px: f64,
    /// 输出尺寸。
    pub size: (u32, u32),
}

impl View {
    /// 让 `bounds` 装进 `max_px` 见方的画布（含留白），输出尺寸按板子的长宽比推出。
    ///
    /// 固定输出宽度会让竖版板子只占画布中间一条，四周全是空白；
    /// 长边定尺、短边按比例，图和板子才是同一个形状。
    #[must_use]
    pub fn fit(bounds: Rect, max_px: u32, padding_px: u32) -> Self {
        let (bw, bh) = bounds.size();
        let usable = f64::from(max_px.saturating_sub(2 * padding_px).max(1));
        let longest = f64::from(i32::try_from(bw.raw().max(bh.raw())).unwrap_or(i32::MAX));
        let nm_per_px = (longest / usable).max(1.0);

        let px_of = |nm: i64| {
            let px = f64::from(i32::try_from(nm).unwrap_or(i32::MAX)) / nm_per_px
                + f64::from(2 * padding_px);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let px = px.ceil().max(1.0) as u32;
            px
        };
        let size = (px_of(bw.raw()), px_of(bh.raw()));

        // 居中：把包围盒中心对到画布中心
        let center = Point::new(
            (bounds.min.x.raw() + bounds.max.x.raw()) / 2,
            (bounds.min.y.raw() + bounds.max.y.raw()) / 2,
        );
        let half_w = (f64::from(size.0) / 2.0 * nm_per_px) as i64;
        let half_h = (f64::from(size.1) / 2.0 * nm_per_px) as i64;
        Self {
            origin: Point::new(center.x.raw() - half_w, center.y.raw() - half_h),
            nm_per_px,
            size,
        }
    }

    /// 板面坐标 → 像素坐标。
    #[must_use]
    pub fn to_px(&self, p: Point) -> (f32, f32) {
        #[allow(clippy::cast_possible_truncation)]
        let x = ((p.x.raw() - self.origin.x.raw()) as f64 / self.nm_per_px) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let y = ((p.y.raw() - self.origin.y.raw()) as f64 / self.nm_per_px) as f32;
        (x, y)
    }
}

/// 配色。键是层，值是颜色；返回 `None` 表示这层不画。
#[derive(Clone, Debug)]
pub struct Theme {
    /// 背景色。
    pub background: [u8; 4],
    /// 丝印颜色。
    pub silkscreen: [u8; 4],
    /// 板框颜色。
    pub edge: [u8; 4],
    /// 铜层调色板，按叠层顺序轮流取。
    pub copper: Vec<[u8; 4]>,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            background: [16, 16, 16, 255],
            silkscreen: [235, 235, 235, 255],
            edge: [230, 200, 60, 255],
            copper: vec![
                [200, 60, 60, 255],   // F.Cu
                [80, 130, 200, 255],  // B.Cu
                [120, 200, 120, 255], // 内层
                [200, 200, 110, 255],
            ],
        }
    }
}

/// Initial top-side artwork. The complete layer stack remains available for inspection.
#[must_use]
pub fn front_layer(doc: &Document, layer: pcb_ir::LayerId) -> bool {
    doc.layers
        .iter()
        .any(|l| l.id == layer && matches!(l.name.as_str(), "F.Cu" | "F.SilkS" | "Edge.Cuts"))
}

/// 某一层的颜色。
///
/// 铜层按它在叠层里的位置取调色板：第一层（F.Cu）红、最后一层（B.Cu）蓝，
/// 中间的内层轮流取剩下的颜色。
impl Theme {
    #[must_use]
    pub fn color(&self, doc: &Document, layer: pcb_ir::LayerId) -> Option<[u8; 4]> {
        let l = doc.layers.iter().find(|l| l.id == layer)?;
        if l.name == "Edge.Cuts" {
            return Some(self.edge);
        }
        match l.kind {
            LayerKind::Copper => {
                let copper: Vec<&pcb_ir::Layer> = doc
                    .layers
                    .iter()
                    .filter(|x| x.kind == LayerKind::Copper)
                    .collect();
                let idx = copper.iter().position(|x| x.id == layer)?;
                if idx == 0 {
                    Some(self.copper[0])
                } else if idx + 1 == copper.len() {
                    Some(self.copper[1])
                } else {
                    Some(self.copper[2 + (idx - 1) % (self.copper.len() - 2).max(1)])
                }
            }
            LayerKind::Silkscreen => Some(self.silkscreen),
            // 阻焊/助焊/装配/丝印外的层暂时不画：先保证「能看清布线」
            _ => None,
        }
    }
}

/// 渲染成像素图。
///
/// # Panics
/// 连 1×1 的画布都分配不到时 panic —— 那说明进程已经耗尽内存，
/// 继续返回空图只会让调用方拿到一张没有内容的图。
#[must_use]
pub fn render(list: &DrawList, doc: &Document, view: &View, theme: &Theme) -> Pixmap {
    let mut pixmap = Pixmap::new(view.size.0.max(1), view.size.1.max(1))
        .unwrap_or_else(|| Pixmap::new(1, 1).expect("1x1 必定可分配"));
    pixmap.fill(tiny_skia::Color::from_rgba8(
        theme.background[0],
        theme.background[1],
        theme.background[2],
        theme.background[3],
    ));

    for layer in &list.layers {
        let Some(color) = theme.color(doc, layer.layer) else {
            continue;
        };
        for item in &layer.items {
            draw_item(&mut pixmap, color, view, item);
        }
    }

    // 孔最后挖：它挖穿整个叠层，不属于任何一层
    let mut hole = Paint::default();
    hole.set_color_rgba8(
        theme.background[0],
        theme.background[1],
        theme.background[2],
        theme.background[3],
    );
    for d in &list.drills {
        if let Some(path) = path_of(&d.outline(), view, true) {
            pixmap.fill_path(&path, &hole, FillRule::Winding, Transform::identity(), None);
        }
    }

    pixmap
}

/// 画一个图元。
fn draw_item(pixmap: &mut Pixmap, color: [u8; 4], view: &View, item: &Item) {
    let mut paint = Paint::default();
    paint.set_color_rgba8(color[0], color[1], color[2], color[3]);
    paint.anti_alias = true;

    match item {
        Item::Zone { points } => {
            if let Some(path) = path_of(points, view, true) {
                let mut zpaint = Paint::default();
                zpaint.set_color_rgba8(color[0], color[1], color[2], 90);
                zpaint.anti_alias = true;
                pixmap.fill_path(
                    &path,
                    &zpaint,
                    FillRule::EvenOdd,
                    Transform::identity(),
                    None,
                );
            }
        }
        Item::Polygon { points } => {
            if let Some(path) = path_of(points, view, true) {
                pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::EvenOdd,
                    Transform::identity(),
                    None,
                );
            }
        }
        Item::Quad { corners } => {
            if let Some(path) = path_of(corners, view, true) {
                pixmap.fill_path(
                    &path,
                    &paint,
                    FillRule::EvenOdd,
                    Transform::identity(),
                    None,
                );
            }
        }
        Item::Polyline {
            points,
            width,
            closed,
        } => {
            if let Some(path) = path_of(points, view, *closed) {
                pixmap.stroke_path(
                    &path,
                    &paint,
                    &stroke_of((width.raw() as f64 / view.nm_per_px).max(1.0)),
                    Transform::identity(),
                    None,
                );
            }
        }
        Item::Text { text, layout } => {
            let stroke = stroke_of(layout.thickness.raw() as f64 / view.nm_per_px);
            for poly in layout.strokes(text) {
                if let Some(path) = path_of(&poly, view, false) {
                    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
                }
            }
        }
    }
}

/// 笔画用的描边：圆头圆角，否则线段拐角会裂开（KiCad 的线段是圆头的）。
fn stroke_of(width_px: f64) -> Stroke {
    #[allow(clippy::cast_possible_truncation)]
    let width = width_px as f32;
    Stroke {
        width,
        line_cap: tiny_skia::LineCap::Round,
        line_join: tiny_skia::LineJoin::Round,
        ..Stroke::default()
    }
}

fn path_of(points: &[Point], view: &View, closed: bool) -> Option<tiny_skia::Path> {
    if points.len() < 2 {
        return None;
    }
    let mut pb = PathBuilder::new();
    let mut first = true;
    for p in points {
        let (x, y) = view.to_px(*p);
        if first {
            pb.move_to(x, y);
            first = false;
        } else {
            pb.line_to(x, y);
        }
    }
    if closed {
        pb.close();
    }
    pb.finish()
}

/// 渲染并编码成 PNG。
///
/// # Errors
/// PNG 编码失败时返回错误（通常只可能是分配失败）。
pub fn png(list: &DrawList, doc: &Document, view: &View, theme: &Theme) -> Result<Vec<u8>, String> {
    render(list, doc, view, theme)
        .encode_png()
        .map_err(|e| format!("PNG 编码失败: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LayerDraw;

    #[test]
    fn view_fits_bounds_with_padding() {
        let b = Rect {
            min: Point::new(0, 0),
            max: Point::new(10_000_000, 5_000_000),
        };
        let v = View::fit(b, 1000, 20);
        // 10mm 装进 960px → 约 10.4µm/px
        assert!((v.nm_per_px - 10_416.7).abs() < 1.0, "{}", v.nm_per_px);
        // 长边 1000，短边按 1:2 推出
        assert_eq!(v.size, (1000, 520));
        // 板中心落在画布中心
        let (cx, cy) = v.to_px(Point::new(5_000_000, 2_500_000));
        assert!((cx - 500.0).abs() < 1.0 && (cy - 260.0).abs() < 2.0);
    }

    /// 两段垂直走线的拐角必须是实的。
    ///
    /// 平头端（butt cap）会在拐角外侧留一个楔形缺口，看图就是「走线裂开了」。
    /// 这条测试取拐角外斜 45° 的一个点：圆头描边覆盖得到，平头覆盖不到。
    #[test]
    fn trace_corner_is_solid() {
        let doc = Document {
            layers: vec![pcb_ir::Layer {
                id: pcb_ir::LayerId(0),
                name: "F.Cu".into(),
                kind: LayerKind::Copper,
            }],
            ..Document::default()
        };
        let width = pcb_ir::Nm(1_000_000);
        let list = DrawList {
            layers: vec![LayerDraw {
                layer: pcb_ir::LayerId(0),
                bounds: pcb_ir::Rect::default(),
                items: vec![
                    Item::Polyline {
                        points: vec![Point::new(0, 0), Point::new(10_000_000, 0)],
                        width,
                        closed: false,
                    },
                    Item::Polyline {
                        points: vec![
                            Point::new(10_000_000, 0),
                            Point::new(10_000_000, 10_000_000),
                        ],
                        width,
                        closed: false,
                    },
                ],
            }],
            ..DrawList::default()
        };
        // 10 µm/px，左上角对齐 (9.0, -1.0) mm
        let view = View {
            origin: Point::new(9_000_000, -1_000_000),
            nm_per_px: 10_000.0,
            size: (200, 200),
        };
        let pix = render(&list, &doc, &view, &Theme::default());

        // (10.3, -0.3) mm：拐角外斜，只有圆头能盖住
        let corner = pix.pixel(130, 70).expect("在画布内");
        assert!(
            corner.red() > 100,
            "拐角是空的（r={}）—— 端头没做成圆的",
            corner.red()
        );

        // (10.7, -0.7) mm：离得太远，应当还是背景
        let outside = pix.pixel(170, 30).expect("在画布内");
        assert_eq!(outside.red(), 16, "背景被误涂");
    }

    /// 位号必须真的画在锚点附近。
    #[test]
    fn text_lands_on_its_anchor() {
        let doc = Document {
            layers: vec![pcb_ir::Layer {
                id: pcb_ir::LayerId(0),
                name: "F.SilkS".into(),
                kind: LayerKind::Silkscreen,
            }],
            ..Document::default()
        };
        let list = DrawList {
            layers: vec![LayerDraw {
                layer: pcb_ir::LayerId(0),
                bounds: pcb_ir::Rect::default(),
                items: vec![Item::Text {
                    text: "R1".into(),
                    layout: crate::font::Layout {
                        at: Point::new(5_000_000, 5_000_000),
                        size: (pcb_ir::Nm(2_000_000), pcb_ir::Nm(2_000_000)),
                        thickness: pcb_ir::Nm(300_000),
                        rotation: pcb_ir::Angle::ZERO,
                        mirrored: false,
                        h_align: pcb_ir::HAlign::Center,
                        v_align: pcb_ir::VAlign::Center,
                    },
                }],
            }],
            ..DrawList::default()
        };
        let view = View {
            origin: Point::new(3_000_000, 3_000_000),
            nm_per_px: 10_000.0,
            size: (400, 400),
        };
        let pix = render(&list, &doc, &view, &Theme::default());

        // 锚点落在 (200,200) 像素。字形是笔画，"R1" 的正中恰好是两字之间的空隙，
        // 所以数一片区域里的笔画像素，而不是盯死一个点。
        let strokes = (150..250)
            .flat_map(|x| (150..250).map(move |y| (x, y)))
            .filter(|(x, y)| pix.pixel(*x, *y).is_some_and(|p| p.red() > 100))
            .count();
        assert!(strokes > 50, "锚点附近没有笔画（只有 {strokes} 个像素）");

        // 远处仍是背景
        let far = pix.pixel(5, 5).expect("在画布内");
        assert_eq!(far.red(), 16);
    }

    #[test]
    fn renders_background_and_foreground() {
        let doc = Document::default();
        let list = DrawList::default();
        let view = View {
            origin: Point::new(0, 0),
            nm_per_px: 1000.0,
            size: (8, 8),
        };
        let pix = render(&list, &doc, &view, &Theme::default());
        let p = pix.pixel(0, 0).expect("像素存在");
        assert_eq!((p.red(), p.green(), p.blue()), (16, 16, 16));
    }
}
