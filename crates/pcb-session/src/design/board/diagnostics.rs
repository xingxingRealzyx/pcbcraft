//! Validate `KiCad`'s report before exposing diagnostics in canvas coordinates.
use super::{Value, geometry, json};

// KiCad emits decimal millimetres. Convert the decimal, including exponent
// notation, without floating-point multiplication or silently truncating nm.
pub(super) fn millimetres_nm(value: &Value) -> Result<i64, String> {
    let raw = value.as_number().ok_or("DRC 位置必须是数字")?.to_string();
    let (mantissa, exponent) = raw.split_once('e').or_else(|| raw.split_once('E')).map_or(
        Ok((raw.as_str(), 0_i32)),
        |(m, e)| {
            e.parse::<i32>()
                .map(|e| (m, e))
                .map_err(|_| "DRC 位置指数无效")
        },
    )?;
    let negative = mantissa.starts_with('-');
    let unsigned = mantissa.trim_start_matches('-');
    let (integer, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let digits = format!("{integer}{fraction}");
    let magnitude = digits.parse::<i128>().map_err(|_| "DRC 位置超出范围")?;
    if magnitude == 0 {
        return Ok(0);
    }
    let scale = exponent
        .checked_add(6)
        .and_then(|e| e.checked_sub(i32::try_from(fraction.len()).ok()?))
        .ok_or("DRC 位置超出范围")?;
    let factor = 10_i128
        .checked_pow(scale.unsigned_abs())
        .ok_or("DRC 位置超出范围")?;
    let nm = if scale >= 0 {
        magnitude.checked_mul(factor).ok_or("DRC 位置超出范围")?
    } else if magnitude % factor == 0 {
        magnitude / factor
    } else {
        return Err("DRC 位置精度小于一纳米".into());
    };
    i64::try_from(if negative { -nm } else { nm }).map_err(|_| "DRC 位置超出范围".into())
}

pub(super) fn parse(raw: &Value, data: &Value) -> Result<Vec<Value>, String> {
    if raw["coordinate_units"] != "mm" {
        return Err("KiCad DRC 报告未使用毫米坐标".into());
    }
    let mut diagnostics = Vec::new();
    for group in ["violations", "unconnected_items", "schematic_parity"] {
        let rows = raw[group]
            .as_array()
            .ok_or_else(|| format!("KiCad DRC 报告缺少有效的 {group} 数组"))?;
        for row in rows {
            for key in ["type", "description", "severity"] {
                if row[key].as_str().is_none_or(str::is_empty) {
                    return Err(format!("KiCad DRC 报告的 {key} 无效"));
                }
            }
            if !matches!(row["severity"].as_str(), Some("error" | "warning" | "info")) {
                return Err("KiCad DRC 报告包含未知严重程度".into());
            }
            let items = row["items"]
                .as_array()
                .ok_or("KiCad DRC 报告缺少 items 数组")?;
            let mut locations = Vec::new();
            for item in items {
                if !item.is_object() {
                    return Err("KiCad DRC 报告包含无效的 item".into());
                }
                if let Some(position) = item.get("pos") {
                    let x = millimetres_nm(&position["x"])?;
                    let y = millimetres_nm(&position["y"])?
                        .checked_neg()
                        .ok_or("DRC 位置超出范围")?;
                    if !locations.contains(&[x, y]) {
                        locations.push([x, y]);
                    }
                }
            }
            diagnostics.push(json!({
                "code":row["type"],"severity":row["severity"],"message":row["description"],
                "object_id":items.first().and_then(|item| item["uuid"].as_str()),
                "items":items,"group":group,"locations_nm":locations
            }));
        }
    }
    geometry::locate_diagnostics(data, &mut diagnostics);
    Ok(diagnostics)
}

// A refill is allowed to resolve earlier violations. An error with changed
// affected objects or spacing is a new finding even when counts are equal.
pub(super) fn reject_new_errors(prior: &Value, findings: &[Value]) -> Result<(), String> {
    let signature = |issue: &Value| {
        let mut ids: Vec<_> = issue["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|item| item["uuid"].as_str().map(str::to_owned))
            .collect();
        ids.sort();
        (issue["code"].clone(), issue["message"].clone(), ids)
    };
    let errors = |issue: &&Value| issue["severity"] == "error";
    let mut known: Vec<_> = prior
        .as_array()
        .ok_or("缺少原始 KiCad 检查结果")?
        .iter()
        .filter(errors)
        .map(signature)
        .collect();
    for issue in findings.iter().filter(errors) {
        let key = signature(issue);
        if let Some(index) = known.iter().position(|old| old == &key) {
            known.swap_remove(index);
        } else {
            return Err(format!(
                "重铺铜后出现新错误，未移动走线。{}",
                issue["message"].as_str().unwrap_or("")
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Value {
        json!({"coordinate_units":"mm","unconnected_items":[],"schematic_parity":[],
        "violations":[{"type":"clearance","severity":"error","description":"Too close",
            "items":[
                {"uuid":"known","pos":{"x":12.345_678,"y":-0.000_001}},
                {"uuid":"zone","pos":{"x":1e-6,"y":45.678_901}}
            ]}]})
    }

    #[test]
    fn refill_cannot_trade_an_error_for_another_or_worsen_a_gap() {
        let mut findings = parse(&report(), &json!({})).unwrap();
        let prior = json!(findings);
        findings[0]["items"].as_array_mut().unwrap().reverse();
        reject_new_errors(&prior, &findings).unwrap();
        assert!(reject_new_errors(&prior, &[findings[0].clone(), findings[0].clone()]).is_err());
        let mut worse = findings.clone();
        worse[0]["message"] = json!("Smaller clearance");
        assert!(reject_new_errors(&prior, &worse).is_err());
        findings[0]["items"][0]["uuid"] = json!("other");
        assert!(reject_new_errors(&prior, &findings).is_err());
    }

    #[test]
    fn report_positions_are_exact_nanometres_with_canvas_y_and_unknown_owner_fallback() {
        let data = json!({"objects":[{"id":"known","x":12_345_678,"y":1,"layer":"F.Cu"}],
            "drawing":[{"owner":"zone","layer":"B.Cu"}]});
        let result = parse(&report(), &data).unwrap();
        assert_eq!(result[0]["object_ids"], json!(["known"]));
        assert_eq!(
            result[0]["locations_nm"],
            json!([[12_345_678, 1], [1, -45_678_901]])
        );
        assert_eq!(result[0]["layers"], json!(["F.Cu", "B.Cu"]));
        assert_eq!(result[0]["items"], report()["violations"][0]["items"]);
        let mut raw = report();
        raw["violations"][0]["items"] = json!([{"pos":{"x":120,"y":45}}]);
        let result = parse(&raw, &data).unwrap();
        assert_eq!(result[0]["object_ids"], json!([]));
        assert_eq!(
            result[0]["locations_nm"],
            json!([[120_000_000, -45_000_000]])
        );
    }

    #[test]
    fn malformed_reports_are_rejected_instead_of_reporting_a_clean_board() {
        for group in ["violations", "unconnected_items", "schematic_parity"] {
            let mut raw = report();
            raw.as_object_mut().unwrap().remove(group);
            assert!(parse(&raw, &json!({})).is_err(), "{group}");
        }
        for position in [
            json!({"x":"12","y":0}),
            json!({"x":0}),
            json!({"x":1e30,"y":0}),
            json!({"x":0.000_000_1,"y":0}),
            Value::Null,
        ] {
            let mut raw = report();
            raw["violations"][0]["items"][0]["pos"] = position;
            assert!(parse(&raw, &json!({})).is_err());
        }
        for (key, value) in [
            ("coordinate_units", json!("mils")),
            ("violations", json!({})),
        ] {
            let mut raw = report();
            raw[key] = value;
            assert!(parse(&raw, &json!({})).is_err());
        }
        for key in ["severity", "type", "description", "items"] {
            let mut raw = report();
            raw["violations"][0].as_object_mut().unwrap().remove(key);
            assert!(parse(&raw, &json!({})).is_err(), "{key}");
        }
    }
}
