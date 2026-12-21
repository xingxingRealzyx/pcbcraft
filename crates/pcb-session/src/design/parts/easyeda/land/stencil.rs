//! Absolute, closed, straight-sided `SOLIDREGION`s on the two paste layers.
use super::{Fallible, Geometry, Value, field, json, scalar};
use crate::design::paste;

fn coordinate(rest: &mut &str) -> Fallible<f64> {
    let end = rest
        .find([',', ' ', '\n', '\r', '\t'])
        .unwrap_or(rest.len());
    let (number, tail) = rest.split_at(end);
    *rest = tail.trim_start();
    if let Some(after) = rest.strip_prefix(',') {
        *rest = after.trim_start();
        if rest.is_empty() {
            return Err("EasyEDA 钢网轮廓坐标不完整".into());
        }
    }
    scalar(number)
}

fn polygon(path: &str, geo: &Geometry<'_>) -> Fallible<Vec<[i64; 2]>> {
    let path = path
        .trim()
        .strip_prefix('M')
        .and_then(|s| s.strip_suffix(['Z', 'z']))
        .ok_or("EasyEDA 钢网需要单条闭合的 M/L/Z 直线轮廓")?;
    let mut points = Vec::new();
    for line in path.split('L') {
        // SVG allows consecutive coordinate pairs to share a command.
        let mut rest = line.trim();
        loop {
            let xy = [coordinate(&mut rest)?, coordinate(&mut rest)?];
            points.push(geo.local(xy)?.map(|mm| (mm * 1e6).round() as i64));
            // Allow one explicit closing vertex.
            if points.len() > paste::MAX_VERTICES + 1 {
                return Err("EasyEDA 钢网轮廓顶点过多".into());
            }
            if rest.is_empty() {
                break;
            }
        }
    }
    if points.first() == points.last() {
        points.pop();
    }
    Ok(points)
}

#[derive(Default)]
pub(super) struct Stencil {
    openings: Vec<Value>,
    vertices: usize,
}

impl Stencil {
    pub(super) fn push(&mut self, fields: &[&str], geo: &Geometry<'_>) -> Fallible<()> {
        let layer = match field(fields, 1)? {
            "5" => "F.Paste",
            "6" => "B.Paste",
            _ => return Err("EasyEDA 钢网层无效".into()),
        };
        if !field(fields, 2)?.is_empty()
            || field(fields, 4)? != "solid"
            || fields.iter().enumerate().skip(6).any(|(i, s)| match i {
                9 => !matches!(*s, "" | "0" | "1"),
                _ => !s.is_empty(),
            })
        {
            return Err("EasyEDA 钢网仅支持无网络、无附加参数的实心区域".into());
        }
        let points = polygon(field(fields, 3)?, geo)?;
        self.vertices += points.len();
        if self.openings.len() >= paste::MAX_APERTURES || self.vertices > paste::MAX_TOTAL_VERTICES
        {
            return Err("EasyEDA 钢网开窗或顶点总数过多".into());
        }
        self.openings
            .push(json!({"layer":layer, "points_nm":points}));
        Ok(())
    }

    pub(super) fn attach(self, mut land: Value) -> Fallible<Value> {
        if !self.openings.is_empty() {
            land["paste_apertures"] = Value::Array(self.openings);
        }
        let apertures = paste::apertures(&land)?;
        'pads: for pad in land["pads"].as_array().into_iter().flatten() {
            if pad["mount"] != "smd" || pad["paste"] != false {
                continue;
            }
            for aperture in &apertures {
                if paste::overlaps(pad, aperture)? {
                    continue 'pads;
                }
            }
            return Err(format!(
                "EasyEDA 焊盘 {} 的自动锡膏开窗已禁用，但没有与其重叠的同面钢网开窗",
                pad["id"]
            ));
        }
        Ok(land)
    }
}
