//! Read-only, CPU-only screening of the refilled candidate. The native solver
//! owns all physical calculations. Retain scalars, not large fields or traces.
mod envelope;
pub(super) use envelope::Envelope;
mod infer;
mod inputs;
#[cfg(test)]
mod tests;

use super::{Document, Value, engineering, json, text};
pub(in crate::design) use infer::branch_tasks;
use std::collections::BTreeSet;

// Keep automatic preflight bounded independently of a project's explicit matrix.
const MAX_CASES: usize = 16;
const MAX_EXPLICIT_CASES: usize = 64;

pub(super) fn infer(data: &Value, pairs: &[Value]) -> Vec<Value> {
    infer::differential(data, pairs)
}

struct Gauge {
    key: &'static str,
    value: &'static str,
    limit: &'static str,
    unit: &'static str,
    default: f64,
}

const fn gauge(
    key: &'static str,
    value: &'static str,
    limit: &'static str,
    unit: &'static str,
    default: f64,
) -> Gauge {
    Gauge {
        key,
        value,
        limit,
        unit,
        default,
    }
}

// The solver uses different names for measured extrema and limits across
// modes. Never read a requested maximum as a successful measurement.
const SI: &[Gauge] = &[
    gauge(
        "overshoot_pct",
        "overshoot_pct",
        "max_overshoot_pct",
        "%",
        10.,
    ),
    gauge("skew_ps", "skew_ps", "max_skew_ps", "ps", 20.),
];
const PI: &[Gauge] = &[gauge("drop_mv", "max_drop_mv", "limit_mv", "mV", 20.)];
const EMC: &[Gauge] = &[gauge("field_ut", "peak_ut", "limit_ut", "µT", 1.)];
const THERMAL: &[Gauge] = &[gauge("temp_c", "max_temp_c", "limit_c", "°C", 70.)];

fn gauges(params: &Value) -> Result<&'static [Gauge], String> {
    match text(params, "mode")? {
        "si" if params.get("negative_net").is_some() => Ok(SI),
        // A single-ended solve has no delay-skew measurement.
        "si" => Ok(&SI[..1]),
        "pi" => Ok(PI),
        "emc" => Ok(EMC),
        "thermal" => Ok(THERMAL),
        _ => Err("设计任务支持 si、pi、emc 和 thermal 仿真工况".into()),
    }
}

fn number(o: &Value, key: &str) -> Result<f64, String> {
    o[key]
        .as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| format!("{key} 缺少有效数值"))
}

fn target(case: &Value, key: &str, limit: f64) -> Result<f64, String> {
    if case["targets"].get(key).is_none() {
        return Ok(limit);
    }
    let target = number(&case["targets"], key)?;
    let min = if key == "temp_c" { -100. } else { 0. };
    if !(min..=limit).contains(&target) {
        return Err(format!("{key} 的目标必须在 {min} 到硬限值 {limit} 以内"));
    }
    Ok(target)
}

pub(super) fn validate(cases: &[Value]) -> Result<(), String> {
    if cases.len() > MAX_EXPLICIT_CASES {
        return Err(format!("每次评估最多支持 {MAX_EXPLICIT_CASES} 个仿真工况"));
    }
    let mut names = BTreeSet::new();
    for case in cases {
        let name = text(case, "name")?.trim();
        if !names.insert(name) {
            return Err(format!("仿真工况名称重复 {name}"));
        }
        let params = &case["params"];
        let schema = gauges(params)?;
        if let Some(targets) = case.get("targets") {
            for key in targets.as_object().ok_or("仿真 targets 必须是对象")?.keys() {
                if !schema.iter().any(|m| m.key == key) {
                    return Err(format!("{name} 不支持目标 {key}"));
                }
            }
        }
        inputs::check(case, schema)?;
        for m in schema {
            let key = format!("max_{}", m.key);
            let limit = if params.get(&key).is_some() {
                number(params, &key)?
            } else {
                m.default
            };
            let range = match m.key {
                "temp_c" => -100.0..=500.0,
                "skew_ps" => 0.0..=1e9,
                _ => 0.0..=1e6,
            };
            if !range.contains(&limit) {
                return Err(format!("{name} 的 {key} 超出求解器有效范围"));
            }
            target(case, m.key, limit)?;
        }
    }
    Ok(())
}

