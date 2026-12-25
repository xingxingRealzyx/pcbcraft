//! Keep nominal waveform metrics separate from disposition. Qualification
//! applies only to this stimulus and copper path, never to the whole board.
use super::{Result, Value, driver, json, receiver, rows, si};

pub(in crate::design) fn validate(params: &Value) -> Result<()> {
    if let Some(required) = params.get("require_overshoot")
        && (!required.is_boolean() || required == true && !params["max_overshoot_pct"].is_number())
    {
        return Err("require_overshoot 须为布尔值，强制验收时还须给出 max_overshoot_pct".into());
    }
    receiver::validate(params)
}

pub(super) fn solve(data: &Value, params: &Value) -> Result<Value> {
    validate(params)?;
    let (effective, driver) = driver::resolve(params)?;
    let mut result = si::solve(data, &effective)?;
    let unmodeled = params.get("branch_load_pf").is_none()
        && ["signal_net", "negative_net"].iter().any(|key| {
            params[*key].is_string()
                && rows(data)
                    .filter(|o| {
                        o["type"] == "pad"
                            && o["net"] == params[*key]
                            && o["intentional_nc"] != true
                    })
                    .take(3)
                    .count()
                    > 2
        });
    result["driver"] = driver;
    result["verdict"] = classify(params, &result, unmodeled)?;
    // A valid voltage peak cannot clear a failed sampling window. Retain
    // nominal_passed separately for callers auditing just overshoot and skew.
    if result["verdict"]["action"] == "block" {
        result["passed"] = json!(false);
    }
    Ok(result)
}

fn classify(params: &Value, result: &Value, unmodeled: bool) -> Result<Value> {
    let reference = &result["reference_analysis"];
    let driver = &result["driver"];
    let mut reasons = Vec::new();
    for input in [driver, reference] {
        reasons.extend(input["reasons"].as_array().into_iter().flatten().cloned());
    }
    let limits = params["max_overshoot_pct"].is_number()
        && (!params["negative_net"].is_string() || params["max_skew_ps"].is_number());
    if !limits {
        reasons.push(json!("工况沿用默认限值，需确认接收端预算"));
    }
    if unmodeled {
        reasons.push(json!("多端网络未启用支路模型，当前只求解主路径"));
    }
    if !matches!(
        reference["status"].as_str(),
        Some("stable" | "sensitive" | "uncertain")
    ) {
        return Err("缺少 SI 参考面分析证据".into());
    }
    let supported = !unmodeled && driver["qualified"] == true && reference["status"] == "stable";
    let qualified = limits && supported;
    // Propagation skew is independent of the source I/V fit. An uncertain
    // overshoot must not waive the separate timing constraint on a pair.
    let skew_failed = result["differential"] == true
        && result["skew_ps"].as_f64().ok_or("缺少差分时差")?
            > result["max_skew_ps"].as_f64().ok_or("缺少差分时差限值")?;
    let over = result["overshoot_pct"].as_f64().ok_or("缺少过冲测量值")?
        > result["max_overshoot_pct"].as_f64().ok_or("缺少过冲限值")?;
    if result["passed"].as_bool() != Some(!over && !skew_failed) {
        return Err("SI 测量与数值判定不一致".into());
    }
    // An explicitly supplied receiver timing window is independent of the
    // optional overshoot budget, even when the latter uses a screening default.
    let input = receiver::assess(params, result, supported)?;
    reasons.extend(input["reasons"].as_array().into_iter().flatten().cloned());
    let required = params["require_overshoot"] == true;
    if skew_failed {
        reasons.push(json!("差分传播时差超出工况限值"));
    }
    if required && !qualified {
        reasons.push(json!("过冲硬约束缺少可信驱动或路径证据"));
    }
    if over {
        reasons.push(json!(if !qualified {
            "标称过冲超限，需核对实际驱动、端接和参考面"
        } else if required {
            "有驱动依据的过冲超出明确指定的硬限值"
        } else {
            "有驱动依据的过冲超出筛查限值，建议优化端接或走线"
        }));
    }
    let (level, action) =
        if skew_failed || input["status"] == "ERROR" || required && qualified && over {
            ("ERROR", "block")
        } else if input["status"] == "UNKNOWN" || required && !qualified {
            ("UNKNOWN", "block")
        } else if !qualified {
            ("WARNING", "review")
        } else if over {
            ("WARNING", "optimize")
        } else if input["status"] == "WARNING" {
            ("WARNING", "review")
        } else {
            ("PASS", "none")
        };
    Ok(
        json!({"level":level,"action":action,"qualified":qualified,"reasons":reasons,
        "receiver":input,"require_overshoot":required,"unmodeled_branches":unmodeled,
        "nominal_passed":result["passed"],"overshoot_exceeded":over,"skew_exceeded":skew_failed}),
    )
}
