//! Compare fresh measurements. A candidate provides a project, never a score.
use super::{Request, verify};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Candidate {
    name: String,
    requirement_evidence: Option<super::requirements::Evidence>,
    path: String,
    evidence_dir: Option<String>,
    expected_evidence_sha256: Option<String>,
}

fn lost_evidence(original: &Value, candidate: &Value) -> Vec<Value> {
    super::rows(&original["simulations"])
        .iter()
        .filter(|a| {
            let next = super::rows(&candidate["simulations"])
                .iter()
                .find(|b| b["name"] == a["name"])
                .map_or(&Value::Null, |b| &b["verdict"]);
            let prior = &a["verdict"];
            prior["qualified"] == true && next["qualified"] != true
                || prior["receiver"]["qualified"] == true && next["receiver"]["qualified"] != true
        })
        .map(|a| a["name"].clone())
        .collect()
}

fn choose(rows: &[Value]) -> Option<&Value> {
    let optimizations = |row: &Value| {
        super::rows(&row["simulations"])
            .iter()
            .filter(|c| c["action"] == "optimize")
            .count()
    };
    let rank = |row: &Value| {
        (
            std::cmp::Reverse(optimizations(row)),
            std::cmp::Reverse(super::rows(&row["requirement_review"]["warnings"]).len()),
            row["aesthetic_score"].as_u64(),
        )
    };
    let mut winner = None;
    for (index, row) in rows.iter().enumerate() {
        if row["passed"] != true || !super::rows(&row["lost_qualified_cases"]).is_empty() {
            continue;
        }
        if index == 0 && optimizations(row) == 0 {
            return Some(row);
        }
        // Sufficient remains the default. Only a real reduction in confirmed
        // misses can displace an otherwise acceptable original.
        if index > 0 && rows[0]["passed"] == true && optimizations(row) >= optimizations(&rows[0]) {
            continue;
        }
        if winner.is_none_or(|old| rank(row) > rank(old)) {
            winner = Some(row);
        }
    }
    winner
}

pub(super) fn run(mut req: Request, plan: &Value, digest: &str) -> Result<Value, String> {
    let candidates = req.candidates.take().ok_or("缺少候选工程")?;
    if req.path.is_some()
        || req.evidence_dir.is_some()
        || req.previous_manifest.is_some()
        || !(2..=32).contains(&candidates.len())
    {
        return Err("compare 需要 2–32 个独立工程，第一项为原板，路径和证据随候选提供".into());
    }
    let mut names = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut rows = vec![];
    for c in candidates {
        if c.name.trim().is_empty()
            || !names.insert(c.name.trim().to_string())
            || !paths.insert(
                Path::new(&c.path)
                    .canonicalize()
                    .map_err(|e| e.to_string())?,
            )
            || c.evidence_dir
                .as_deref()
                .is_some_and(|s| s.trim().is_empty())
            || c.evidence_dir.is_some() != c.expected_evidence_sha256.is_some()
        {
            return Err("各方案须有不同名称及工程路径，射频目录应附证据指纹".into());
        }
        req.requirement_evidence = c.requirement_evidence;
        if req.requirement_evidence.is_some() && req.policy.get("brief").is_none() {
            return Err("候选报价缺少 policy.brief".into());
        }
        req.path = Some(c.path);
        req.evidence_dir = c.evidence_dir;
        req.expected_evidence_sha256 = c.expected_evidence_sha256;
        let result = verify(&req, plan, digest, false, false)?;
        rows.push(json!({
            "name":c.name,"passed":result["passed"],"status":result["status"],
            "simulation_warnings":result["simulation_warnings"],"fingerprint":result["fingerprint"],
            "board_sha256":result["inputs"]["board_sha256"],"blockers":result["blockers"],
            "requirement_review":result["requirement_review"],"stages":result["stages"],"missing_coverage":result["obligations"]["missing_coverage"],
            "rf":result["rf"],"antenna":result["antenna"],"aesthetic_score":result["baseline"]["aesthetics"]["score"],
            "acceptance":result["baseline"]["acceptance"],"geometry":result["baseline"]["metrics"],
            "simulations":result["baseline"]["simulation"]["cases"]
        }));
    }
    let (original, rest) = rows.split_first_mut().ok_or("缺少基准工程")?;
    for candidate in rest {
        candidate["lost_qualified_cases"] = json!(lost_evidence(original, candidate));
    }
    let winner = choose(&rows);
    Ok(
        json!({"format":"pcbcraft.project-comparison/1","plan_sha256":digest,
        "recommended":winner.map(|r|&r["name"]),"status":winner.map_or("HOLD", |r|r["status"].as_str().unwrap_or("HOLD")),
        "retained_baseline":winner.is_some_and(|r|r["name"]==rows[0]["name"]),"candidates":rows}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_a_sufficient_board_or_pick_the_best_eligible_layout() {
        let mut options = vec![
            json!({"passed":true,"aesthetic_score":7800}),
            json!({"passed":true,"aesthetic_score":8200}),
            json!({"passed":true,"aesthetic_score":9000}),
            json!({"passed":false,"aesthetic_score":9990}),
        ];
        assert_eq!(choose(&options), Some(&options[0]));
        options[0]["simulations"] = json!([{"action":"review"}]);
        assert_eq!(choose(&options), Some(&options[0]));
        options[0]["simulations"] = json!([{"action":"optimize"}]);
        assert_eq!(choose(&options), Some(&options[2]));
        options[0]["passed"] = json!(false);
        assert_eq!(choose(&options), Some(&options[2]));
        options[2]["requirement_review"] = json!({"warnings":["cost.total"]});
        assert_eq!(choose(&options), Some(&options[1]));
        options[2]["requirement_review"] = json!({"warnings":[]});
        assert!(choose(&options[3..]).is_none());
        options[0]["simulations"] = json!([{"name":"io","verdict":{"qualified":true}}]);
        options[2]["simulations"] = json!([{"name":"io","verdict":{"qualified":false}},
           {"name":"other","verdict":{"qualified":true}}]);
        options[2]["lost_qualified_cases"] = json!(lost_evidence(&options[0], &options[2]));
        assert_eq!(options[2]["lost_qualified_cases"], json!(["io"]));
        assert_eq!(choose(&options), Some(&options[1]));
    }
}
