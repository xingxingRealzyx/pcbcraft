//! HUD：直接画在裁剪空间里的文字。
//!
//! 用同一套笔画字体，但坐标是 NDC（-1..1），由相机矩阵的「单位」版本原样透传。
//! 这样 HUD 不随缩放变化 —— 放大板子的时候不会跟着变成巨字。

use pcb_ir::{Angle, HAlign, Nm, Point, VAlign};
use pcb_render::Item;
use pcb_render::font;

use crate::tess::{Mesh, tessellate_items};

/// 1.0 NDC 对应多少「纳米」。借这个比例复用按纳米写的字体。
const UNIT: f32 = 1_000_000.0;

/// 字高（像素）。
const TEXT_PX: f32 = 15.0;
/// 行距（像素）。
const LINE_PX: f32 = 21.0;
/// 笔画粗细（像素）。
const STROKE_PX: f32 = 1.7;

/// 一行 HUD。
pub struct Line {
    /// 内容。
    pub text: String,
    /// 是否用强调色。
    pub highlight: bool,
}

impl Line {
    /// 普通行。
    #[must_use]
    pub fn plain(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            highlight: false,
        }
    }

    /// 强调行。
    #[must_use]
    pub fn strong(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            highlight: true,
        }
    }
}

/// 生成 HUD 网格（坐标已是 NDC）。
#[must_use]
pub fn build(lines: &[Line], size_px: (u32, u32)) -> Mesh {
    let h = size_px.1.max(1) as f32;
    // 像素 → NDC → 字体单位
    let text = (TEXT_PX * 2.0 / h * UNIT) as i64;
    let step = (LINE_PX * 2.0 / h * UNIT) as i64;
    let stroke = Nm((STROKE_PX * 2.0 / h * UNIT) as i64);
    let left = (-0.985 * UNIT) as i64;

    let mut mesh = Mesh::default();
    // 字体是 y 向下（NDC 是 y 向上），所以每条线要绕自己的锚点翻一次：
    //   y_ndc = 2*anchor - y_font
    let mut anchor = (0.93 * UNIT) as i64;
    for line in lines {
        let at = Point::new(left, anchor);
        let items: Vec<Item> = font::polylines(
            &line.text,
            at,
            Nm(text),
            Angle::ZERO,
            false,
            HAlign::Left,
            VAlign::Top,
        )
        .into_iter()
        .map(|points| Item::Polyline {
            points: points
                .into_iter()
                .map(|p| Point::new(p.x.raw(), 2 * anchor - p.y.raw()))
                .collect(),
            width: stroke,
            closed: false,
        })
        .collect();

        let color = if line.highlight {
            [255, 205, 60, 255]
        } else {
            [215, 215, 215, 255]
        };
        let part = tessellate_items(&items, color);
        let base = u32::try_from(mesh.vertices.len()).unwrap_or(0);
        mesh.vertices.extend_from_slice(&part.vertices);
        mesh.indices.extend(part.indices.iter().map(|i| i + base));

        anchor -= step;
    }
    mesh
}
