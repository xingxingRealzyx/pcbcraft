//! Opt-in design screening. Never promote estimated drivers to qualified data.
use super::{Document, Value, json, measure};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::design::workflow) struct Envelope {
    source_tolerance_pct: u8,
    load_tolerance_pct: u8,
}

impl Envelope {
    pub(in crate::design::workflow) fn validate(&self, cases: &[Value]) -> Result<(), String> {
        if [self.source_tolerance_pct, self.load_tolerance_pct]
            .iter()
            .any(|x| !(1..100).contains(x))
        {
            return Err("驱动及负载上下偏差须为 1–99 的整数百分比".into());
        }
        let mut estimated = false;
        for c in cases {
            let p = &c["params"];
            if p["mode"] != "si" || p.get("driver_model").is_some() {
                continue;
            }
            estimated = true;
            if [
                "source_ohm",
                "load_pf",
                "load_ohm",
                "rise_ns",
                "step_v",
                "max_overshoot_pct",
            ]
            .iter()
            .any(|k| !p[*k].as_f64().is_some_and(|v| v > 0.))
                || (p["negative_net"].is_string() && !p["max_skew_ps"].is_number())
            {
                return Err(
                    "边界仿真须显式指定正值驱动阻抗、电压、上升时间、负载与过冲及差分时差限值"
                        .into(),
                );
            }
        }
        if !estimated {
            return Err("缺少使用估计源的显式 SI 工况".into());
        }
        Ok(())
    }
}

fn acceptable(r: &Value) -> bool {
    let v = &r["verdict"];
    let plane = &r["reference_analysis"];
    r["status"] == "satisfied"
        && r["driver"]["kind"] == "estimated"
        && r["driver"]["defaults"] == json!([])
        && v["level"] == "WARNING"
        && v["action"] == "review"
        && v["nominal_passed"] == true
        && v["skew_exceeded"] == false
        && v["overshoot_exceeded"] == false
        && v["require_overshoot"] == false
        && v["unmodeled_branches"] == false
        && v["receiver"].is_null()
        && matches!(plane["status"].as_str(), Some("stable" | "uncertain"))
        && plane["alternative_failed"] == false
        && (plane["alternative"].is_null() || plane["alternative"]["passed"] == true)
}

pub(super) fn solve(
    doc: &Document,
    case: &Value,
    bounds: Option<&Envelope>,
) -> Result<Value, String> {
    let mut nominal = measure(doc, case)?;
    let Some(b) = bounds else { return Ok(nominal) };
    if nominal["mode"] != "si" || case["params"].get("driver_model").is_some() {
        return Ok(nominal);
    }
    let mut pass = acceptable(&nominal);
    let mut corners = Vec::new();
    for source in [-1., 1.] {
        for load in [-1., 1.] {
            let mut trial = case.clone();
            let p = &mut trial["params"];
            for (key, sign, pct) in [
                ("source_ohm", source, b.source_tolerance_pct),
                ("load_pf", load, b.load_tolerance_pct),
                ("branch_load_pf", load, b.load_tolerance_pct),
            ] {
                if let Some(v) = p[key].as_f64() {
                    p[key] = json!(v * (1. + sign * f64::from(pct) / 100.));
                }
            }
            let r = measure(doc, &trial)?;
            let ok = acceptable(&r);
            pass &= ok;
            corners.push(json!({"source_ohm":trial["params"]["source_ohm"],"load_pf":trial["params"]["load_pf"],
                "branch_load_pf":trial["params"]["branch_load_pf"],"passed":ok,"metrics":r["metrics"],
                "reference_status":r["reference_analysis"]["status"],"alternative_failed":r["reference_analysis"]["alternative_failed"],"alternative":r["reference_analysis"]["alternative"],
                "verdict":r["verdict"]}));
        }
    }
    nominal["envelope"] = json!({"passed":pass,"nominal_decision":nominal["decision"],
        "evidence":"estimated","production_qualified":false,"bounds":b,"corners":corners});
    if pass {
        nominal["decision"] = json!("satisfied");
        nominal["action"] = json!("verify_driver_before_production");
    } else if nominal["decision"] == "warning" {
        nominal["decision"] = json!("failed");
        nominal["action"] = json!("review_envelope");
    }
    Ok(nominal)
}
