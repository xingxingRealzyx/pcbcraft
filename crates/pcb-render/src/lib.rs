//! 渲染指令列表 —— 与后端无关。
//!
//! 交互渲染用 wgpu，离屏渲染用 tiny-skia，**两者必须吃同一份指令**
//! （AGENT.md R2）。否则 agent 看到的会和人看到的不一致，而这类 bug 极难查。
//!
//! 关键设计：**指令里不带颜色**。颜色由各后端按层调色板施加。
//!
//! - [`build`]：`Document` → 指令列表（几何，板面纳米）
//! - [`raster`]：指令列表 → PNG（tiny-skia，纯 CPU）
//!
//! 文档里频繁出现 `KiCad` 这类产品名，会被 `doc_markdown` 判成标识符，故此关闭。
//!
//! 后一个是前两个判据之外的第三种视角：前两者只证明数据对不对，
//! 渲染证明「这块板看起来是不是一块板」。
//! 这样「同一份几何、两种渲染」是结构上保证的，而不是靠约定。

#![allow(clippy::doc_markdown)]

pub mod build;
pub mod font;
pub mod raster;

use pcb_ir::{Angle, LayerId, Nm, Point, Rect};

/// 一个图元。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// 实例化的四边形。走线、焊盘、过孔绝大多数都能归到这里。
    Quad {
        /// 四个角，顺序为逆时针。
        corners: [Point; 4],
    },
    /// 有宽度的折线，用于走线与丝印。
    ///
    /// 走线端头是**圆**的（KiCad 的线段就是带圆头的矩形），后端必须用圆头
    /// 圆角描边，否则两段线在拐角处会各留半个缺口，看起来像裂开。
    Polyline {
        /// 顶点序列。
        points: Vec<Point>,
        /// 线宽。
        width: Nm,
        /// 是否闭合。走线、圆弧、直线都是开放的；板框矩形、圆、多边形闭合。
        closed: bool,
    },
    /// 填充多边形，用于焊盘与异形铜。
    Polygon {
        /// 顶点序列。
        points: Vec<Point>,
    },
    /// A filled copper island on this layer, drawn beneath routes and pads.
    Zone {
        /// Boundary with linked holes, filled using the even-odd rule.
        points: Vec<Point>,
    },
    /// A stroke-font label in board coordinates.
    Text {
        /// Displayed label after footprint-field substitution.
        text: String,
        /// Placement, nominal size and stroke thickness.
        layout: font::Layout,
    },
}

/// 一个钻孔。
///
/// 孔不属于任何一层：它挖穿整个叠层，所以单独成列表，在所有层之后处理。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drill {
    /// 圆心。
    pub center: Point,
    /// 未旋转的钻孔宽、高。
    pub size: (Nm, Nm),
    /// 板面方向。
    pub rotation: Angle,
}

/// 一层的绘制内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerDraw {
    /// 层。
    pub layer: LayerId,
    /// 该层的图元，顺序即绘制顺序。
    pub items: Vec<Item>,
    /// 该层内容的包围盒。
    ///
    /// 单独存一份是为了「按可见层取景」：不可见的层（fab / courtyard 等
    /// 只有图形、没有实体）会把整板包围盒撑大，取景时就留出一圈黑边。
    pub bounds: Rect,
}

/// 覆盖层：选中、高亮、DRC 标记。与人机共享视图直接相关。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    /// 当前选中。
    Selection,
    /// 关联高亮（例如整条 net）。
    Highlight,
    /// DRC 错误。
    DrcError,
    /// DRC 警告。
    DrcWarning,
    /// agent 指定的注意点。
    Marker,
}

/// 一个覆盖标记。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Overlay {
    /// 矩形标记。
    Rect {
        /// 范围。
        rect: Rect,
        /// 语义。
        kind: OverlayKind,
    },
    /// 圆形标记。
    Circle {
        /// 圆心。
        center: Point,
        /// 半径。
        radius: Nm,
        /// 语义。
        kind: OverlayKind,
    },
}

/// 一次渲染的完整输入。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawList {
    /// 各层内容。
    pub layers: Vec<LayerDraw>,
    /// 钻孔，在全部层之后挖。
    pub drills: Vec<Drill>,
    /// 覆盖标记，最后绘制。
    pub overlays: Vec<Overlay>,
    /// 内容包围盒，用于视口自适应。
    pub bounds: Rect,
}

impl DrawList {
    /// 图元总数，用于性能基线与测试断言。
    #[must_use]
    pub fn item_count(&self) -> usize {
        self.layers.iter().map(|l| l.items.len()).sum()
    }

    /// 只统计被 `keep` 接受的层，取它们的包围盒。
    ///
    /// 取景应该用这个：不可见的层不该参与构图，否则画面四周会多出一圈空白。
    #[must_use]
    pub fn bounds_for(&self, keep: impl Fn(LayerId) -> bool) -> Rect {
        let mut out: Option<Rect> = None;
        for l in &self.layers {
            if !keep(l.layer) {
                continue;
            }
            out = Some(match out {
                None => l.bounds,
                Some(r) => Rect {
                    min: Point::new(
                        r.min.x.raw().min(l.bounds.min.x.raw()),
                        r.min.y.raw().min(l.bounds.min.y.raw()),
                    ),
                    max: Point::new(
                        r.max.x.raw().max(l.bounds.max.x.raw()),
                        r.max.y.raw().max(l.bounds.max.y.raw()),
                    ),
                },
            });
        }
        out.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_drawlist_has_no_items() {
        assert_eq!(DrawList::default().item_count(), 0);
    }

    #[test]
    fn item_count_sums_layers() {
        let q = Item::Quad {
            corners: [Point::new(0, 0); 4],
        };
        let list = DrawList {
            layers: vec![
                LayerDraw {
                    layer: LayerId(0),
                    items: vec![q.clone()],
                    bounds: Rect::default(),
                },
                LayerDraw {
                    layer: LayerId(1),
                    items: vec![q.clone(), q],
                    bounds: Rect::default(),
                },
            ],
            ..DrawList::default()
        };
        assert_eq!(list.item_count(), 3);
    }
}
