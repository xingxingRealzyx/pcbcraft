//! Optional evidence for reviewing layout, independent of electrical acceptance.
//! Distances are relative to a package, pitch, text size or board dimension.
mod align;
mod markings;
mod placement;
#[cfg(test)]
mod tests;
mod traces;

use crate::design::{engineering, geometry};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

type Point = [i64; 2];

fn objects(data: &Value) -> impl Iterator<Item = &Value> {
    data["objects"].as_array().into_iter().flatten()
}

fn point(o: &Value, fields: [&str; 2]) -> Option<Point> {
    let [x, y] = fields.map(|k| o[k].as_i64().filter(|v| v.unsigned_abs() <= 2_000_000_000));
    Some([x?, y?])
}

fn face(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}

fn angle(o: &Value) -> i64 {
    o["rotation"].as_i64().unwrap_or_default().rem_euclid(360)
}

fn distance(a: Point, b: Point) -> f64 {
    ((a[0] - b[0]) as f64).hypot((a[1] - b[1]) as f64)
}

fn dimensions(o: &Value) -> Option<[f64; 2]> {
    let [width, height] = point(o, ["w", "h"])?;
    if width <= 0 || height <= 0 {
        return None;
    }
    let (sin, cos) = (angle(o) as f64).to_radians().sin_cos();
    Some([
        width as f64 * cos.abs() + height as f64 * sin.abs(),
        height as f64 * cos.abs() + width as f64 * sin.abs(),
    ])
}

struct Body<'a> {
    object: &'a Value,
    center: Point,
    size: [f64; 2],
    side: &'a str,
    class: String,
    package: &'a str,
    value: &'a str,
}

impl<'a> Body<'a> {
    fn read(o: &'a Value) -> Option<Self> {
        if o["type"] != "footprint" || !matches!(face(o), "F.Cu" | "B.Cu") {
            return None;
        }
        let class = o["name"]
            .as_str()
            .unwrap_or_default()
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_ascii_uppercase();
        Some(Self {
            object: o,
            center: point(o, ["x", "y"])?,
            size: dimensions(o)?,
            side: face(o),
            class,
            package: o["library"].as_str().unwrap_or_default(),
            value: o["value"].as_str().unwrap_or_default(),
        })
    }
}

#[derive(Default)]
struct Evidence {
    count: usize,
    sum: f64,
}

impl Evidence {
    fn observe(&mut self, score: f64) {
        self.sum += score.clamp(0.0, 1.0);
        self.count += 1;
    }
}

// Smooth falloff, half credit for one unit of relative deviation.
fn credit(error: f64) -> f64 {
    1.0 / (1.0 + error * error)
}

#[derive(Default)]
struct Report {
    components: Vec<Value>,
    total: f64,
    weight: u32,
}

impl Report {
    fn add(&mut self, key: &str, label: &str, weight: u32, basis: &str, evidence: &Evidence) {
        if evidence.count == 0 {
            return;
        }
        let score = (10_000.0 * evidence.sum / evidence.count as f64).round();
        self.components.push(json!({
            "key": key, "label": label, "score":score as u32, "samples":evidence.count,
            "weight":weight, "basis":basis
        }));
        self.total += score * f64::from(weight);
        self.weight += weight;
    }

    fn finish(self) -> Value {
        let assessed = self.weight > 0;
        let score = if assessed {
            (self.total / f64::from(self.weight)).round() as u32
        } else {
            5000
        };
        json!({"score":score,"assessed":assessed,"components":self.components})
    }
}

pub(super) fn inspect(data: &Value) -> Value {
    let parts: Vec<_> = objects(data).filter_map(Body::read).collect();
    let mut report = Report::default();
    placement::assess(data, &parts, &mut report);
    report.add(
        "routing",
        "走线规整",
        18,
        "直线方向和连续走线的转角负担，忽略共线分段和分支接点",
        &traces::assess(data),
    );
    report.add(
        "silkscreen",
        "丝印可读性",
        8,
        "同面文字笔画包围框与其他文字、封装本体及焊盘的避让比例",
        &markings::assess(data, &parts),
    );
    report.finish()
}

pub(super) fn aligned(data: &Value, movable: &BTreeSet<String>) -> Vec<Vec<Value>> {
    align::proposals(data, movable)
}
