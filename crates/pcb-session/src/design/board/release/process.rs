//! Vendor limits apply to the refilled snapshot only. They never override the
//! project's design rules or imply that the manufacturer accepted an order.
mod artwork;
mod holes;
mod impedance;
mod rounding;
#[cfg(test)]
mod tests;
mod via_mask;

use crate::design::{geometry, stackup};
use serde_json::{Value, json};
use std::sync::LazyLock;

static PROFILE: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../../../rules/jlcpcb-fr4.json"))
        .expect("bundled JLCPCB profile")
});

fn number(o: &Value, key: &str, fallback: i64) -> i64 {
    o[key].as_i64().unwrap_or(fallback)
}
fn limit(key: &str) -> i64 {
    PROFILE[key].as_i64().expect("integer profile limit")
}
fn rows(o: &Value) -> &[Value] {
    o.as_array().map_or(&[], Vec::as_slice)
}
fn objects(o: &Value) -> &[Value] {
    rows(&o["objects"])
}
fn layer(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}
fn issue(code: &str, message: impl AsRef<str>, object: &Value) -> Value {
    let mut d = json!({"code":code,"severity":"error","message":message.as_ref()});
    if object["id"].is_string() {
        d["object_id"] = object["id"].clone();
    }
    d
}
fn advisory(code: &str, message: impl AsRef<str>, object: &Value) -> Value {
    let mut d = issue(code, message, object);
    d["severity"] = json!("warning");
    d
}
fn minimum(out: &mut Vec<Value>, code: &str, name: &str, o: &Value, actual: i64, required: i64) {
    if actual < required {
        let mut d = issue(
            code,
            format!("{name} {actual} nm，低于工艺下限 {required} nm"),
            o,
        );
        d["actual_nm"] = json!(actual);
        d["required_nm"] = json!(required);
        out.push(d);
    }
}

fn options(settings: &Value) -> Result<Value, String> {
    let fields = settings.as_object().ok_or("process 需要对象")?;
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "finish" | "mask" | "via_fill" | "impedance" | "via_mask_gap_nm"
        )
    }) {
        return Err("process 仅支持 finish、mask、via_fill、impedance 和 via_mask_gap_nm".into());
    }
    if let Some(gap) = settings.get("via_mask_gap_nm")
        && !matches!(gap.as_i64(), Some(1..=1_000_000))
    {
        return Err("via_mask_gap_nm 需为 1 至 1000000 的整数纳米值，不检查时省略此项".into());
    }
    let mut normalized = json!({"finish":"enig","mask":"green","via_fill":"none","impedance":[]});
    for (k, v) in fields {
        normalized[k] = v.clone();
    }
    if !matches!(
        normalized["finish"].as_str(),
        Some("enig" | "osp" | "hasl" | "lead_free_hasl")
    ) {
        return Err("finish 需为 enig、osp、hasl 或 lead_free_hasl".into());
    }
    if !matches!(
        normalized["mask"].as_str(),
        Some(
            "green"
                | "red"
                | "blue"
                | "purple"
                | "yellow"
                | "black"
                | "white"
                | "pink"
                | "matte_green"
                | "matte_black"
        )
    ) {
        return Err("mask 需为支持的阻焊颜色".into());
    }
    if !matches!(
        normalized["via_fill"].as_str(),
        Some("none" | "ink" | "resin_cap" | "copper_cap")
    ) {
        return Err("via_fill 需为 none、ink、resin_cap 或 copper_cap".into());
    }
    impedance::validate(&normalized["impedance"])?;
    Ok(normalized)
}

pub(super) fn validate(settings: &Value) -> Result<(), String> {
    options(settings).map(drop)
}

fn mask_bridge_class(oz: Option<i64>, color: Option<&str>, out: &mut Vec<Value>) -> &'static str {
    match (oz, color) {
        (Some(1), Some("black" | "white")) => "black_white",
        (Some(1), Some("green" | "red" | "blue" | "purple" | "yellow")) => "color",
        // On 1 oz outer copper the remaining colors have no published
        // threshold in this profile. Keep the limit unknown until ordering.
        (Some(1), Some(_)) => {
            out.push(json!({
                "code":"JLC_MASK_REVIEW","severity":"info","reason":"order_option",
                "message":"此阻焊色未列桥宽参数，下单时按所选颜色确认阻焊桥工艺"
            }));
            "unknown"
        }
        (Some(2), _) => "two_oz",
        _ => {
            out.push(advisory(
                "JLC_MASK_REVIEW",
                "此铜厚或阻焊色未列常规阻焊桥参数，请向工厂核对颜色和开窗间距",
                &Value::Null,
            ));
            "unknown"
        }
    }
}

