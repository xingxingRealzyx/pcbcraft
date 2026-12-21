//! Compare two archived simulation results without reopening a board or
//! re-running a solver. Keep missing evidence distinct from a measured zero.
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;

fn validate<'a>(p: &'a Value, key: &str) -> Result<&'a Value, String> {
    let r = &p[key];
    if r["format"] != "pcbcraft.simulation/1"
        || r["document_id"]
            .as_str()
            .is_none_or(|s| s.trim().is_empty())
        || !r["revision"].is_u64()
        || !r["parameters"].is_object()
        || !matches!(
            r["mode"].as_str(),
            Some(
                "board"
                    | "all"
                    | "si"
                    | "pi"
                    | "emc"
                    | "thermal"
                    | "ground"
                    | "sweep"
                    | "rails"
                    | "pdn"
            )
        )
    {
        return Err(format!("{key} 需要有效的 board.simulate 报告"));
    }
    let hash = &r["board_data_sha256"];
    if !hash.is_null()
        && !hash
            .as_str()
            .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(format!("{key} 的板图指纹无效"));
    }
    for flag in ["passed", "complete", "models_passed"] {
        if !r[flag].is_null() && !r[flag].is_boolean() {
            return Err(format!("{key}.{flag} 必须是布尔值"));
        }
    }
    for channel in [
        "thermal", "coverage", "sweep", "rails", "ground", "si", "pi", "emc", "pdn",
    ] {
        if !r[channel].is_null() && !r[channel].is_object() {
            return Err(format!("{key}.{channel} 必须是对象"));
        }
    }
    Ok(r)
}

// Match the UI's JSON comparison of numeric parameters (1 and 1.0 denote
// the same value), preserving the order of explicit pin and load lists.
fn equivalent(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            x == y || (x.is_f64() || y.is_f64()) && x.as_f64() == y.as_f64()
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, v)| y.get(key).is_some_and(|w| equivalent(v, w)))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| equivalent(v, w))
        }
        _ => a == b,
    }
}

fn changed_inputs(before: &Value, after: &Value) -> Vec<Value> {
    let a = before["parameters"].as_object().unwrap();
    let b = after["parameters"].as_object().unwrap();
    a.keys()
        .chain(b.keys())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|key| !matches!(key.as_str(), "document_id" | "expected_revision"))
        .filter(|&key| !matches!((a.get(key), b.get(key)),(Some(x), Some(y)) if equivalent(x,y)))
        .map(|key| {
            json!({"key": key, "before":a.get(key), "after":b.get(key),
                         "before_present":a.contains_key(key), "after_present":b.contains_key(key)})
        })
        .collect()
}

fn rows<'a>(data: &'a Value, key: &str) -> Result<Option<&'a [Value]>, String> {
    match &data[key] {
        Value::Null => Ok(None),
        Value::Array(values) => Ok(Some(values)),
        _ => Err(format!("仿真报告中 {key} 需要数组")),
    }
}

fn number(v: &Value, key: &str) -> Result<Option<f64>, String> {
    if v[key].is_null() {
        return Ok(None);
    }
    v[key]
        .as_f64()
        .filter(|x| x.is_finite())
        .map(Some)
        .ok_or_else(|| format!("仿真报告中 {key} 需要有效数值"))
}

fn highest<'a>(
    items: impl IntoIterator<Item = &'a Value>,
    key: &str,
) -> Result<Option<f64>, String> {
    let mut peak: Option<f64> = None;
    for item in items {
        if !item.is_object() {
            return Err(format!("仿真报告中 {key} 所在记录无效"));
        }
        if let Some(value) = number(item, key)? {
            peak = Some(peak.map_or(value, |v| v.max(value)));
        }
    }
    Ok(peak)
}

const METRICS: [(&str, &str); 6] = [
    ("max_temp_c", "°C"),
    ("max_drop_mv", "mV"),
    ("ground_drop_mv", "mV"),
    ("peak_ut", "µT"),
    ("overshoot_pct", "%"),
    ("tested_nets", "nets"),
];

