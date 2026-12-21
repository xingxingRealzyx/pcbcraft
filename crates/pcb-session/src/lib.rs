//! 会话层：文档 + 视口 + 选区 + revision。
//!
//! **不依赖 Tauri**（AGENT.md R1）—— 否则 CLI、CI 与无头 agent 全部用不了。
//! CLI 可独立运行设计会话，也可连接桌面查询当前打开的文档。

#[cfg(not(target_arch = "wasm32"))]
mod db_library;
#[cfg(not(target_arch = "wasm32"))]
pub mod design;
#[cfg(not(target_arch = "wasm32"))]
mod kicad_design;
#[cfg(not(target_arch = "wasm32"))]
mod kicad_edit;
#[cfg(not(target_arch = "wasm32"))]
pub mod library;

use pcb_ir::{LayerId, Point};
use thiserror::Error;

/// 文档修订号。每次提交编辑递增。
///
/// 读操作返回它，写操作要求它，用于发现「读的同时别人在改」。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Revision(pub u64);

/// 当前视口。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Viewport {
    /// 视口中心（板面坐标）。
    pub center: Point,
    /// 缩放：每像素多少纳米。
    pub nm_per_px: i64,
    /// 输出尺寸（像素）。
    pub size_px: (u32, u32),
    /// 可见层。
    pub visible_layers: Vec<LayerId>,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            center: Point::default(),
            nm_per_px: 5000,
            size_px: (1024, 768),
            visible_layers: Vec::new(),
        }
    }
}

impl Viewport {
    /// 视口左上角对应的板面坐标。
    ///
    /// 这是 agent 把图像像素映射回板面坐标的基准（AGENT.md §4）。
    #[must_use]
    pub fn pixel_origin(&self) -> Point {
        let half_w = i64::from(self.size_px.0) * self.nm_per_px / 2;
        let half_h = i64::from(self.size_px.1) * self.nm_per_px / 2;
        Point::new(self.center.x.raw() - half_w, self.center.y.raw() + half_h)
    }
}

/// 读到的版本与预期不符。
#[derive(Debug, Error)]
#[error("revision 不匹配：预期 {expected:?}，实际 {actual:?}")]
pub struct StaleRevision {
    /// 调用方持有的版本。
    pub expected: Revision,
    /// 会话当前版本。
    pub actual: Revision,
}

/// 一次编辑会话。
#[derive(Debug, Default)]
pub struct Session {
    revision: Revision,
    viewport: Viewport,
}

impl Session {
    /// 当前版本。
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// 当前视口。
    #[must_use]
    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    /// 设置视口。视口变更不递增 revision —— 它不是文档修改。
    pub fn set_viewport(&mut self, viewport: Viewport) {
        self.viewport = viewport;
    }

    /// 校验调用方持有的版本是否仍是最新。
    ///
    /// # Errors
    /// 版本已过期时返回 [`StaleRevision`]。
    pub fn check(&self, expected: Revision) -> Result<(), StaleRevision> {
        if expected == self.revision {
            Ok(())
        } else {
            Err(StaleRevision {
                expected,
                actual: self.revision,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_origin_is_top_left() {
        let vp = Viewport {
            center: Point::new(0, 0),
            nm_per_px: 1000,
            size_px: (100, 50),
            ..Viewport::default()
        };
        let origin = vp.pixel_origin();
        assert_eq!(origin.x.raw(), -50_000);
        assert_eq!(origin.y.raw(), 25_000);
    }

    #[test]
    fn stale_revision_is_rejected() {
        let s = Session::default();
        assert!(s.check(Revision(0)).is_ok());
        assert!(s.check(Revision(7)).is_err());
    }
}
