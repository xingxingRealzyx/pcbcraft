//! Pro footprint geometry uses mils and a Y-up frame. Layer IDs are local
//! to this file. In particular, a numeric layer alone cannot prove pad side.
use super::{
    Fallible, MIL, Point, Value, catalog, json, land, local, number, optional, unique, word,
};
use std::collections::BTreeMap;

fn size(value: &Value) -> Fallible<f64> {
    let mm = number(value)? * MIL;
    if !(1e-6..=2000.).contains(&mm) {
        return Err("焊盘或钻孔尺寸超出范围".into());
    }
    Ok(mm)
}

fn shape(data: &Value, num: &str, [x, y]: Point) -> Fallible<Value> {
    let width = size(&data[1])?;
    let height = size(&data[2])?;
    let mut pad = catalog::smd(num, x, y, width, height);
    let rounded = optional(&data[3])?;
    if data.as_array().is_none_or(|arr| arr.len() > 4) {
        return Err("不支持焊盘附加几何".into());
    }
    let shape = match word(data, 0)? {
        "RECT" if rounded > 0. && rounded <= 50. => {
            pad["roundrect_rratio"] = json!((rounded * 10_000.).round() as i64);
            "roundrect"
        }
        "RECT" if rounded == 0. => "rect",
        "ROUND" | "ELLIPSE" | "OVAL" if rounded == 0. && (width - height).abs() < 1e-9 => "circle",
        "OVAL" | "ROUND" if rounded == 0. => "oval",
        _ => return Err("不能简化 EasyEDA Pro 异形或椭圆焊盘".into()),
    };
    pad["shape"] = json!(shape);
    pad["number"] = json!(num);
    Ok(pad)
}

fn drill(row: &Value, pad: &mut Value) -> Fallible<bool> {
    let hole = &row[9];
    if hole.is_null() || hole.as_array().is_some_and(Vec::is_empty) {
        return Ok(false);
    }
    if !matches!(word(hole, 0)?, "ROUND" | "SLOT") || hole.as_array().is_none_or(|v| v.len() != 3) {
        return Err("仅支持 EasyEDA Pro 正圆孔或圆头槽孔".into());
    }
    if number(&hole[1])? == 0. && number(&hole[2])? == 0. {
        return Ok(false);
    }
    if optional(&row[12])? != 0. || optional(&row[13])? != 0. {
        return Err("不支持偏心孔".into());
    }
    let angle = optional(&row[14])?;
    let (mut dx, mut dy) = (size(&hole[1])?, size(&hole[2])?);
    if (dx - dy).abs() > 1e-9 {
        if angle % 90. != 0. {
            return Err("槽孔需沿焊盘局部轴".into());
        }
        if (angle as i64).rem_euclid(180) == 90 {
            std::mem::swap(&mut dx, &mut dy);
        }
    }
    let plated = match row[15].as_u64() {
        Some(1) => true,
        Some(0) => false,
        _ => return Err("缺少有效孔金属化标记".into()),
    };
    for (axis, d) in [dx, dy].into_iter().enumerate() {
        let size = pad["size_mm"][axis].as_f64().ok_or("无效的焊盘尺寸")?;
        if d > size || (plated && (d * 1e6).round() >= (size * 1e6).round()) {
            return Err("钻孔超出焊盘或无铜环".into());
        }
    }
    pad["mount"] = json!(if plated { "thru_hole" } else { "np_thru_hole" });
    pad["drill_mm"] = json!(dx.min(dy));
    pad["drill_x_mm"] = json!(dx);
    pad["drill_y_mm"] = json!(dy);
    Ok(true)
}

fn margins(row: &Value, layer: &str, pad: &mut Value) -> Fallible<()> {
    let surface = layer != "MULTI";
    pad["paste"] = json!(surface);
    pad["mask"] = json!(pad["mount"] != "np_thru_hole");
    if !surface && (row[17] != row[18] || optional(&row[19])? != 0. || optional(&row[20])? != 0.) {
        return Err("暂不支持通孔两面阻焊不一致或独立钢网开窗".into());
    }
    for (index, key) in [(17, "solder_mask_margin"), (19, "solder_paste_margin")] {
        let value = &row[index + usize::from(layer == "BOTTOM")];
        if !value.is_null() {
            land::set_margin(pad, key, number(value)? * MIL)?;
        }
    }
    Ok(())
}

