//! A source-grid ambiguity is visible and subject to `block_warnings`. It
//! cannot affect unrelated limits, standalone vias, or project DRC.
use super::{Value, json};
use crate::design::parts::precision::{self, Measurement};

fn measurement(finding: &Value) -> Option<Measurement> {
    if finding["severity"] != "error" || !finding["required_nm"].is_i64() {
        return None;
    }
    match finding["code"].as_str()? {
        "JLC_BGA" => Some(Measurement::PadWidth),
        "JLC_SLOT_WIDTH" | "JLC_DRILL" => Some(Measurement::DrillWidth),
        "JLC_SLOT_LENGTH" => Some(Measurement::SlotLength),
        "JLC_RING" => Some(Measurement::Ring),
        _ => None,
    }
}

pub(super) fn classify(data: &Value, findings: &mut [Value]) {
    let ids = findings
        .iter()
        .filter(|d| measurement(d).is_some())
        .filter_map(|d| d["object_id"].as_str())
        .collect();
    let pads = precision::dimensions(data, &ids);
    for d in findings {
        let Some(kind) = measurement(d) else { continue };
        let Some(pad) = d["object_id"].as_str().and_then(|id| pads.get(id)) else {
            continue;
        };
        let Some(upper) = pad.upper_pm(kind) else {
            continue;
        };
        let required = d["required_nm"].as_i64().unwrap();
        if upper < required * 1_000 {
            continue;
        }
        let deficit = required - d["actual_nm"].as_i64().unwrap();
        d["severity"] = json!("warning");
        d["reason"] = json!("source_quantization");
        d["quantization"] = json!({"source_format":pad.grid.format,"source_step_pm":pad.grid.step_pm,
            "inferred":pad.grid.inferred,"upper_bound_pm":upper,"shortfall_nm":deficit});
        d["message"] = json!(format!(
            "{}。差值 {deficit} nm 在源文件量化范围内，请复核标称尺寸",
            d["message"].as_str().unwrap_or_default()
        ));
    }
}
