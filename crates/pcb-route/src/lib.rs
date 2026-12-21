//! Deterministic integer paths for the two supported interactive routing styles.
//! The session validates each alternative against the live board before committing.
use pcb_ir::Point;
pub mod walkaround;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Style {
    FortyFive,
    Orthogonal,
}

#[derive(Debug, Default)]
pub struct Router;
impl Router {
    /// Shortest paths in the requested style, in a reproducible order. Endpoints
    /// are exact even when their difference exceeds the signed 64-bit range.
    pub fn candidates(start: Point, end: Point, style: Style) -> Vec<Vec<Point>> {
        if start == end {
            return vec![];
        }
        let (ax, ay) = (i128::from(start.x.raw()), i128::from(start.y.raw()));
        let (bx, by) = (i128::from(end.x.raw()), i128::from(end.y.raw()));
        let (dx, dy) = (bx - ax, by - ay);
        let diagonal = dx.abs().min(dy.abs());
        let elbows = match style {
            Style::Orthogonal => [(bx, ay), (ax, by)],
            Style::FortyFive => [
                (ax + dx.signum() * diagonal, ay + dy.signum() * diagonal),
                (bx - dx.signum() * diagonal, by - dy.signum() * diagonal),
            ],
        };
        let mut paths = Vec::new();
        for (x, y) in elbows {
            // Elbows remain inside the rectangle spanned by the original i64 points.
            let bend = Point::new(x as i64, y as i64);
            let mut path = vec![start, bend, end];
            path.dedup();
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
        paths
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn candidates_keep_the_exact_terminal_coordinates_and_directions() {
        let a = Point::new(-10, 4);
        let b = Point::new(12, -3);
        assert_eq!(
            Router::candidates(a, b, Style::FortyFive),
            vec![vec![a, Point::new(-3, -3), b], vec![a, Point::new(5, 4), b]]
        );
        assert_eq!(
            Router::candidates(a, b, Style::Orthogonal),
            vec![
                vec![a, Point::new(12, 4), b],
                vec![a, Point::new(-10, -3), b]
            ]
        );
        assert!(Router::candidates(a, a, Style::FortyFive).is_empty());
        let lo = Point::new(i64::MIN, i64::MIN);
        let hi = Point::new(i64::MAX, i64::MAX);
        assert_eq!(
            Router::candidates(lo, hi, Style::FortyFive),
            vec![vec![lo, hi]]
        );
    }
}
