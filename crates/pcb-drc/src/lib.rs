//! 规则引擎。
//!
//! 违例必须能定位到图元与 nm 精度距离 —— 不许只说「有间距问题」。

use pcb_ir::{EntityId, Nm, Point};

/// 一条违反规则的记录。
#[derive(Debug, Clone)]
pub struct Violation {
    /// 触发的规则名。
    pub rule: String,
    /// 主要涉事图元。
    pub a: EntityId,
    /// 次要涉事图元（单图元违例时为 None）。
    pub b: Option<EntityId>,
    /// 违例位置，用于定位与高亮。
    pub at: Point,
    /// 实测距离。
    pub actual: Nm,
    /// 规则要求的最小值。
    pub required: Nm,
}
