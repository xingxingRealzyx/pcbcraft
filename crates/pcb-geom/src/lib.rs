//! 几何内核：鲁棒谓词、多边形布尔、三角化。
//!
//! 只操作 `pcb_ir` 的整数坐标，不引入浮点几何（FORMAT.md F4）。
//! 多边形布尔用 `clipper2`、三角化用 `lyon`，待 Stage 1 接入。

use pcb_ir::{Point, Rect};

/// 两点的曼哈顿距离，用 i128 避免中间计算溢出。
#[must_use]
pub fn manhattan(a: Point, b: Point) -> i128 {
    let dx = i128::from(a.x.raw() - b.x.raw());
    let dy = i128::from(a.y.raw() - b.y.raw());
    dx.abs() + dy.abs()
}

/// 线段长度平方。用于比较而避免开方与浮点。
#[must_use]
pub fn len_sq(a: Point, b: Point) -> i128 {
    let dx = i128::from(a.x.raw() - b.x.raw());
    let dy = i128::from(a.y.raw() - b.y.raw());
    dx * dx + dy * dy
}

/// 点是否落在矩形内（含边界）。
#[must_use]
pub fn contains(rect: Rect, p: Point) -> bool {
    p.x >= rect.min.x && p.x <= rect.max.x && p.y >= rect.min.y && p.y <= rect.max.y
}

#[cfg(test)]
mod tests {
    use super::*;
    use pcb_ir::Nm;

    fn pt(x: i64, y: i64) -> Point {
        Point { x: Nm(x), y: Nm(y) }
    }

    #[test]
    fn manhattan_is_symmetric() {
        let (a, b) = (pt(0, 0), pt(300, -400));
        assert_eq!(manhattan(a, b), manhattan(b, a));
        assert_eq!(manhattan(a, b), 700);
    }

    #[test]
    fn len_sq_matches_pythagoras() {
        assert_eq!(len_sq(pt(0, 0), pt(3000, 4000)), 25_000_000);
    }

    #[test]
    fn contains_includes_edges() {
        let r = Rect {
            min: pt(0, 0),
            max: pt(100, 100),
        };
        assert!(contains(r, pt(0, 0)));
        assert!(contains(r, pt(100, 100)));
        assert!(!contains(r, pt(101, 100)));
    }
}