fn measure(doc: &Document, case: &Value) -> Result<Value, String> {
    let mut params = case["params"].clone();
    let schema = gauges(&params)?;
    params["backend"] = json!("cpu");
    let mode = text(&params, "mode")?;
    let report = engineering::simulate(doc, &params)?;
    let result = &report[mode];
    if report["parameters"] != params || result["backend"] != "cpu" {
        return Err("求解器实际参数与工况不一致".into());
    }
    if result["connected"] == false {
        return Err("供电路径断开，无法测得压降".into());
    }
    if mode == "pi" && number(result, "total_current_a")? <= 0. {
        return Err("电源工况缺少有效的负载电流".into());
    }
    if mode == "thermal"
        && (number(result, "total_power_w")? <= 0. || result["message"].is_string())
    {
        return Err(result["message"]
            .as_str()
            .unwrap_or("热工况缺少有效的耗散功率")
            .into());
    }
    if mode == "si"
        && result["differential"].as_bool() != Some(params.get("negative_net").is_some())
    {
        return Err("缺少有效的差分端点路径".into());
    }
    let mut metrics = vec![];
    for m in schema {
        let value = number(result, m.value)?;
        let limit = number(result, m.limit)?;
        let goal = target(case, m.key, limit)?;
        let status = if value > limit {
            "failed"
        } else if value > goal {
            "margin"
        } else {
            "satisfied"
        };
        metrics.push(json!({"key":m.key,"value":value,"target":goal,"limit":limit,"unit":m.unit,"status":status}));
    }
    let status = worst(&metrics, "status");
    let nominal = status != "failed";
    let blocked = mode == "si" && result["verdict"]["action"] == "block";
    if metrics.is_empty()
        || mode == "si" && result["verdict"]["nominal_passed"].as_bool() != Some(nominal)
        || result["passed"].as_bool() != Some(nominal && !blocked)
        || report["passed"] != result["passed"]
    {
        return Err("仿真结果不完整或指标与求解结论不一致".into());
    }
    let decision = decide(mode, result, &metrics, status)?;
    let mut summary = json!({"name":case["name"],"mode":mode,"status":status,"decision":decision,"metrics":metrics,
        "model":result["model"],"backend":"cpu"});
    if mode == "pi" && params["pi_model"] == "sheet" && result["model"] != "sheet_dc" {
        return Err("缺少铜面直流模型的求解证据".into());
    }
    if mode == "pi" {
        for k in ["peak_current_density_a_mm2", "pitch_mm", "current_hotspot"] {
            if let Some(v) = result.get(k) {
                summary[k] = v.clone();
            }
        }
    }
    if mode == "si" {
        record_si(&mut summary, &params, result, decision)?;
    }
    if mode == "thermal" {
        // Limits apply only to the declared sources. Surface any unmodeled
        // packages without retaining temperature grids on each candidate.
        summary["coverage_complete"] = result["coverage"]["complete"].clone();
        summary["unmodeled"] = result["coverage"]["unmodeled"].clone();
    }
    Ok(summary)
}

fn record_si(
    summary: &mut Value,
    params: &Value,
    result: &Value,
    decision: &str,
) -> Result<(), String> {
    for field in ["verdict", "driver", "reference_analysis"] {
        summary[field] = result[field].clone();
    }
    // A stricter, explicitly specified target belongs to the task, not
    // to the waveform solver. Expose the effective action separately.
    summary["action"] = if matches!(decision, "failed" | "margin" | "unknown") {
        json!("block")
    } else {
        result["verdict"]["action"].clone()
    };
    if let Some(load) = params.get("branch_load_pf") {
        if result["model"] != "microstrip_abcd_tree" || result.get("branch_load_pf") != Some(load) {
            return Err("缺少与工况一致的树状支路求解证据".into());
        }
        summary["branch_load_pf"] = load.clone();
    }
    for (side, key, prefix) in [
        ("positive", "signal_net", ""),
        ("negative", "negative_net", "negative_"),
    ] {
        if !params[key].is_string() {
            continue;
        }
        let path = &result[side];
        summary["paths"][side] = json!({
            "net":params[key], "from_pad":params[format!("{prefix}from_pad")],
            "to_pad":params[format!("{prefix}to_pad")], "delay_ps":number(path,"delay_ps")?,
            "length_mm":number(path,"length_mm")?, "via_count":path["via_count"],
            "branch_length_mm":number(path,"branch_length_mm")?,
            "branch_sections":path["branch_sections"], "branch_junctions":path["branch_junctions"]
        });
    }
    Ok(())
}

