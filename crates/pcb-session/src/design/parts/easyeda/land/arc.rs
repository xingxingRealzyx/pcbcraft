//! Absolute SVG endpoint arcs in the `EasyEDA` source frame (Y down).
use super::{Fallible, MM, Point};
use std::f64::consts::{FRAC_PI_2, TAU};

pub(super) struct Arc {
    pub radii: Point,
    pub rotation: f64,
    pub large: bool,
    pub sweep: bool,
    pub end: Point,
}

impl Arc {
    pub(super) fn append(
        self,
        start: Point,
        remaining: usize,
        mut push: impl FnMut(Point) -> Fallible<()>,
    ) -> Fallible<()> {
        // SVG 2 Appendix B.2.4–5. Map the half-chord to the unit circle.
        // Reject degenerate manufacturing geometry instead of omitting an edge.
        let [mut rx, mut ry] = self.radii;
        let [end_x, end_y] = self.end;
        let dx = (start[0] - end_x) / 2.;
        let dy = (start[1] - end_y) / 2.;
        if rx.min(ry) * MM < 1e-6 || (dx == 0. && dy == 0.) {
            return Err("EasyEDA 钢网圆弧需要正半径和不同的端点".into());
        }
        let (sin_axis, cos_axis) = self.rotation.to_radians().sin_cos();
        let u = (cos_axis * dx + sin_axis * dy) / rx;
        let v = (cos_axis * dy - sin_axis * dx) / ry;
        let norm = u.hypot(v);
        if norm == 0. {
            return Err("EasyEDA 钢网圆弧弦长过小".into());
        }
        // SVG scales both radii together when the chord cannot fit.
        rx *= norm.max(1.);
        ry *= norm.max(1.);
        let half = norm.min(1.);
        let offset = (1. - half * half).sqrt() * if self.large == self.sweep { -1. } else { 1. };
        let (ux, uy) = (u / norm, v / norm);
        let (cx, cy) = (offset * uy, -offset * ux);
        let theta = (half * uy - cy).atan2(half * ux - cx);
        let minor = 2. * half.asin();
        let span = if self.large { TAU - minor } else { minor };
        // The largest radius bounds the sagitta under the ellipse transform.
        // Keep chord error <= 100 nm before the final integer-nm rounding.
        let step = (4. * (0.0001 / (2. * MM * rx.max(ry))).sqrt().min(1.).asin()).min(FRAC_PI_2);
        let count = (span / step).ceil() as usize;
        if count == 0 || count > remaining {
            return Err("EasyEDA 钢网圆弧退化或顶点过多".into());
        }
        let delta = if self.sweep { span } else { -span } / count as f64;
        for j in 1..count {
            let (sin, cos) = (theta + j as f64 * delta).sin_cos();
            let (local_x, local_y) = ((cx + cos) * rx, (cy + sin) * ry);
            push([
                end_x + dx + cos_axis * local_x - sin_axis * local_y,
                end_y + dy + sin_axis * local_x + cos_axis * local_y,
            ])?;
        }
        // Do not accumulate trigonometric error at the next segment'sin_axis start.
        push(self.end)
    }
}