fn metrics(r: &Value) -> Result<[Option<f64>; METRICS.len()], String> {
    let rails = rows(&r["rails"], "scenarios")?.unwrap_or_default();
    let mut peak = None::<f64>;
    for net in rows(&r["sweep"], "nets")?.unwrap_or_default() {
        let paths = rows(net, "paths")?.unwrap_or_default();
        if let Some(value) = highest(paths, "overshoot_pct")? {
            peak = Some(peak.map_or(value, |v| v.max(value)));
        }
    }
    let tested = &r["coverage"]["tested"];
    if !tested.is_null() && !tested.is_u64() {
        return Err("coverage.tested 必须是非负整数".into());
    }
    Ok([
        number(&r["thermal"], "max_temp_c")?,
        number(&r["pi"], "max_drop_mv")?.or(highest(rails, "max_drop_mv")?),
        number(&r["ground"], "max_drop_mv")?,
        number(&r["emc"], "peak_ut")?.or(number(&r["sweep"]["combined"], "peak_ut")?),
        number(&r["si"], "overshoot_pct")?.or(peak),
        tested.as_f64(),
    ])
}

fn gap_names<'a>(r: &'a Value, section: &str) -> Result<Option<BTreeSet<&'a str>>, String> {
    let list = match section {
        "untested_nets" => rows(&r["coverage"], "nets")?,
        "unknown_pads" => rows(&r["rails"], "unknown_pads")?,
        _ => rows(&r["thermal"]["coverage"], "unmodeled")?,
    };
    let Some(list) = list else { return Ok(None) };
    let mut names = BTreeSet::new();
    for value in list {
        let id = if section == "untested_nets" {
            match value["status"].as_str() {
                Some("untested") => &value["net"],
                Some("passed" | "failed" | "review") => continue,
                _ => return Err("无效的网络覆盖状态".into()),
            }
        } else {
            value
        };
        names.insert(
            id.as_str()
                .filter(|name| !name.is_empty())
                .ok_or_else(|| format!("{section} 中存在无效标识"))?,
        );
    }
    Ok(Some(names))
}

fn gaps(a: &Value, b: &Value) -> Result<Value, String> {
    let mut result = json!({});
    for key in ["untested_nets", "unknown_pads", "unmodeled_heat_sources"] {
        let x = gap_names(a, key)?;
        let y = gap_names(b, key)?;
        let pair = x.as_ref().zip(y.as_ref());
        result[key] = json!({
            "before":x,"after":y,
            "added":pair.map(|(p,q)| q.difference(p).collect::<Vec<_>>()),
            "removed":pair.map(|(p,q)| p.difference(q).collect::<Vec<_>>())
        });
    }
    Ok(result)
}

fn identity(r: &Value) -> Value {
    let mut result = json!({});
    for key in [
        "document_id",
        "revision",
        "board_data_sha256",
        "mode",
        "passed",
        "complete",
        "models_passed",
    ] {
        result[key] = r[key].clone();
    }
    let mut unavailable = Map::new();
    for channel in [
        "thermal", "sweep", "rails", "ground", "si", "pi", "emc", "pdn",
    ] {
        if let Some(message) = r[channel]["message"].as_str() {
            unavailable.insert(channel.into(), json!(message));
        }
    }
    result["messages"] = Value::Object(unavailable);
    result["coverage"] = json!({"counts":r["coverage"]["counts"], "total":r["coverage"]["total"], "tested":r["coverage"]["tested"]});
    result
}

struct ThermalGrid<'a> {
    rows: u64,
    cols: u64,
    bounds: [f64; 4],
    values: &'a [Value],
    active: Option<&'a [Value]>,
}

fn grid(report: &Value) -> Result<Option<ThermalGrid<'_>>, String> {
    let t = &report["thermal"];
    let Some(values) = rows(t, "temperatures_c")? else {
        return Ok(None);
    };
    let dim = |key: &str| t[key].as_u64().filter(|&n| n > 0).ok_or("温度网格尺寸无效");
    let (height, width) = (dim("rows")?, dim("cols")?);
    let active = rows(t, "active_mask")?;
    if height.checked_mul(width) != Some(values.len() as u64)
        || values.iter().any(|v| !v.is_number())
        || active
            .is_some_and(|mask| mask.len() != values.len() || mask.iter().any(|v| !v.is_boolean()))
    {
        return Err("温度网格数据或掩码无效".into());
    }
    let bounds: [f64; 4] =
        serde_json::from_value(t["bounds_mm"].clone()).map_err(|_| "温度网格缺少有效坐标范围")?;
    if bounds[0] >= bounds[2] || bounds[1] >= bounds[3] {
        return Err("温度网格坐标范围无效".into());
    }
    Ok(Some(ThermalGrid {
        rows: height,
        cols: width,
        bounds,
        values,
        active,
    }))
}

