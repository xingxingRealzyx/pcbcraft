//! Measure the live geometry after refilling each trial. External facts (price
//! and reviews of prose) can only be attached to a saved project and plan.
use super::{DOMAINS, Value, inspect, json};
use crate::design::{engineering, stackup};

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn dimensions(data: &Value) -> [Value; 2] {
    let Ok(path) = engineering::board_outline(data) else {
        return [Value::Null, Value::Null];
    };
    let [x1, y1, x2, y2] = path.iter().fold(
        [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
        |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
    );
    [x2.checked_sub(x1), y2.checked_sub(y1)].map(|s| json!(s.map(|n| n as f64 / 1e6)))
}

fn maximum(sim: &Value, mode: &str, key: &str) -> Value {
    if sim["inferred"] == true {
        return Value::Null;
    }
    let mut worst: Option<f64> = None;
    for case in rows(&sim["cases"]).filter(|c| c["mode"] == mode) {
        let Some(n) = rows(&case["metrics"])
            .find(|m| m["key"] == key)
            .and_then(|m| m["value"].as_f64())
        else {
            return Value::Null;
        };
        worst = Some(worst.map_or(n, |v| v.max(n)));
    }
    json!(worst)
}

fn actual(key: &str, target: &Value, data: &Value, art: &Value, sim: &Value) -> Value {
    let objects = || rows(&data["objects"]);
    let vias = || objects().filter(|o| o["type"] == "via");
    match key {
        "nets" => json!(
            rows(target)
                .filter(|n| objects()
                    .filter(|o| o["type"] == "pad" && o["net"] == **n)
                    .take(2)
                    .count()
                    == 2)
                .collect::<Vec<_>>()
        ),
        "layer_count" => json!(stackup::names(data).len()),
        "width_mm" => dimensions(data)[0].clone(),
        "height_mm" => dimensions(data)[1].clone(),
        "thickness_mm" => json!(
            data["board_thickness_nm"]
                .as_i64()
                .unwrap_or_else(|| stackup::default_thickness(stackup::names(data).len()))
                as f64
                / 1e6
        ),
        "max_vias" => json!(vias().count()),
        "min_via_mm" => json!(
            vias()
                .map(|v| v["drill"].as_i64().unwrap_or(0))
                .min()
                .map(|n| n as f64 / 1e6)
        ),
        "min_score" if art["assessed"] == true => json!(art["score"].as_f64().map(|n| n / 100.)),
        "max_drop_mv" => maximum(sim, "pi", "drop_mv"),
        "max_temp_c" => maximum(sim, "thermal", "temp_c"),
        _ => Value::Null,
    }
}

fn meets(key: &str, actual: &Value, target: &Value) -> bool {
    if key == "nets" {
        return actual == target;
    }
    // A board with no vias has no undersized drill.
    if key == "min_via_mm" && actual.is_null() {
        return true;
    }
    let (Some(a), Some(t)) = (actual.as_f64(), target.as_f64()) else {
        return false;
    };
    if key.starts_with("max_") {
        a <= t
    } else if key.starts_with("min_") {
        a >= t
    } else {
        (a - t).abs() < 0.5e-6
    }
}

pub(in crate::design) fn measure(brief: &Value, data: &Value, art: &Value, sim: &Value) -> Value {
    let mut info = inspect(brief).expect("normalized task brief");
    info.as_object_mut().unwrap().remove("brief");
    let mut checks = vec![];
    let mut blockers = vec![];
    let mut warnings = vec![];
    for (domain, _, keys) in DOMAINS {
        let item = &brief["items"][domain];
        let state = &item["state"];
        if let Some(note) = item.get("note") {
            checks.push(json!({"domain":domain,"key":"note","state":state,"target":note,"actual":null,"status":"PENDING"}));
        }
        if domain == "cost" && item.get("total").is_some() {
            checks.push(json!({"domain":domain,"key":"total","state":state,
                "target":{"quantity":item["quantity"],"currency":item["currency"],"total":item["total"]},"actual":null,"status":"PENDING"}));
            continue;
        }
        for &key in keys {
            let Some(target) = item.get(key) else {
                continue;
            };
            let value = actual(key, target, data, art, sim);
            let status = if meets(key, &value, target) {
                "PASS"
            } else {
                let why = format!("{domain}.{key} 目标 {target}，实测 {value}");
                if state == "required" {
                    blockers.push(why);
                    "HOLD"
                } else {
                    warnings.push(why);
                    "WARNING"
                }
            };
            checks.push(json!({"domain":domain,"key":key,"state":state,"target":target,"actual":value,"status":status}));
        }
    }
    info["checks"] = json!(checks);
    info["blockers"] = json!(blockers);
    info["warnings"] = json!(warnings);
    info
}
