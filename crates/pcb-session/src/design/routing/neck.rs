//! Local width adaptation for the direct candidates only. A subsequent detour
//! or shove still uses the full target width. Every copper primitive produced by
//! the taper is rechecked by the same clearance predicate as a regular trace.
use super::{
    Document, Plan, Point, Value, engineering, geometry, issue, json, layer_name, route_segments,
    strategy,
};
use engineering::width::{Policy, Region};
use pcb_route::Router;
type Coord = [i64; 2];

fn coord(p: Point) -> Coord {
    [p.x.raw(), p.y.raw()]
}
struct Span {
    a: Coord,
    b: Coord,
    length: f64,
}
impl Span {
    fn new(a: Coord, b: Coord) -> Self {
        let length = (a[0].abs_diff(b[0]) as f64).hypot(a[1].abs_diff(b[1]) as f64);
        Self { a, b, length }
    }
    fn at(&self, u: f64) -> Coord {
        std::array::from_fn(|i| {
            ((self.b[i] as f64 - self.a[i] as f64).mul_add(u.clamp(0., 1.), self.a[i] as f64))
                .round() as i64
        })
    }
}

struct Search<'a> {
    d: &'a Document,
    net: &'a str,
    layer: &'a str,
    policy: &'a Policy,
    preferred: i64,
    check: &'a dyn Fn(&[Value]) -> bool,
}

pub(super) struct Candidate {
    pub(super) segments: Vec<Value>,
    pub(super) necks: Vec<Value>,
}

