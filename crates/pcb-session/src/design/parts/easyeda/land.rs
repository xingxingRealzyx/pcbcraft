//! Standard library coordinates use a screen Y axis, but positive PAD angles
//! already denote physical counterclockwise rotation. Check point arrays and
//! slots by inverse rotation into each pad's own unrotated coordinate system.
mod arc;
mod stencil;

use super::{Fallible, Geometry, MM, Point, Value, catalog, field, json, scalar};
use std::collections::{BTreeMap, BTreeSet};

// EasyEDA writes centres and derived endpoints to different decimal precision.
// Three 0.001-unit rounding steps are less than 0.8 µm.
const TOL: f64 = 0.003;

fn number(fields: &[&str], i: usize) -> Fallible<f64> {
    match fields.get(i) {
        None | Some(&"") => Ok(0.),
        Some(s) => scalar(s),
    }
}

fn size(n: f64) -> Fallible<f64> {
    let mm = n * MM;
    if !(1e-6..=2000.).contains(&mm) {
        return Err("EasyEDA 尺寸超出 1 nm 至 2 m 范围".into());
    }
    Ok(mm)
}

struct Frame {
    origin: Point,
    sin: f64,
    cos: f64,
}

impl Frame {
    fn points(&self, raw: &str) -> Fallible<Vec<Point>> {
        self.bounded_points(raw, 5)
    }
    fn bounded_points(&self, raw: &str, max: usize) -> Fallible<Vec<Point>> {
        let coords = raw
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .take(max * 2 + 1)
            .map(scalar)
            .collect::<Fallible<Vec<_>>>()?;
        if coords.len() % 2 != 0 {
            return Err("EasyEDA 坐标对不完整".into());
        }
        Ok(coords
            .chunks_exact(2)
            .map(|p| {
                let x = p[0] - self.origin[0];
                let y = self.origin[1] - p[1];
                [x * self.cos + y * self.sin, y * self.cos - x * self.sin]
            })
            .collect())
    }
    fn outline(&self, shape: &str, width: f64, height: f64, points: &str) -> Fallible<()> {
        if points.trim().is_empty() {
            return Ok(());
        }
        let parsed = self.points(points)?;
        let mut expected = match shape {
            "rect" => vec![
                [width / 2., height / 2.],
                [width / 2., -height / 2.],
                [-width / 2., height / 2.],
                [-width / 2., -height / 2.],
            ],
            "oval" => {
                let dx = (width - height).max(0.) / 2.;
                let dy = (height - width).max(0.) / 2.;
                vec![[dx, dy], [-dx, -dy]]
            }
            _ => return Err("EasyEDA 圆形焊盘含额外轮廓".into()),
        };
        for [x, y] in parsed {
            let idx = expected
                .iter()
                .position(|p| (x - p[0]).abs() <= TOL && (y - p[1]).abs() <= TOL)
                .ok_or("EasyEDA 焊盘外形与中心、尺寸或角度不一致")?;
            expected.swap_remove(idx);
        }
        if expected.is_empty() {
            Ok(())
        } else {
            Err("EasyEDA 焊盘轮廓点不完整".into())
        }
    }
    fn drill(&self, fields: &[&str], diameter: f64) -> Fallible<Point> {
        if let Some(raw) = fields.get(19).filter(|s| !s.trim().is_empty()) {
            let points = self.points(raw)?;
            if !matches!(points.as_slice(), [[x,y]] if x.abs()<=TOL && y.abs()<=TOL) {
                return Err("EasyEDA 不支持偏心孔".into());
            }
        }
        let length = number(fields, 13)?;
        let points = self.points(fields.get(14).copied().unwrap_or(""))?;
        if length == 0. && points.is_empty() {
            return Ok([diameter; 2]);
        }
        let [a, b] = points.as_slice() else {
            return Err("EasyEDA 槽孔需要两个端点".into());
        };
        if length <= diameter || (0..2).any(|i| (a[i] + b[i]).abs() > 2. * TOL) {
            return Err("EasyEDA 槽长无效或偏心".into());
        }
        let dx = (a[0] - b[0]).abs();
        let dy = (a[1] - b[1]).abs();
        if dx.min(dy) > TOL || (dx.max(dy) + diameter - length).abs() > TOL {
            return Err("EasyEDA 槽孔须平行焊盘局部轴且长度一致".into());
        }
        Ok(if dx > dy {
            [length, diameter]
        } else {
            [diameter, length]
        })
    }
}

