//! Absolute, closed `SOLIDREGION`s on the two paste layers.
use super::{Fallible, Geometry, Value, arc::Arc, field, json, scalar};
use crate::design::paste;

fn token<'a>(rest: &mut &'a str) -> Fallible<&'a str> {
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
    Ok(number)
}

fn coordinate(rest: &mut &str) -> Fallible<f64> {
    scalar(token(rest)?)
}

fn flag(rest: &mut &str) -> Fallible<bool> {
    match token(rest)? {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err("EasyEDA 钢网圆弧标记只能为 0 或 1".into()),
    }
}

fn polygon(path: &str, geo: &Geometry<'_>) -> Fallible<Vec<[i64; 2]>> {
    let mut path = path
        .trim()
        .strip_prefix('M')
        .and_then(|s| s.strip_suffix(['Z', 'z']))
        .ok_or("EasyEDA 钢网需要单条闭合的 M/L/A/Z 轮廓")?;
    let mut points = Vec::new();
    let mut current = [0.; 2];
    let mut command = 'M';
    loop {
        let (args, tail) = path.split_at(path.find(['L', 'A']).unwrap_or(path.len()));
        let mut rest = args.trim();
        // A second pair after M is an implicit line. Each repeated arc
        // consumes its own radii, rotation, flags and absolute endpoint.
        loop {
            let remaining = paste::MAX_VERTICES + 1 - points.len();
            if remaining == 0 {
                return Err("EasyEDA 钢网轮廓顶点过多".into());
            }
            let mut push = |xy| {
                points.push(geo.local(xy)?.map(|mm| (mm * 1e6).round() as i64));
                Ok(())
            };
            let pair = |s: &mut &str| -> Fallible<_> { Ok([coordinate(s)?, coordinate(s)?]) };
            if command == 'A' {
                let arc = Arc {
                    radii: pair(&mut rest)?,
                    rotation: coordinate(&mut rest)?,
                    large: flag(&mut rest)?,
                    sweep: flag(&mut rest)?,
                    end: pair(&mut rest)?,
                };
                let end = arc.end;
                arc.append(current, remaining, push)?;
                current = end;
            } else {
                current = pair(&mut rest)?;
                push(current)?;
            }
            if rest.is_empty() {
                break;
            }
        }
        if tail.is_empty() {
            break;
        }
        command = char::from(tail.as_bytes()[0]);
        path = &tail[1..];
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