impl Search<'_> {
    fn trace(&self, a: Coord, b: Coord, width: i64) -> Value {
        route_segments(
            &self.d.id,
            self.d.file.revision,
            &[Point::new(a[0], a[1]), Point::new(b[0], b[1])],
            self.net,
            self.layer,
            width,
        )
        .pop()
        .expect("one edge")
    }
    fn fits(&self, a: Coord, b: Coord) -> bool {
        (self.check)(&[self.trace(a, b, self.preferred)])
    }

    // Monotone prefix/suffix tests give the nearest safe endpoints of the
    // original width (including its round caps). Search at nanometre precision.
    fn reach(&self, span: &Span) -> f64 {
        if !self.fits(span.a, span.a) {
            return 0.;
        }
        let (mut left, mut right) = (0., 1.);
        for _ in 0..34 {
            let mid = f64::midpoint(left, right);
            if self.fits(span.a, span.at(mid)) {
                left = mid;
            } else {
                right = mid;
            }
        }
        left
    }

    fn candidate_widths(&self, zone: &Region) -> Vec<i64> {
        let min = zone.min_width_nm.max(engineering::layer_rule(
            &self.d.file.data["rules"],
            self.net,
            self.layer,
            "min_track_width",
        ));
        let mut widths: Vec<_> = self
            .policy
            .presets_nm
            .iter()
            .rev()
            .copied()
            .filter(|v| *v >= min && *v < self.preferred)
            .collect();
        if min < self.preferred && !widths.contains(&min) {
            widths.push(min);
        }
        widths
    }

    // Use up to four independently editable widths on each transition. The
    // steps, including their actual widths, survive plotting and save/reload.
    fn pieces(&self, span: &Span, w: i64, taper: i64) -> Vec<Value> {
        let mut result = vec![];
        let mut at = span.a;
        let mut emit = |to: Coord, width: i64| {
            if at != to {
                result.push(self.trace(at, to, width));
                at = to;
            }
        };
        if taper == 0 {
            emit(span.b, w);
            return result;
        }
        let steps = taper.min(4);
        let fraction = taper as f64 / span.length;
        let transition = |i| self.preferred - (self.preferred - w) * (i + 1) / (steps + 1);
        for i in 0..steps {
            emit(
                span.at(fraction * (i + 1) as f64 / steps as f64),
                transition(i).min(self.preferred - 1),
            );
        }
        emit(span.at(1. - fraction), w);
        for i in (0..steps).rev() {
            emit(
                span.at(1. - fraction * i as f64 / steps as f64),
                transition(i).min(self.preferred - 1),
            );
        }
        result
    }

    fn shrink(&self, span: &Span, zone: &Region, out: &mut Candidate) -> Result<(), Value> {
        let taper = zone.taper_nm;
        let margin = taper as f64 / span.length;
        let entry = self.reach(span);
        let exit = 1. - self.reach(&Span::new(span.b, span.a));
        if entry + 1e-10 < margin || exit + margin > 1. + 1e-10 || entry >= exit {
            return Err(issue("NECK_TAPER", "约束区域内没有足够的渐变空间", None));
        }
        let a = span.at(entry - margin);
        let b = span.at(exit + margin);
        let neck = Span::new(a, b);
        if neck.length > zone.max_length_nm as f64 + 1e-6 {
            return Err(
                json!({"severity":"error","code":"NECK_TOO_LONG","actual_nm":neck.length.ceil() as i64,
                "required_nm":zone.max_length_nm,"locations_nm":[a,b],"message":format!("区域 {} 缩颈超长（含两端渐变）",zone.name)}),
            );
        }
        if span.a != a {
            out.segments.push(self.trace(span.a, a, self.preferred));
        }
        let mut accepted = false;
        for w in self.candidate_widths(zone) {
            let segments = self.pieces(&neck, w, taper);
            if segments.is_empty() || !(self.check)(&segments) {
                continue;
            }
            let ids: Vec<_> = segments.iter().map(|o| &o["id"]).collect();
            out.necks.push(
                json!({"region":zone.name,"width_nm":w,"layer":layer_name(self.layer),
                "length_nm":neck.length.round() as i64,"max_length_nm":zone.max_length_nm,
                "taper_nm":taper,"object_ids":ids,"start":a,"end":b}),
            );
            out.segments.extend(segments);
            accepted = true;
            break;
        }
        if !accepted {
            return Err(issue(
                "NECK_CLEARANCE",
                "已尝试适用线宽，仍无法满足铜间距",
                None,
            ));
        }
        if b != span.b {
            out.segments.push(self.trace(b, span.b, self.preferred));
        }
        Ok(())
    }

    fn path(&self, points: &[Point]) -> Result<Candidate, Value> {
        let mut out = Candidate {
            segments: vec![],
            necks: vec![],
        };
        for edge in points.windows(2) {
            let line = Span::new(coord(edge[0]), coord(edge[1]));
            if self.fits(line.a, line.b) {
                out.segments
                    .push(self.trace(line.a, line.b, self.preferred));
                continue;
            }
            let offset = out.segments.len();
            for (lo, hi, zone) in
                self.policy
                    .spans(line.a, line.b, self.net, layer_name(self.layer))
            {
                let a = line.at(lo);
                let b = line.at(hi);
                if a == b {
                    continue;
                }
                if self.fits(a, b) {
                    out.segments.push(self.trace(a, b, self.preferred));
                } else if let Some(region) = zone {
                    self.shrink(&Span::new(a, b), region, &mut out)?;
                } else {
                    return Err(issue("NECK_OUTSIDE_REGION", "障碍超出允许缩颈的区域", None));
                }
            }
            // Region boundaries are not physical bends. Avoid splitting a
            // full-width lead solely because it crosses a rule boundary.
            let pieces = out.segments.split_off(offset);
            for s in pieces {
                if out.segments.len() > offset
                    && s["width"] == self.preferred
                    && let Some(prev) = out.segments.last_mut()
                    && prev["width"] == self.preferred
                {
                    let a = [prev["x"].as_i64().unwrap(), prev["y"].as_i64().unwrap()];
                    let b = [s["x2"].as_i64().unwrap(), s["y2"].as_i64().unwrap()];
                    *prev = self.trace(a, b, self.preferred);
                } else {
                    out.segments.push(s);
                }
            }
        }
        if !(self.check)(&out.segments) || out.necks.is_empty() {
            return Err(issue("NECK_CLEARANCE", "缩颈后未能通过间距复核", None));
        }
        Ok(out)
    }
}

pub(super) fn try_path(
    d: &Document,
    working: &Value,
    plan: &Plan<'_>,
    leg: &super::Leg,
    width: i64,
    gap: i64,
) -> Result<Option<Candidate>, Value> {
    let (start, end, layer, _) = leg;
    let Some(policy) = &plan.policy else {
        return Ok(None);
    };
    if !policy.active(&plan.net, layer_name(layer)) {
        return Ok(None);
    }
    let mut board = strategy::checked_board(working);
    strategy::set_obstacle_gaps(&mut board, &[json!({"net":plan.net,"layer":layer})]);
    let check = geometry::route_check(&board, &plan.adopted, gap);
    let search = Search {
        d,
        net: &plan.net,
        layer,
        policy,
        preferred: width,
        check: &check,
    };
    let mut failure = None;
    for path in Router::candidates(*start, *end, plan.options.style) {
        match search.path(&path) {
            Ok(candidate) => return Ok(Some(candidate)),
            Err(error) => {
                if failure.is_none() {
                    failure = Some(error);
                }
            }
        }
    }
    failure.map_or(Ok(None), Err)
}