fn margins(fields: &[&str], pad: &mut Value) -> Fallible<()> {
    for (i, key) in [(17, "solder_paste_margin"), (18, "solder_mask_margin")] {
        let Some(raw) = fields.get(i).filter(|v| !v.is_empty()) else {
            continue;
        };
        let value = scalar(raw)?;
        // Standard serializes the "no automatic paste" marker at two
        // precisions. Accept just these values, never arbitrary shrinkage.
        // Stencil::attach still requires a same-side opening for each pad.
        if i == 17 && pad["mount"] == "smd" && matches!(value, -393.7008 | -393.7) {
            pad["paste"] = json!(false);
        } else {
            set_margin(pad, key, value * MM)?;
        }
    }
    Ok(())
}

pub(super) fn set_margin(pad: &mut Value, key: &str, mm: f64) -> Fallible<()> {
    let margin = (mm * 1e6).round() as i64;
    if margin.unsigned_abs() > 2_000_000_000
        || pad["size_mm"].as_array().into_iter().flatten().any(|n| {
            let nm = (n.as_f64().unwrap_or_default() * 1e6).round() as i64;
            nm + 2 * margin <= 0
        })
        || (key == "solder_paste_margin" && margin != 0 && pad["paste"] != true)
        || (key == "solder_mask_margin" && margin != 0 && pad["mask"] != true)
    {
        return Err(format!("EasyEDA {key} 开窗无效，不能以空开窗替换独立图形"));
    }
    pad[key] = json!(margin);
    Ok(())
}

// Keep the finest written dimension on the pad. A short integer token
// may just omit zeros. Never use it to increase the rounding allowance.
fn decimals<'a>(tokens: impl Iterator<Item = &'a str>) -> Option<usize> {
    let mut digits = 0;
    for token in tokens {
        if token.contains(['e', 'E']) {
            return None;
        }
        if let Some((_, tail)) = token.trim().split_once('.') {
            digits = digits.max(tail.len());
        }
    }
    Some(digits)
}