fn pad(row: &Value, layer: &str, center: Point) -> Fallible<Value> {
    if row[3] != "" || !row[11].as_array().is_some_and(Vec::is_empty) || optional(&row[16])? != 0. {
        return Err("不支持预绑定网络、多层独立焊盘栈、测试点或基准点".into());
    }
    if row.as_array().is_some_and(|r| {
        r.iter()
            .skip(22)
            .any(|v| !v.is_null() && !v.as_array().is_some_and(Vec::is_empty))
    }) {
        return Err("不支持自定义热焊盘或附加规则".into());
    }
    let num = row[5].as_str().ok_or("焊盘编号无效")?.trim();
    let xy = local([number(&row[6])?, number(&row[7])?], center, MIL)?;
    let mut pad = shape(&row[10], num, xy)?;
    let angle = number(&row[8])?;
    if angle.fract() != 0. {
        return Err("焊盘角度须为整数度".into());
    }
    pad["rotation"] = json!((angle as i64).rem_euclid(360));
    match (layer, drill(row, &mut pad)?) {
        ("TOP", false) | ("MULTI", true) => {}
        ("BOTTOM", false) => pad["layer"] = json!("bottom_copper"),
        _ => return Err(format!("焊盘层 {layer} 和钻孔不一致")),
    }
    if num.is_empty() != (pad["mount"] == "np_thru_hole") || num.chars().any(char::is_control) {
        return Err("非金属化孔须无编号，电气焊盘须有编号".into());
    }
    margins(row, layer, &mut pad)?;
    Ok(pad)
}

pub(super) fn convert(rows: &[Value], label: &str) -> Fallible<Value> {
    let canvas = unique(rows, "CANVAS")?;
    let center = [number(&canvas[1])?, number(&canvas[2])?];
    let mut layers = BTreeMap::new();
    for row in rows.iter().filter(|r| r[0] == "LAYER") {
        let id = row[1].as_u64().ok_or("EasyEDA Pro 图层号无效")?;
        if layers.insert(id, word(row, 2)?).is_some() {
            return Err(format!("EasyEDA Pro 重复图层 {id}"));
        }
    }
    let layer_at = |id: &Value| {
        id.as_u64()
            .and_then(|n| layers.get(&n))
            .copied()
            .ok_or_else(|| format!("EasyEDA Pro 图层 {id} 未声明"))
    };
    let mut pads = vec![];
    let mut name = None;
    for row in rows {
        let tag = word(row, 0)?;
        let index = match tag {
            "HEAD" | "CANVAS" | "LAYER" | "ACTIVE_LAYER" => continue,
            "PAD" => {
                let id = word(row, 1)?;
                pads.push(
                    pad(row, layer_at(&row[4])?, center)
                        .map_err(|e| format!("EasyEDA Pro PAD {id}：{e}"))?,
                );
                continue;
            }
            "ATTR" | "LINE" | "ARC" | "POLY" | "FILL" => 4,
            "STRING" | "OBJ" | "IMAGE" => 3,
            _ => return Err(format!("不支持 EasyEDA Pro 封装图元 {tag}")),
        };
        let layer = layer_at(&row[index])?;
        if !matches!(
            layer,
            "TOP_SILK"
                | "BOT_SILK"
                | "TOP_ASSEMBLY"
                | "BOT_ASSEMBLY"
                | "DOCUMENT"
                | "COMPONENT_SHAPE"
                | "COMPONENT_MARKING"
                | "PIN_SOLDERING"
                | "PIN_FLOATING"
                | "COMPONENT_MODEL"
        ) {
            return Err(format!(
                "不能忽略 EasyEDA Pro {layer} 层的 {tag} 图形，请核对铜、钢网、阻焊及板框"
            ));
        }
        if tag == "ATTR" && row[7] == "Footprint" && name.replace(word(row, 8)?).is_some() {
            return Err("EasyEDA Pro 封装名称重复".into());
        }
    }
    land::finish(name.unwrap_or(label), pads)
}