fn stack(profile: &Value, settings: &Value, out: &mut Vec<Value>) -> Value {
    let layers = rows(&profile["layers"]);
    let count = layers.len();
    let thickness = number(profile, "board_thickness_nm", 0);
    if !(2..=64).contains(&count) || count % 2 != 0 {
        out.push(issue(
            "JLC_LAYERS",
            "原生 FR-4 预设要求 2 到 64 个偶数铜层",
            &Value::Null,
        ));
    }
    let range = &PROFILE["thickness_nm"];
    if thickness < range[0].as_i64().unwrap() || thickness > range[1].as_i64().unwrap() {
        out.push(issue(
            "JLC_THICKNESS",
            "常规 FR-4 板厚范围 0.4 至 4.8 mm",
            &Value::Null,
        ));
    }
    if (count >= 6 || thickness <= 400_000)
        && matches!(settings["finish"].as_str(), Some("hasl" | "lead_free_hasl"))
    {
        out.push(issue(
            "JLC_FINISH",
            "6 层及以上或板厚不超过 0.4 mm 不支持喷锡",
            &Value::Null,
        ));
    }
    let mut trace = Vec::new();
    let mut weights = Vec::new();
    for (i, row) in layers.iter().enumerate() {
        let nominal = &row["copper_nm"];
        let spec = rows(&PROFILE["copper"])
            .iter()
            .find(|s| rows(&s["nominal_nm"]).contains(nominal))
            .unwrap_or(&Value::Null);
        let key = if i != 0 && i + 1 != count {
            "inner_nm"
        } else if count == 2 {
            "two_nm"
        } else if count == 6 && spec["six_nm"].is_number() {
            "six_nm"
        } else {
            "multi_nm"
        };
        if !spec[key].is_i64() {
            out.push(issue(
                "JLC_COPPER",
                format!(
                    "{} 铜厚 {nominal} nm 未匹配 {count} 层常规 FR-4 标称铜厚",
                    row["name"]
                ),
                &Value::Null,
            ));
        }
        trace.push(spec[key].clone());
        weights.push(spec["oz"].clone());
    }
    if weights.first() != weights.last() {
        out.push(issue(
            "JLC_ASYMMETRIC",
            "上下表层铜厚不一致，请确认特殊叠构",
            &Value::Null,
        ));
    }
    let mask = mask_bridge_class(
        weights.first().and_then(Value::as_i64),
        settings["mask"].as_str(),
        out,
    );
    let size = match (thickness, count) {
        (..800_000, _) => "thin",
        (_, 2) => "two",
        (_, 4) => "four",
        _ => "six_or_more",
    };
    let key = if count == 2 { "two" } else { "multi" };
    json!({"min_trace_nm":trace,"copper_oz":weights,"edge_nm":limit("edge_nm"),
        "bga_min_nm":limit("bga_min_nm"),"bga_enig_nm":limit("bga_enig_nm"),"pad_trace_nm":limit("pad_trace_nm"),
        "min_side_nm":limit("min_side_nm"),"max_size_nm":PROFILE["max_size_nm"][size],
        "mask_gap_nm":PROFILE["mask_bridge_nm"][mask],"silk_height_nm":limit("silk_height_nm"),
        "silk_stroke_nm":limit("silk_stroke_nm"),"silk_gap_nm":limit("silk_gap_nm"),
        "pth_ring_nm":PROFILE["pth_ring_nm"][key],"plated_slot_nm":PROFILE["plated_slot_nm"][key],
        "via_gap_nm":limit("via_gap_nm"),"pth_gap_nm":limit("pth_gap_nm"),
        "via_ring_nm":limit("via_ring_nm"),"drill_nm":PROFILE["drill_nm"],
        "cap_fill_nm":PROFILE["cap_fill_nm"],"ink_fill_nm":PROFILE["ink_fill_nm"],
        "unplated_slot_nm":limit("unplated_slot_nm"),"impedance_pct":limit("impedance_pct")})
}

pub(in crate::design) fn inspect(data: &Value, settings: &Value) -> Result<Value, String> {
    let settings = options(settings)?;
    let mut diagnostics = vec![];
    let profile = stackup::profile(data);
    let limits = stack(&profile, &settings, &mut diagnostics);
    let layers = stackup::names(data);
    let size = artwork::inspect(data, &layers, &limits, &settings, &mut diagnostics);
    let vias = holes::inspect(
        data,
        &layers,
        &limits,
        &profile,
        &settings,
        &mut diagnostics,
    );
    let via_mask = settings["via_mask_gap_nm"]
        .as_i64()
        .map(|gap| via_mask::inspect(data, &layers, gap, &mut diagnostics))
        .transpose()?;
    let impedance = impedance::inspect(data, &settings["impedance"], &profile, &mut diagnostics);
    rounding::classify(data, &mut diagnostics);
    geometry::locate_diagnostics(data, &mut diagnostics);
    let mut report = json!({"settings":settings,"source":PROFILE["source"],"rule_version":PROFILE["version"],"scope":PROFILE["scope"],
        "limits":limits,"board_size_nm":size,"via_in_pad":vias,"impedance":impedance,"diagnostics":diagnostics});
    if let Some(result) = via_mask {
        report["via_mask"] = result;
    }
    Ok(report)
}
