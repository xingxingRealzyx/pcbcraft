//! Routing sign-off is stricter than interactive DRC. A draft may keep the
//! original severity for repair tools, but never silently waive a warning.
use super::{Result, Value, json};
use std::collections::BTreeMap;

pub(super) fn policy(rules: &Value) -> Result<&'static str> {
    let Some(settings) = rules.get("routing_quality") else {
        // Also protect existing designs without changing their frozen rules.
        return Ok("hold");
    };
    if settings.as_object().is_none_or(|m| m.len() != 1) {
        return Err("routing_quality 只能指定 warnings".into());
    }
    match settings["warnings"].as_str() {
        Some("hold") => Ok("hold"),
        Some("error") => Ok("error"),
        _ => Err("routing_quality.warnings 必须为 hold 或 error".into()),
    }
}

pub(super) fn assess(rules: &Value, issues: &mut [Value], conn: &Value) -> Result<Value> {
    let mode = policy(rules)?;
    let mut by_code = BTreeMap::<&str, usize>::new();
    let (mut errors, mut warnings, mut promoted) = (0_usize, 0_usize, 0_usize);
    for issue in issues {
        match issue["severity"].as_str() {
            Some("info") => continue,
            Some("warning") if mode == "hold" => warnings += 1,
            Some("warning") => {
                issue["original_severity"] = json!("warning");
                issue["severity"] = json!("error");
                promoted += 1;
                errors += 1;
            }
            Some("error") => errors += 1,
            _ => return Err("布线诊断缺少有效的严重级别".into()),
        }
        *by_code
            .entry(issue["code"].as_str().unwrap_or("UNKNOWN"))
            .or_default() += 1;
    }
    let connected = conn["complete"] == true
        && conn["fully_connected"] == true
        && conn["unconnected_count"] == 0;
    let passed = connected && errors == 0 && warnings == 0;
    Ok(json!({
        "scope":"board", "policy":{"warnings":mode},
        "status":if passed {"PASS"} else {"HOLD"}, "passed":passed,
        "fully_connected":connected, "errors":errors, "warnings":warnings,
        "promoted":promoted, "by_code":by_code
    }))
}
