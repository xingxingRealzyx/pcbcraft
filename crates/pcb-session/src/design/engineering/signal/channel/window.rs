//! Finite, oriented windows in board coordinates. The bounding box is a
//! broad-phase filter only (a long diagonal has a very large empty AABB).
use super::{P, Point, Span, dot, pos, sub};

#[derive(Debug)]
pub(super) struct Window {
    origin: P,
    axes: [P; 2],
    size: P,
}
impl Window {
    pub fn new(origin: P, axes: [P; 2], size: P) -> Self {
        Self { origin, axes, size }
    }
    pub fn bounds(&self) -> [Point; 2] {
        let axis = |i: usize, op: fn(f64, f64) -> f64| {
            self.origin[i]
                + op(0., self.axes[0][i] * self.size[0])
                + op(0., self.axes[1][i] * self.size[1])
        };
        [
            [0, 1].map(|i| axis(i, f64::min).floor() as i64),
            [0, 1].map(|i| axis(i, f64::max).ceil() as i64),
        ]
    }

    // Return the exact centreline span inside the window or the closest
    // point if only the segment's rounded copper or clearance can reach it.
    pub fn closest(&self, start: Point, end: Point) -> (f64, Span) {
        let local = |q| self.axes.map(|axis| dot(sub(pos(q), self.origin), axis));
        let p = local(start);
        let q = local(end);
        let d = sub(q, p);
        if let Some(span) = self.clip(p, d) {
            return (0., span);
        }
        let distance = |v: P| {
            let delta = [0, 1].map(|i| v[i] - v[i].clamp(0., self.size[i]));
            dot(delta, delta)
        };
        let mut best = distance(p);
        let mut nearest = 0.;
        if start != end {
            let last = distance(q);
            if last < best {
                best = last;
                nearest = 1.;
            }
            let len2 = dot(d, d);
            for corner in [[0., 0.], [self.size[0], 0.], [0., self.size[1]], self.size] {
                let offset = sub(corner, p);
                let u = dot(offset, d) / len2;
                if u > 0. && u < 1. {
                    let delta = [0, 1].map(|i| offset[i] - u * d[i]);
                    let r2 = dot(delta, delta);
                    if r2 < best {
                        best = r2;
                        nearest = u;
                    }
                }
            }
        }
        (best, (nearest, nearest))
    }
    fn clip(&self, p: P, d: P) -> Option<Span> {
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for i in 0..2 {
            if d[i].abs() < 1e-7 {
                if !(0. ..=self.size[i]).contains(&p[i]) {
                    return None;
                }
                continue;
            }
            let first = -p[i] / d[i];
            let last = (self.size[i] - p[i]) / d[i];
            lo = lo.max(first.min(last));
            hi = hi.min(first.max(last));
            if hi < lo {
                return None;
            }
        }
        Some((lo, hi))
    }
}
