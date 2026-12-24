//! Paths shared by hit testing and both exporters. Coordinates remain in the
//! editor's Y-up nanometres until the very last projection to image space.
use super::{Result, items, kind, symbols};
use pcb_ir::{Point, TrackKind};
use serde_json::Value;

pub(super) type Pt = [f64; 2];

#[derive(Clone, Copy)]
pub(super) struct Bounds(pub [f64; 4]);

impl Bounds {
    pub fn from_nm(nm: [i64; 4]) -> Result<Self> {
        let r = nm.map(|x| x as f64);
        if r[0] >= r[2] || r[1] >= r[3] {
            return Err("bounds_nm requires [xmin,ymin,xmax,ymax] with positive area".into());
        }
        Ok(Self(r))
    }

    pub fn nm(self) -> [i64; 4] {
        let [left, bottom, right, top] = self.0;
        [
            left.floor() as i64,
            bottom.floor() as i64,
            right.ceil() as i64,
            top.ceil() as i64,
        ]
    }

    pub fn corners(self) -> [Pt; 4] {
        let [left, bottom, right, top] = self.0;
        [[left, bottom], [left, top], [right, top], [right, bottom]]
    }

    pub fn union(self, other: Self) -> Self {
        let [left, bottom, right, top] = self.0;
        let [x, y, u, v] = other.0;
        Self([left.min(x), bottom.min(y), right.max(u), top.max(v)])
    }

    pub fn of(shapes: &[Shape]) -> Option<Self> {
        shapes.iter().filter_map(Shape::bounds).reduce(Self::union)
    }

    pub fn overlaps(self, other: Self) -> bool {
        let [left, bottom, right, top] = self.0;
        let [x, y, u, v] = other.0;
        left <= u && right >= x && bottom <= v && top >= y
    }

    pub fn contains(self, other: Self) -> bool {
        let [left, bottom, right, top] = self.0;
        let [x, y, u, v] = other.0;
        left <= x && right >= u && bottom <= y && top >= v
    }

    pub fn distance(self, [x, y]: Pt) -> f64 {
        let [left, bottom, right, top] = self.0;
        (left - x)
            .max(x - right)
            .max(0.)
            .hypot((bottom - y).max(y - top).max(0.))
    }

    // Segment endpoints may both lie outside a small selection rectangle.
    fn crosses(self, [x, y]: Pt, [u, v]: Pt) -> bool {
        let [left, bottom, right, top] = self.0;
        let (mut start, mut end) = (0_f64, 1_f64);
        for (origin, delta, lo, hi) in [(x, u - x, left, right), (y, v - y, bottom, top)] {
            if delta == 0. {
                if origin < lo || origin > hi {
                    return false;
                }
            } else {
                let first = (lo - origin) / delta;
                let last = (hi - origin) / delta;
                start = start.max(first.min(last));
                end = end.min(first.max(last));
            }
        }
        start <= end
    }
}

fn segment_distance([x, y]: Pt, [ax, ay]: Pt, [bx, by]: Pt) -> f64 {
    let (dx, dy) = (bx - ax, by - ay);
    let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(f64::MIN_POSITIVE))
        .clamp(0., 1.);
    (x - ax - t * dx).hypot(y - ay - t * dy)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Main,
    Label,
    Hole,
    Body,
    Zone,
}

pub(super) struct Shape {
    pub points: Vec<Pt>,
    pub radius: f64,
    pub closed: bool,
    pub filled: bool,
    pub role: Role,
}

impl Shape {
    pub fn path(points: impl Into<Vec<Pt>>, width: f64, closed: bool, filled: bool) -> Self {
        Self {
            points: points.into(),
            radius: width.max(0.) / 2.,
            closed,
            filled,
            role: Role::Main,
        }
    }

    pub fn line(start: Pt, end: Pt, width: f64) -> Self {
        if (start[0] - end[0]).hypot(start[1] - end[1]) < f64::EPSILON {
            Self::dot(start, width)
        } else {
            Self::path([start, end], width, false, false)
        }
    }

    pub fn dot(at: Pt, diameter: f64) -> Self {
        Self::path([at], diameter, false, false)
    }

    pub fn role(mut self, kind: Role) -> Self {
        self.role = kind;
        self
    }