// Pixel positions must refer to the same physical cell. Never subtract masked
// samples (drilled or outside the outline), or silently resample a different grid.
fn thermal_delta(before: &Value, after: &Value) -> Result<Value, String> {
    let unavailable = |why: &str| json!({"comparable":false,"reason":why});
    let (Some(a), Some(b)) = (grid(before)?, grid(after)?) else {
        return Ok(unavailable("missing_grid"));
    };
    if before["mode"] != after["mode"] {
        return Ok(unavailable("different_scope"));
    }
    if a.rows != b.rows
        || a.cols != b.cols
        || a.bounds.map(f64::to_bits) != b.bounds.map(f64::to_bits)
    {
        return Ok(unavailable("different_grid"));
    }
    let mut peak = 0;
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    let mut sum = 0.;
    let mut shared = 0_u64;
    for (i, (x, y)) in a.values.iter().zip(b.values).enumerate() {
        if [a.active, b.active]
            .into_iter()
            .flatten()
            .any(|mask| mask[i] == false)
        {
            continue;
        }
        let delta = y.as_f64().unwrap() - x.as_f64().unwrap();
        if delta.abs() > low.abs().max(high.abs()) || shared == 0 {
            peak = i as u64;
        }
        low = low.min(delta);
        high = high.max(delta);
        sum += delta;
        shared += 1;
    }
    if shared == 0 {
        return Ok(unavailable("no_shared_samples"));
    }
    if !sum.is_finite() {
        return Err("温度差值超出有效范围".into());
    }
    let [left, bottom, right, top] = a.bounds;
    let x = left + (right - left) * ((peak % a.cols) as f64 + 0.5) / a.cols as f64;
    let y = top - (top - bottom) * ((peak / a.cols) as f64 + 0.5) / a.rows as f64;
    Ok(
        json!({"comparable":true,"rows":a.rows,"cols":a.cols,"bounds_mm":a.bounds,
       "shared_samples":shared,"min_delta_c":low,"max_delta_c":high,"mean_delta_c":sum/shared as f64,
       "max_abs_delta_c":low.abs().max(high.abs()),"max_abs_at_mm":[x,y]}),
    )
}