// Preserve numerical status for audits. An explicit tighter design target
// remains binding, including when the nominal case also missed its limit.
fn decide(
    mode: &str,
    result: &Value,
    metrics: &[Value],
    status: &'static str,
) -> Result<&'static str, String> {
    if mode != "si" {
        return Ok(status);
    }
    let verdict = &result["verdict"];
    let target_missed = metrics
        .iter()
        .any(|m| m["status"] != "satisfied" && m["target"].as_f64() < m["limit"].as_f64());
    match verdict["level"].as_str() {
        Some("PASS") if verdict["qualified"] == true && status != "failed" => Ok(status),
        Some("ERROR")
            if verdict["action"] == "block"
                && (status == "failed" || verdict["receiver"]["status"] == "ERROR") =>
        {
            Ok("failed")
        }
        Some("UNKNOWN") if verdict["action"] == "block" => Ok("unknown"),
        Some("WARNING")
            if verdict["skew_exceeded"] == false
                && (verdict["action"] == "review"
                    || verdict["action"] == "optimize"
                        && verdict["qualified"] == true
                        && verdict["overshoot_exceeded"] == true) =>
        {
            Ok(if target_missed { status } else { "warning" })
        }
        _ => Err("SI 可信度与数值证据不一致".into()),
    }
}

fn worst<T: std::borrow::Borrow<Value>>(rows: &[T], key: &str) -> &'static str {
    for status in ["failed", "unknown", "margin", "warning"] {
        if rows.iter().any(|r| r.borrow()[key] == status) {
            return status;
        }
    }
    if rows.is_empty() {
        "not_configured"
    } else {
        "satisfied"
    }
}

// The coverage task selects one case per physical contact. Additional
// operating points on the same pair must also count, including failures
// that produce no path data. Match those by the frozen inputs and names.
pub(super) fn branch_decision<'a>(
    task: &Value,
    inputs: &'a [Value],
    sim: &Value,
) -> (&'static str, Vec<&'a Value>) {
    let nets = &task["nets"];
    let names: Vec<_> = inputs
        .iter()
        .filter(|c| {
            let p = &c["params"];
            p["mode"] == "si"
                && [(0, 1), (1, 0)]
                    .iter()
                    .any(|&(a, b)| p["signal_net"] == nets[a] && p["negative_net"] == nets[b])
        })
        .map(|c| &c["name"])
        .collect();
    let results: Vec<_> = sim["cases"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["mode"] == "si" && names.contains(&&r["name"]))
        .collect();
    let required = task["cases"].as_array().map_or(&[][..], Vec::as_slice);
    let complete = !required.is_empty()
        && task["terminals"]
            .as_array()
            .is_some_and(|t| t.len() == required.len())
        && required.iter().all(|name| {
            results
                .iter()
                .any(|r| r["name"] == *name && r["model"] == "microstrip_abcd_tree")
        });
    if !complete || names.len() != results.len() {
        return ("unknown", names);
    }
    (worst(&results, "decision"), names)
}

// Names are unique within the frozen policy. Never reward a changed
// reference plane for invalidating a previously qualified measurement.
pub(in crate::design) fn lost_qualification(before: &Value, after: &Value) -> bool {
    let mut previous = before["cases"].as_array().into_iter().flatten();
    let current = after["cases"].as_array().into_iter().flatten();
    previous.any(|a| {
        // A receiver window may be supported even with a default peak limit.
        let b = current.clone().find(|b| b["name"] == a["name"]);
        let next = b.map_or(&Value::Null, |case| &case["verdict"]);
        let prior = &a["verdict"];
        prior["qualified"] == true && next["qualified"] != true
            || prior["receiver"]["qualified"] == true && next["receiver"]["qualified"] != true
    })
}

pub(in crate::design) fn inspect(doc: &Document, cases: &[Value]) -> Value {
    with_envelope(doc, cases, None)
}

pub(super) fn with_envelope(doc: &Document, cases: &[Value], bounds: Option<&Envelope>) -> Value {
    if let Err(error) = validate(cases) {
        return json!({"status":"unknown","decision":"unknown","cases":[],"error":error,"screening_only":true});
    }
    let results:Vec<_>=cases.iter().map(|case|envelope::solve(doc,case,bounds).unwrap_or_else(|error|json!({
        "name":case["name"],"mode":case["params"]["mode"],"status":"unknown","decision":"unknown","metrics":[],"error":error
    }))).collect();
    let counts = |key: &str| {
        let mut counts = json!({});
        for status in ["failed", "unknown", "margin", "satisfied", "warning"] {
            if key == "status" && status == "warning" {
                continue;
            }
            counts[status] = json!(results.iter().filter(|r| r[key] == status).count());
        }
        counts
    };
    let optimizations = results.iter().filter(|r| r["action"] == "optimize").count();
    json!({"status":worst(&results,"status"),"counts":counts("status"),"optimization_count":optimizations,
        "decision":worst(&results,"decision"),"decision_counts":counts("decision"),
        "cases":results,"screening_only":true})
}