    pub fn bounds(&self) -> Option<Bounds> {
        let d = self.radius;
        self.points
            .iter()
            .map(|&[x, y]| Bounds([x - d, y - d, x + d, y + d]))
            .reduce(Bounds::union)
    }

    fn segments(&self) -> impl Iterator<Item = (Pt, Pt)> + '_ {
        self.points
            .iter()
            .copied()
            .zip(self.points.iter().copied().cycle().skip(1))
            .take(self.points.len().saturating_sub(usize::from(!self.closed)))
    }

    pub fn distance(&self, point: Pt) -> f64 {
        let [x, y] = point;
        let mut distance = f64::INFINITY;
        let mut inside = false;
        if let [[u, v]] = self.points.as_slice() {
            distance = (u - x).hypot(v - y);
        }
        for (a, b) in self.segments() {
            distance = distance.min(segment_distance(point, a, b));
            if self.filled
                && (a[1] > y) != (b[1] > y)
                && x < a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1])
            {
                inside = !inside;
            }
        }
        if inside {
            0.
        } else {
            (distance - self.radius).max(0.)
        }
    }

    pub fn intersects(&self, r: Bounds) -> bool {
        self.points.iter().any(|p| r.distance(*p) <= self.radius)
            || self.segments().any(|(a, b)| r.crosses(a, b))
            || r.corners().iter().any(|p| self.distance(*p) <= 0.)
    }
}

pub(super) fn number(o: &Value, key: &str, default: f64) -> f64 {
    o[key].as_f64().unwrap_or(default)
}

pub(super) fn at(o: &Value) -> Pt {
    [number(o, "x", 0.), number(o, "y", 0.)]
}

pub(super) fn end(o: &Value) -> Pt {
    [number(o, "x2", 0.), number(o, "y2", 0.)]
}

pub(super) fn vertices(points: &Value) -> Result<Vec<Pt>> {
    items(points)
        .iter()
        .map(|v| {
            let error = "invalid path vertex";
            Ok([v[0].as_f64().ok_or(error)?, v[1].as_f64().ok_or(error)?])
        })
        .collect()
}

pub(super) struct Pose {
    pos: Pt,
    sin: f64,
    cos: f64,
}

impl Pose {
    pub fn new(o: &Value) -> Self {
        let angle = number(o, "rotation", 0.).rem_euclid(360.);
        let (sin, cos) = match angle as i32 {
            n if (angle - f64::from(n)).abs() < f64::EPSILON && n % 90 == 0 => {
                [(0., 1.), (1., 0.), (0., -1.), (-1., 0.)][n as usize / 90 % 4]
            }
            _ => angle.to_radians().sin_cos(),
        };
        Self {
            pos: at(o),
            sin,
            cos,
        }
    }

    pub fn shifted(&self, offset: Pt) -> Self {
        Self {
            pos: self.place(offset),
            ..*self
        }
    }

    pub fn place(&self, [x, y]: Pt) -> Pt {
        [
            self.pos[0] + x * self.cos - y * self.sin,
            self.pos[1] + x * self.sin + y * self.cos,
        ]
    }

    // A rounded land is the Minkowski sum of its rectangular core and a disk.
    // This gives the same hit distance as the clearance engine, including ovals.
    pub fn land(&self, w: f64, h: f64, diameter: f64) -> Shape {
        let x = (w - diameter) / 2.;
        let y = (h - diameter) / 2.;
        if x == 0. || y == 0. {
            Shape::line(self.place([-x, -y]), self.place([x, y]), diameter)
        } else {
            Shape::path(
                Bounds([-x, -y, x, y]).corners().map(|p| self.place(p)),
                diameter,
                true,
                true,
            )
        }
    }
}

fn route(o: &Value) -> Result<Shape> {
    let width = number(
        o,
        "width",
        if kind(o) == "track" {
            250_000.
        } else {
            160_000.
        },
    );
    if !items(&o["pts"]).is_empty() {
        return Ok(Shape::path(vertices(&o["pts"])?, width, false, false));
    }
    if o.get("mid_x").is_some() && o.get("mid_y").is_some() {
        let p = |x: &str, y: &str| -> Result<Point> {
            let nm = |k: &str| {
                o[k].as_i64()
                    .filter(|v| v.unsigned_abs() <= 10_000_000_000)
                    .ok_or("invalid arc coordinates")
            };
            Ok(Point::new(nm(x)?, nm(y)?))
        };
        let arc = TrackKind::Arc {
            start: p("x", "y")?,
            mid: p("mid_x", "mid_y")?,
            end: p("x2", "y2")?,
        };
        let path = pcb_render::build::track_points(&arc)
            .iter()
            .map(|p| [p.x.raw() as f64, p.y.raw() as f64])
            .collect::<Vec<_>>();
        return Ok(Shape::path(path, width, false, false));
    }
    Ok(Shape::line(at(o), end(o), width))
}

