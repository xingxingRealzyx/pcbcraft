//! Compare the sealed footprint against a transcribed manufacturer drawing.
//! Reference data is inert: no URL or file from a part is ever opened here.
//! Dimension pairs use the pad's own axes; centres use the footprint frame.
mod opposed;
#[cfg(test)]
mod tests;

use super::{Fallible, Part, Value, digest, exchange::nm, json, rows, text};
use std::collections::{BTreeMap, BTreeSet};

fn fields(item: &Value, keys: &[&str]) -> Fallible<()> {
    for key in item.as_object().ok_or("原厂尺寸资料需要对象")?.keys() {
        if !keys.contains(&key.as_str()) {
            return Err(format!("原厂尺寸资料含未知字段 {key}"));
        }
    }
    Ok(())
}

fn label<'a>(item: &'a Value, key: &str) -> Fallible<&'a str> {
    let s = text(item, key)?;
    if s != s.trim() || s.chars().any(char::is_control) || s.chars().count() > 1024 {
        return Err(format!("原厂尺寸资料 {key} 应为不超过 1024 字符的单行文字"));
    }
    Ok(s)
}

fn validate(part: &Part, reference: &Value) -> Fallible<Option<i64>> {
    fields(
        reference,
        &[
            "format",
            "part_id",
            "manufacturer",
            "mpn",
            "source",
            "revision",
            "tolerance_mm",
            "pads",
            "pair_mm",
        ],
    )?;
    if reference["format"] != "pcbcraft.land-reference/1" {
        return Err("原厂尺寸资料需为 pcbcraft.land-reference/1".into());
    }
    if label(reference, "part_id")? != part.id {
        return Err("原厂尺寸资料的 part_id 与待核对器件不符".into());
    }
    for key in ["manufacturer", "mpn"] {
        let expected = label(reference, key)?;
        if part.origin.as_ref().is_none_or(|o| o[key] != expected) {
            return Err(format!("请核对器件来源中的 {key}，需与原厂尺寸资料一致"));
        }
    }
    label(reference, "source")?;
    label(reference, "revision")?;
    if reference.get("pair_mm").is_some() {
        if reference.get("pads").is_some() || reference.get("tolerance_mm").is_some() {
            return Err("双焊盘区间 pair_mm 不能与 pads 或 tolerance_mm 混用".into());
        }
        return Ok(None);
    }
    if reference["pads"].as_array().is_none_or(Vec::is_empty) {
        return Err("原厂尺寸资料需要至少一个焊盘".into());
    }
    let tolerance = &reference["tolerance_mm"];
    if tolerance.as_f64().is_none_or(|n| n < 0.) {
        return Err("原厂尺寸资料需要非负的 tolerance_mm".into());
    }
    nm(tolerance).map(Some)
}

fn pair(data: &Value, key: &str) -> Fallible<[i64; 2]> {
    let Some([x, y]) = data.as_array().map(Vec::as_slice) else {
        return Err(format!("{key} 需要两个毫米数值"));
    };
    let values = [nm(x)?, nm(y)?];
    if key != "xy_mm" && values.iter().any(|n| *n <= 0) {
        return Err(format!("{key} 尺寸必须为正"));
    }
    Ok(values)
}

fn actual_pair(pad: &Value, key: &str) -> Fallible<[Option<i64>; 2]> {
    if key != "drill_mm" {
        return Ok(pair(&pad[key], key)?.map(Some));
    }
    // A round hole has just drill_mm; a slot also carries both projected axes.
    let axis = |k: &str| {
        pad.get(k)
            .or_else(|| pad.get("drill_mm"))
            .map(nm)
            .transpose()
    };
    Ok([axis("drill_x_mm")?, axis("drill_y_mm")?])
}

fn attribute<'a>(key: &str, value: &'a str) -> Fallible<&'a str> {
    match (key, value) {
        ("mount", "smd" | "thru_hole" | "np_thru_hole") | ("shape", "roundrect" | "polygon") => {
            Ok(value)
        }
        ("shape", "rect" | "rectangle") => Ok("rect"),
        ("shape", "circle" | "round") => Ok("circle"),
        ("shape", "oval" | "oblong") => Ok("oval"),
        _ => Err(format!("不支持的焊盘 {key} 值 {value}")),
    }
}