fn pad(fields: &[&str], geo: &Geometry<'_>) -> Fallible<Value> {
    let origin = [scalar(field(fields, 2)?)?, scalar(field(fields, 3)?)?];
    let [x, y] = geo.local(origin)?;
    let width = scalar(field(fields, 4)?)?;
    let height = scalar(field(fields, 5)?)?;
    let shape = match field(fields, 1)? {
        "POLYGON" => "polygon",
        "RECT" => "rect",
        "OVAL" => "oval",
        "ELLIPSE" if (width - height).abs() * MM < 1e-9 => "circle",
        _ => return Err("不支持的 EasyEDA 焊盘类型或非圆椭圆".into()),
    };
    let rotation = number(fields, 11)?;
    if rotation.fract() != 0. {
        return Err("EasyEDA 焊盘角度必须为整数度".into());
    }
    let (sin, cos) = rotation.to_radians().sin_cos();
    let frame = Frame { origin, sin, cos };
    if shape != "polygon" {
        frame.outline(shape, width, height, field(fields, 10)?)?;
    }
    let diameter = 2. * scalar(field(fields, 9)?)?;
    let plated = fields.get(15).copied().unwrap_or("");
    let (layer, mount) = match (field(fields, 6)?, diameter > 0., plated) {
        ("1", false, "Y" | "N" | "") => ("top_copper", "smd"),
        ("2", false, "Y" | "N" | "") => ("bottom_copper", "smd"),
        ("11", true, "Y") => ("top_copper", "thru_hole"),
        ("11", true, "N") => ("top_copper", "np_thru_hole"),
        _ => return Err("EasyEDA 焊盘层、钻孔和金属化标记不匹配".into()),
    };
    let num = field(fields, 8)?.trim();
    if num.is_empty() != (mount == "np_thru_hole") || num.chars().any(char::is_control) {
        return Err("EasyEDA 电气焊盘需要编号，非金属化孔必须无编号".into());
    }
    if !field(fields, 7)?.is_empty() {
        return Err("EasyEDA 封装焊盘不能预绑定网络".into());
    }
    let mut result = catalog::smd(num, x, y, size(width)?, size(height)?);
    result["dimension_decimals"] = json!(decimals(
        [4, 5, 9, 13]
            .into_iter()
            .filter_map(|i| fields.get(i).copied())
    ));
    result["number"] = json!(num);
    result["shape"] = json!(shape);
    if shape == "polygon" {
        // Standard stores vertices in absolute drawing coordinates. The
        // legacy size fields can be swapped or stale after editing a vertex.
        use crate::design::{pad_polygon, paste};
        if mount != "smd" {
            return Err("暂不支持带孔的多边形焊盘".into());
        }
        let mut points: Vec<_> = frame
            .bounded_points(field(fields, 10)?, paste::MAX_VERTICES + 1)?
            .into_iter()
            .map(|p| p.map(|v| (v * MM * 1e6).round() as i64))
            .collect();
        points.dedup();
        if points.len() > 1 && points.first() == points.last() {
            points.pop();
        }
        result["size_mm"] = json!(pad_polygon::envelope(&points).map(|v| v as f64 / 1e6));
        result["polygon_nm"] = json!(points);
    }
    result["rotation"] = json!((rotation as i64).rem_euclid(360));
    result["mount"] = json!(mount);
    result["layer"] = json!(layer);
    result["paste"] = json!(mount == "smd");
    result["mask"] = json!(mount != "np_thru_hole");
    if diameter > 0. {
        let [dx, dy] = frame.drill(fields, diameter)?;
        if dx > width || dy > height || (mount == "thru_hole" && (dx >= width || dy >= height)) {
            return Err("EasyEDA 钻孔超出焊盘或无铜环".into());
        }
        result["drill_mm"] = json!(size(diameter)?);
        result["drill_x_mm"] = json!(size(dx)?);
        result["drill_y_mm"] = json!(size(dy)?);
    } else if diameter < 0.
        || number(fields, 13)? != 0.
        || fields.get(14).is_some_and(|s| !s.is_empty())
    {
        return Err("EasyEDA 贴片焊盘钻孔数据异常".into());
    }
    if fields.iter().skip(20).any(|s| !s.is_empty()) {
        return Err("EasyEDA 暂不支持额外焊盘字段".into());
    }
    margins(fields, &mut result)?;
    crate::design::pad_polygon::validate_land(&result)?;
    Ok(result)
}

fn hole(fields: &[&str], geo: &Geometry<'_>) -> Fallible<Value> {
    let [x, y] = geo.local([scalar(field(fields, 1)?)?, scalar(field(fields, 2)?)?])?;
    let diameter = size(2. * scalar(field(fields, 3)?)?)?;
    Ok(
        json!({"shape":"circle","mount":"np_thru_hole","layer":"top_copper","number":"","dimension_decimals":decimals(std::iter::once(fields[3])),
        "xy_mm":[x,y],"size_mm":[diameter,diameter],"drill_mm":diameter,"mask":false,"paste":false}),
    )
}