fn area(o: &Value, pose: &Pose, w: f64, h: f64) -> Result<Vec<Shape>> {
    let mut shapes = Vec::new();
    let zone = kind(o) == "zone";
    if zone {
        for polygon in items(&o["filled_polygons"]) {
            shapes.push(Shape::path(vertices(polygon)?, 0., true, true).role(Role::Zone));
        }
    }
    let mut boundary = if items(&o["points"]).is_empty() {
        pose.land(w, h, 0.)
    } else {
        Shape::path(vertices(&o["points"])?, 0., true, true)
    };
    boundary.filled = kind(o) == "keepout" || (zone && !o["filled_polygons"].is_array());
    boundary.radius = number(o, "width", if zone { 0. } else { 100_000. }) / 2.;
    if boundary.filled {
        boundary.role = Role::Body;
    }
    shapes.push(boundary);
    Ok(shapes)
}

pub(super) fn object(o: &Value, board: bool, labels: bool) -> Result<Vec<Shape>> {
    let pose = Pose::new(o);
    let w = number(
        o,
        "w",
        if kind(o) == "pad" {
            1_800_000.
        } else {
            4_000_000.
        },
    );
    let h = number(
        o,
        "h",
        if kind(o) == "pad" {
            650_000.
        } else {
            3_000_000.
        },
    );
    let mut shapes = Vec::new();
    match kind(o) {
        "track" | "wire" | "bus" | "pin" | "silk" if o["x2"].is_number() || o["pts"].is_array() => {
            shapes.push(route(o)?);
            if labels && kind(o) == "pin" {
                symbols::pin_labels(&mut shapes, o, &Pose::new(&Value::Null));
            }
        }
        "zone" | "outline" | "keepout" | "silk" | "model3d" => return area(o, &pose, w, h),
        "pad" if !items(&o["contours"]).is_empty() => {
            for path in items(&o["contours"]) {
                shapes.push(Shape::path(vertices(path)?, 0., true, true));
            }
        }
        "pad" => {
            let ratio = match o["shape"].as_str() {
                Some("roundrect") => {
                    (number(o, "roundrect_rratio", 250_000.) / 500_000.).clamp(0., 1.)
                }
                Some("oval" | "oblong" | "round" | "circle") => 1.,
                _ => 0.,
            };
            shapes.push(pose.land(w, h, w.min(h) * ratio));
            if labels && number(o, "drill", 0.) <= 0. {
                symbols::pad_number(&mut shapes, o, &pose, w, h);
            }
        }
        "junction" | "via" => shapes.push(Shape::dot(
            at(o),
            number(o, "diameter", if board { 600_000. } else { 500_000. }),
        )),
        "footprint" if o["bounds_nm"].is_array() => {
            let r = serde_json::from_value(o["bounds_nm"].clone()).map_err(|e| e.to_string())?;
            shapes.push(Shape::path(Bounds(r).corners(), 0., true, true));
        }
        _ => symbols::draw(&mut shapes, o, &pose, board, labels),
    }
    let drill = number(o, "drill", 0.);
    if drill > 0. {
        let dx = number(o, "drill_x", drill);
        let dy = number(o, "drill_y", drill);
        shapes.push(pose.land(dx, dy, dx.min(dy)).role(Role::Hole));
    }
    Ok(shapes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_envelope_hit_and_render_use_the_same_mirrored_local_centre() {
        let part = serde_json::json!({"type":"footprint","x":10_000_000,"y":7_000_000,
            "w":10_000_000,"h":6_000_000,"body_size_nm":[4_000_000,2_000_000],
            "body_offset_nm":[2_000_000,1_000_000],"rotation":90,"layer":"B.Cu"});
        let shapes = object(&part, true, false).unwrap();
        assert_eq!(
            Bounds::of(&shapes).unwrap().nm(),
            [7_935_000, 2_935_000, 10_065_000, 7_065_000]
        );
    }
}
