//! External evidence is separate from design intent. Quote amounts, like
//! measurements, must not be accepted from the policy as a pass/fail bit.
use super::hash;
use pcb_session::design::requirements::{inspect, money};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    plan_sha256: String,
    board_sha256: String,
    quote: Option<Quote>,
    #[serde(default)]
    reviews: BTreeMap<String, Review>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Quote {
    source: String,
    quantity: u64,
    currency: String,
    total: Value,
    archive_sha256: Option<String>,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    reviewer: String,
    source: String,
    accepted: bool,
}

pub(super) fn plan(req: &super::Request) -> Result<Option<Value>, String> {
    let Some(brief) = req.policy.get("brief") else {
        if req.requirement_evidence.is_some() {
            return Err("需求证据缺少 policy.brief".into());
        }
        return Ok(None);
    };
    let report = inspect(brief)?;
    let items = &report["brief"]["items"];
    let fab = &items["manufacturing"];
    if fab["state"] == "required" && fab.get("layer_count").is_some_and(|n| n != req.layer_count) {
        return Err("层数与 manufacturing.layer_count 硬约束不一致".into());
    }
    if items["function"]["state"] == "required"
        && super::rows(&items["function"]["nets"])
            .iter()
            .any(|n| !req.required_nets.iter().any(|r| n == r))
    {
        return Err("必需网络未全部纳入 required_nets".into());
    }
    Ok(Some(report))
}

fn check_quote(quote: &Quote, row: &Value, archive: &Value) -> Result<bool, String> {
    let limit = &row["target"];
    if quote.source.trim().is_empty()
        || limit["quantity"] != quote.quantity
        || limit["currency"] != quote.currency
    {
        return Err("报价来源缺失或数量、币种与裸板预算不符".into());
    }
    if archive.as_str() != quote.archive_sha256.as_deref() {
        return Err("报价和当前制板包指纹不一致".into());
    }
    let cost = money(&quote.total).ok_or("报价总额无效")?;
    Ok(cost <= money(&limit["total"]).ok_or("预算总额无效")?)
}

pub(super) fn verify(
    req: &super::Request,
    plan: &str,
    task: &Value,
    preview: &Value,
) -> Result<Option<Value>, String> {
    let Some(report) = task["baseline"].get("requirements") else {
        return Ok(None);
    };
    let mut review = report.clone();
    let proof = req.requirement_evidence.as_ref();
    if let Some(e) = proof {
        if e.plan_sha256 != plan || task["source_sha256"] != e.board_sha256 {
            return Err("需求证据不属于当前计划和板图".into());
        }
        let has = |domain: &str, key: &str| {
            super::rows(&review["checks"])
                .iter()
                .any(|r| r["key"] == key && r["domain"] == domain)
        };
        if e.quote.is_some() && !has("cost", "total") || e.reviews.keys().any(|k| !has(k, "note")) {
            return Err("需求证据未对应到原计划的报价或说明".into());
        }
    }
    let archive = super::rows(&preview["manifest"]["items"])
        .iter()
        .find(|i| i["kind"] == "archive")
        .map_or(&Value::Null, |i| &i["sha256"]);
    let mut pending = vec![];
    let mut failed = vec![];
    let mut warnings = vec![];
    if review["confirmed"] != true {
        pending.push("confirm_requirements".to_owned());
    }
    for row in review["checks"].as_array_mut().ok_or("需求测量结果缺失")? {
        let key = row["key"].as_str().ok_or("无效指标")?.to_owned();
        let domain = row["domain"].as_str().ok_or("无效需求")?.to_owned();
        let required = row["state"] == "required";
        let outcome = match key.as_str() {
            "total" => {
                if let Some(q) = proof.and_then(|e| e.quote.as_ref()) {
                    let ok = check_quote(q, row, archive)?;
                    row["actual"] = json!(q);
                    Some(ok)
                } else {
                    None
                }
            }
            "note" => {
                if let Some(r) = proof.and_then(|e| e.reviews.get(&domain)) {
                    if r.reviewer.trim().is_empty() || r.source.trim().is_empty() {
                        return Err("人工复核须有复核人和证据出处".into());
                    }
                    row["actual"] = json!(r);
                    Some(r.accepted)
                } else {
                    None
                }
            }
            _ => None,
        };
        if let Some(ok) = outcome {
            row["status"] = json!(if ok {
                "PASS"
            } else if required {
                "HOLD"
            } else {
                "WARNING"
            });
        }
        let id = format!("{domain}.{key}");
        match row["status"].as_str() {
            Some("PASS") => {}
            _ if !required => warnings.push(id),
            Some("PENDING") => pending.push(id),
            _ => failed.push(id),
        }
    }
    review["passed"] = json!(failed.is_empty() && pending.is_empty());
    review["pending"] = json!(pending);
    review["blockers"] = json!(failed);
    review["warnings"] = json!(warnings);
    review["status"] = json!(if review["passed"] != true {
        "HOLD"
    } else if !warnings.is_empty() {
        "WARNING"
    } else {
        "PASS"
    });
    Ok(Some(review))
}

pub(super) fn check_documents(
    req: &super::Request,
    sch: &Value,
    pcb: &Value,
) -> Result<(), String> {
    for doc in [sch, pcb] {
        if let Some(stored) = doc["data"].get("design_brief") {
            let actual = req
                .policy
                .get("brief")
                .ok_or("工程已保存设计需求，请将其纳入 policy.brief")?;
            if inspect(stored)?["sha256"] != inspect(actual)?["sha256"] {
                return Err("已保存的需求与冻结计划不符，请核对图纸和计划版本".into());
            }
        }
    }
    Ok(())
}

pub(super) fn apply(
    req: &super::Request,
    requirement_review: Option<Value>,
    report: &mut Value,
    inputs: &mut Value,
) -> Result<(), String> {
    if let Some(review) = requirement_review {
        inputs["requirement_review_sha256"] = json!(hash(&review)?);
        if let Some(proof) = &req.requirement_evidence {
            inputs["requirement_evidence_sha256"] = json!(hash(&json!(proof))?);
        }
        report["stages"]["design_requirements"] = review["status"].clone();
        if review["passed"] != true {
            report["passed"] = json!(false);
            report["status"] = json!("HOLD");
            report["blockers"]
                .as_array_mut()
                .unwrap()
                .push(json!("design_requirements"));
        } else if report["passed"] == true && review["status"] == "WARNING" {
            report["status"] = json!("WARNING");
        }
        report["requirement_review"] = review;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_binds_actual_archive_and_does_not_round_fractions() {
        let target = json!({"target":{"quantity":9,"currency":"EUR","total":70.13}});
        let mut quote = Quote {
            source: "fixture".into(),
            quantity: 9,
            currency: "EUR".into(),
            total: json!(70.13),
            archive_sha256: Some("original".into()),
        };
        assert_eq!(check_quote(&quote, &target, &json!("original")), Ok(true));
        assert!(check_quote(&quote, &target, &json!("edited")).is_err());
        quote.total = json!(70.131);
        assert!(check_quote(&quote, &target, &json!("original")).is_err());
        quote.total = json!(70.14);
        assert_eq!(check_quote(&quote, &target, &json!("original")), Ok(false));
    }
}