fn graphic(fields: &[&str], lead_layer: bool) -> Fallible<()> {
    let index = match fields[0] {
        "SVGNODE" => {
            let node: Value =
                serde_json::from_str(field(fields, 1)?).map_err(|_| "EasyEDA SVG 元数据无效")?;
            if (node["layerid"] == "19" || node["layerid"] == 19)
                && node["attrs"]["c_etype"] == "outline3D"
            {
                return Ok(());
            }
            return Err("仅可省略 EasyEDA 第 19 层的三维外框，其他 SVG 图形请核查层和用途".into());
        }
        "TRACK" | "ARC" => 2,
        "CIRCLE" | "RECT" => 5,
        "TEXT" => 7,
        // A cutout on the declared lead illustration layer shapes a drawn
        // component lead. Never generalise this to copper or board cutouts.
        "SOLIDREGION"
            if lead_layer && field(fields, 1)? == "100" && field(fields, 4)? == "cutout" =>
        {
            return Ok(());
        }
        "SOLIDREGION" if field(fields, 4)? == "solid" => 1,
        other => return Err(format!("不支持 EasyEDA 封装图元 {other}")),
    };
    match field(fields, index)? {
        "3" | "4" | "12" | "99" | "100" | "101" => Ok(()),
        layer => Err(format!(
            "不能忽略 EasyEDA 第 {layer} 层的 {} 图形，请核对铜、钢网、阻焊及板框",
            fields[0]
        )),
    }
}

pub(super) fn convert(geo: &Geometry<'_>, name: &str) -> Fallible<Value> {
    let mut declarations = geo.data["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|s| s.starts_with("100~"));
    let lead_layer = declarations
        .next()
        .is_some_and(|s| s.starts_with("100~LeadShapeLayer~"))
        && declarations.next().is_none();
    let mut items = Vec::new();
    let mut vertices = 0;
    let mut stencil = stencil::Stencil::default();
    for (i, raw) in geo.shapes().enumerate() {
        let fields: Vec<_> = raw?.split('~').collect();
        let item = match fields[0] {
            "PAD" => pad(&fields, geo),
            "HOLE" => hole(&fields, geo),
            "SOLIDREGION" if matches!(fields.get(1).copied(), Some("5" | "6")) => {
                stencil
                    .push(&fields, geo)
                    .map_err(|e| format!("EasyEDA shape[{i}]：{e}"))?;
                continue;
            }
            _ => {
                graphic(&fields, lead_layer)?;
                continue;
            }
        };
        let item = item.map_err(|e| format!("EasyEDA shape[{i}]：{e}"))?;
        crate::design::pad_polygon::count_vertices(&mut vertices, &item)?;
        items.push(item);
    }
    stencil.attach(finish(name, items)?)
}

pub(super) fn finish(name: &str, items: Vec<Value>) -> Fallible<Value> {
    let mut counts = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut pads = Vec::new();
    let mut extent = [0_f64; 2];
    for mut item in items {
        let num = item["number"].as_str().ok_or("缺少焊盘编号")?;
        let count = counts.entry(num.to_owned()).or_insert(0);
        *count += 1;
        let id = if num.is_empty() {
            format!("@npth{count}")
        } else if *count == 1 {
            num.to_owned()
        } else {
            format!("{num}@{count}")
        };
        if !used.insert(id.clone()) {
            return Err(format!("EasyEDA 焊盘物理标识冲突 {id}"));
        }
        item["id"] = json!(id);
        let (sin, cos) = item["rotation"]
            .as_f64()
            .unwrap_or_default()
            .to_radians()
            .sin_cos();
        for (axis, bound) in extent.iter_mut().enumerate() {
            let value = |key: &str, i: usize| item[key][i].as_f64().unwrap_or_default().abs();
            *bound = bound.max(
                2. * value("xy_mm", axis)
                    + cos.abs() * value("size_mm", axis)
                    + sin.abs() * value("size_mm", 1 - axis),
            );
        }
        pads.push(item);
    }
    if pads.iter().all(|pad| pad["number"] == "") {
        return Err("EasyEDA 封装没有电气焊盘".into());
    }
    let pin1 = pads
        .iter()
        .find(|p| p["number"] == "1")
        .map(|p| p["id"].clone());
    let mut land = catalog::land(name, extent, pads);
    if let Some(id) = pin1 {
        land["pin1_pad"] = id;
    }
    Ok(land)
}