fn check_pad(
    id: &str,
    row: &Value,
    pad: Option<&Value>,
    tolerance: i64,
    findings: &mut Vec<Value>,
) -> Fallible<()> {
    fields(
        row,
        &["id", "size_mm", "drill_mm", "xy_mm", "mount", "shape"],
    )?;
    let size = row.get("size_mm").map(|v| pair(v, "size_mm")).transpose()?;
    let drill = row
        .get("drill_mm")
        .map(|v| pair(v, "drill_mm"))
        .transpose()?;
    let xy = row.get("xy_mm").map(|v| pair(v, "xy_mm")).transpose()?;
    if size.is_none() && drill.is_none() && xy.is_none() {
        return Err(format!("焊盘 {id} 至少需要一组原厂尺寸或位置"));
    }
    if (row["mount"] == "smd" && drill.is_some())
        || size
            .zip(drill)
            .is_some_and(|(s, d)| d[0] > s[0] || d[1] > s[1])
    {
        return Err(format!("焊盘 {id} 的推荐孔径与焊盘或安装方式不符"));
    }
    for key in ["shape", "mount"] {
        if row.get(key).is_none() {
            continue;
        }
        let expected = attribute(key, text(row, key)?)?;
        if expected == "circle" && size.is_some_and(|[x, y]| x != y) {
            return Err(format!("焊盘 {id} 的推荐圆形焊盘直径不一致"));
        }
        if let Some(pad) = pad {
            let actual = attribute(key, text(pad, key)?)?;
            if expected != actual {
                findings.push(
                    json!({"pad_id":id,"field":key,"actual":actual,"expected":expected,
                    "message":format!("焊盘 {id} 的 {key} 为 {actual}，原厂推荐 {expected}")}),
                );
            }
        }
    }
    let Some(pad) = pad else {
        findings.push(json!({"pad_id":id,"field":"id","actual":null,"expected":id,
            "message":format!("封装缺少图纸中的物理焊盘 {id}")}));
        return Ok(());
    };
    for (key, name, dims) in [
        ("size_mm", "外形尺寸", size),
        ("drill_mm", "钻孔尺寸", drill),
        ("xy_mm", "中心坐标", xy),
    ] {
        let Some(expected) = dims else { continue };
        let actual = actual_pair(pad, key)?;
        for (index, axis) in ["X", "Y"].into_iter().enumerate() {
            let target = expected[index];
            let observed = actual[index];
            let delta = observed.map(|n| n - target);
            if delta.is_some_and(|d| d.abs() <= tolerance) {
                continue;
            }
            let recommendation = if tolerance == 0 {
                format!("原厂标称 {target} nm")
            } else {
                format!("原厂推荐 {target} ± {tolerance} nm")
            };
            let shown = observed.map_or_else(|| "缺失".into(), |n| format!("为 {n} nm"));
            findings.push(
                json!({"pad_id":id,"field":format!("{key}[{index}]"),"actual_nm":observed,
                "expected_nm":target,"delta_nm":delta,"tolerance_nm":tolerance,
                "message":format!("焊盘 {id} 的{name} {axis} {shown}，{recommendation}")}),
            );
        }
    }
    Ok(())
}