/// Compare board or single-channel screening reports.
///
/// # Errors
/// Returns an error when the metadata, measurements or coverage lists are malformed.
pub fn compare(p: &Value) -> Result<Value, String> {
    let a = validate(p, "before")?;
    let b = validate(p, "after")?;
    let changes = changed_inputs(a, b);
    let same_mode = a["mode"] == b["mode"];
    let same_board = a["board_data_sha256"]
        .as_str()
        .zip(b["board_data_sha256"].as_str())
        .map(|(x, y)| x.eq_ignore_ascii_case(y));
    let mut warnings = Vec::new();
    if same_board != Some(true) {
        warnings.push(if same_board.is_none() {
            "board_hash_missing"
        } else {
            "board_changed"
        });
    }
    if !same_mode {
        warnings.push("different_scope");
    }
    if changes.len() > 1 {
        warnings.push("multiple_inputs_changed");
    }
    let mut comparison = json!({});
    for (((key, unit), x), y) in METRICS.into_iter().zip(metrics(a)?).zip(metrics(b)?) {
        let delta = x.zip(y).filter(|_| same_mode).map(|(v, w)| w - v);
        if delta.is_some_and(|d| !d.is_finite()) {
            return Err(format!("{key} 的差值超出有效范围"));
        }
        comparison[key] = json!({"unit":unit, "before":x, "after":y, "delta":delta});
    }
    Ok(json!({
        "format":"pcbcraft.simulation_comparison/1",
        "before":identity(a),"after":identity(b),
        "same_document":a["document_id"]==b["document_id"],
        "same_revision":a["revision"]==b["revision"],
        "same_board":same_board,
        "same_mode":same_mode,
        "same_inputs":same_mode && changes.is_empty(),
        "changed_inputs":changes,
        "metrics":comparison,
        "thermal_grid":thermal_delta(a,b)?,
        "gaps":gaps(a,b)?,
        "warnings":warnings,
        "screening_only":true
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({
            "format":"pcbcraft.simulation/1", "mode":"board", "parameters":{"expected_revision":2, "loads":[{"current_a":1}]},
            "passed":false, "complete":false, "document_id":"a", "revision":2,"board_data_sha256":"a".repeat(64),
            "coverage":{"tested":2,"nets":[{"net":"X","status":"untested"},{"net":"Y","status":"review"}]},
            "rails":{"scenarios":[{"max_drop_mv":3.2},{"max_drop_mv":2}],"unknown_pads":["J1-2"]},
            "sweep":{"combined":{"peak_ut":0.1},"nets":[{"paths":[{}, {"overshoot_pct":0.12}]}]},
            "ground":{"max_drop_mv":0},
            "thermal":{"max_temp_c":45.5,"coverage":{"unmodeled":["U1"]}}
        })
    }

    #[test]
    fn same_case_can_compare_board_revisions_and_missing_evidence() {
        let a = sample();
        let mut b = a.clone();
        b["document_id"] = json!("b");
        b["revision"] = json!(9);
        b["parameters"] = json!({"document_id":"b","loads":[{"current_a":1.0}]});
        b["board_data_sha256"] = json!("b".repeat(64));
        b["coverage"]["nets"] = json!([]);
        b["thermal"]["max_temp_c"] = json!(40);
        b["ground"] = json!({"message":"no sources"});
        b["rails"]["unknown_pads"] = Value::Null;
        let r = compare(&json!({"before":a,"after":b})).unwrap();
        assert_eq!(r["same_inputs"], true);
        assert_eq!(r["same_board"], false);
        assert_eq!(r["metrics"]["max_temp_c"]["delta"], -5.5);
        assert_eq!(r["metrics"]["max_drop_mv"]["before"], 3.2);
        assert_eq!(r["metrics"]["overshoot_pct"]["after"], 0.12);
        assert_eq!(r["metrics"]["peak_ut"]["after"], 0.1);
        assert_eq!(r["metrics"]["ground_drop_mv"]["before"], 0.);
        assert!(r["metrics"]["ground_drop_mv"]["delta"].is_null());
        assert_eq!(r["after"]["messages"]["ground"], "no sources");
        assert_eq!(r["gaps"]["untested_nets"]["removed"], json!(["X"]));
        assert!(r["gaps"]["unknown_pads"]["removed"].is_null());
        assert_eq!(r["gaps"]["unmodeled_heat_sources"]["before"], json!(["U1"]));
    }

    #[test]
    fn mismatched_scopes_show_original_values_without_deltas() {
        let a = sample();
        let mut b = a.clone();
        b["mode"] = json!("all");
        b["parameters"] = json!({"net":"VCC","mode":"all"});
        b["pi"] = json!({"max_drop_mv":4});
        b["emc"] = json!({"peak_ut":1.4});
        b["si"] = json!({"overshoot_pct":8.1});
        let r = compare(&json!({"before":a,"after":b})).unwrap();
        assert_eq!(r["same_mode"], false);
        assert_eq!(r["same_inputs"], false);
        assert_eq!(r["changed_inputs"].as_array().unwrap().len(), 3);
        assert_eq!(r["metrics"]["max_drop_mv"]["after"], 4.);
        assert_eq!(r["metrics"]["peak_ut"]["after"], 1.4);
        assert_eq!(r["metrics"]["overshoot_pct"]["after"], 8.1);
        assert!(r["metrics"]["max_temp_c"]["delta"].is_null());
    }

    #[test]
    fn temperature_delta_uses_only_shared_cells_at_the_same_coordinates() {
        let mut a = sample();
        a["thermal"] = json!({"rows":2,"cols":2,"bounds_mm":[0,2,10,6],
            "active_mask":[true,false,true,true],"temperatures_c":[10,20,30,40]});
        let mut b = a.clone();
        b["thermal"]["active_mask"] = json!([true, true, true, false]);
        b["thermal"]["temperatures_c"] = json!([11, 55, 26, 99]);
        let grid = thermal_delta(&a, &b).unwrap();
        assert_eq!(grid["shared_samples"], 2);
        assert_eq!(grid["max_delta_c"], 1.);
        assert_eq!(grid["min_delta_c"], -4.);
        assert_eq!(grid["mean_delta_c"], -1.5);
        assert_eq!(grid["max_abs_at_mm"], json!([2.5, 3.]));
        b["thermal"]["bounds_mm"] = json!([0, 3, 10, 6]);
        assert_eq!(thermal_delta(&a, &b).unwrap()["reason"], "different_grid");
        b["thermal"]["rows"] = json!(4);
        assert!(thermal_delta(&a, &b).is_err());
    }

    #[test]
    fn malformed_data_does_not_count_as_missing() {
        assert!(compare(&json!({"before":sample(),"after":{}})).is_err());
        let mut b = sample();
        b["thermal"]["max_temp_c"] = json!("45");
        assert!(compare(&json!({"before":sample(),"after":b})).is_err());
        b = sample();
        b["coverage"]["nets"] = json!([{"net":"?","status":"invalid"}]);
        assert!(compare(&json!({"before":sample(),"after":b})).is_err());
    }
}