// A drawing may specify a nominal land pattern without imposing a machining
// tolerance. Keep every difference visible. Only classify a difference as
// advisory when the installed pad can be compared in the same frame.
fn nominal_advice(pad: &Value, row: &Value, differences: &[Value]) -> Fallible<bool> {
    match pad["mount"].as_str() {
        Some("smd")
            if differences.iter().all(|v| {
                matches!(
                    v["field"].as_str(),
                    Some("size_mm[0]" | "size_mm[1]" | "xy_mm[0]" | "xy_mm[1]" | "shape")
                )
            }) =>
        {
            // For shifted pads require both centres to remain in the other's
            // inscribed ellipse. A swapped pad or unknown extent needs review.
            let Some(xy) = row.get("xy_mm") else {
                return Ok(true);
            };
            let [pad_x, pad_y] = pair(&pad["xy_mm"], "xy_mm")?;
            let [ref_x, ref_y] = pair(xy, "xy_mm")?;
            if [pad_x, pad_y] == [ref_x, ref_y] {
                return Ok(true);
            }
            let Some(size) = row.get("size_mm") else {
                return Ok(false);
            };
            let Some(angle) = pad.get("rotation").map_or(Some(0), Value::as_i64) else {
                return Ok(false);
            };
            if angle % 90 != 0 {
                return Ok(false);
            }
            let mut offset = [pad_x - ref_x, pad_y - ref_y];
            if angle % 180 != 0 {
                offset.swap(0, 1);
            }
            for shape in [size, &pad["size_mm"]] {
                let [w, h] = pair(shape, "size_mm")?;
                if (2. * offset[0] as f64 / w as f64).hypot(2. * offset[1] as f64 / h as f64) >= 1.
                {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        // Only an enlarged, centred, round plated hole with a copper annulus.
        // Never soften a slot, locating hole, moved centre or undersized bore.
        Some("thru_hole")
            if differences
                .iter()
                .all(|v| matches!(v["field"].as_str(), Some("drill_mm[0]" | "drill_mm[1]"))) =>
        {
            let [dx, dy] = pair(&row["drill_mm"], "drill_mm")?;
            let [Some(x), Some(y)] = actual_pair(pad, "drill_mm")? else {
                return Ok(false);
            };
            let [w, h] = pair(&pad["size_mm"], "size_mm")?;
            Ok(row.get("xy_mm").is_some()
                && dx == dy
                && x == y
                && x > dx
                && x < w.min(h)
                && pad["plated"] != false)
        }
        _ => Ok(false),
    }
}

pub(super) fn compare(part: &Part, reference: &Value) -> Fallible<Value> {
    let total = rows(&part.land, "pads").count();
    if reference.is_null() {
        return Ok(
            json!({"status":"unverified","blocking":false,"part_id":part.id,"checked_pads":0,
            "total_pads":total,"reference_sha256":null,"findings":[]}),
        );
    }
    let tolerance = validate(part, reference)?;
    let mut actual = BTreeMap::new();
    for pad in rows(&part.land, "pads") {
        let id = text(pad, "id")?;
        if actual.insert(id, pad).is_some() {
            return Err(format!("封装内物理焊盘 ID {id} 重复"));
        }
    }
    let mut findings = Vec::new();
    let mut incomplete = Vec::new();
    let mut first_blocker = None;
    if let Some(tolerance) = tolerance {
        let mut seen = BTreeSet::new();
        for row in rows(reference, "pads") {
            let id = label(row, "id")?;
            if !seen.insert(id) {
                return Err(format!("原厂尺寸资料中物理焊盘 ID {id} 重复"));
            }
            let pad = actual.remove(id);
            let start = findings.len();
            check_pad(id, row, pad, tolerance, &mut findings)?;
            if findings.len() > start && first_blocker.is_none() {
                let advice = match pad {
                    Some(p) if tolerance == 0 => nominal_advice(p, row, &findings[start..])?,
                    _ => false,
                };
                if !advice {
                    first_blocker = Some(start);
                }
            }
            if let Some(pad) = pad
                && (row.get("size_mm").is_none()
                    || (pad["mount"] != "smd" && row.get("drill_mm").is_none()))
            {
                incomplete.push(id);
            }
        }
    } else {
        opposed::check(
            &reference["pair_mm"],
            &mut actual,
            &mut findings,
            &mut incomplete,
        )?;
        // The pair dimensions are recommended process ranges. Any unsupported
        // geometry, missing pad or broken alignment remains a hard failure.
        first_blocker = findings.iter().position(|v| {
            !matches!(
                v["field"].as_str(),
                Some("length" | "width" | "gap" | "span")
            )
        });
    }
    let status = if !findings.is_empty() {
        "review"
    } else if !actual.is_empty() || !incomplete.is_empty() {
        "partial"
    } else {
        "match"
    };
    Ok(
        json!({"status":status,"blocking":first_blocker.is_some(),"blocking_finding":first_blocker,"part_id":part.id,"manufacturer":reference["manufacturer"],"mpn":reference["mpn"],
        "source":reference["source"],"revision":reference["revision"],"reference_sha256":digest(reference),
        "tolerance_nm":tolerance,"checked_pads":total-actual.len(),"total_pads":total,
        "unreferenced_pads":actual.keys().collect::<Vec<_>>(),"incomplete_pads":incomplete,"findings":findings}),
    )
}
