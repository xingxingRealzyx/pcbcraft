//! Saved, read-back repair rounds. Never export or edit the source.
use super::{DesignSession, Value, hash, json, linked_documents, passed, project, rows, satisfied};
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::Path};

pub(super) fn design_lock(sch: &Value, pcb: &Value, nets: &Value) -> Result<String, String> {
    let mut terminals = Vec::new();
    for net in rows(&nets["nets"]) {
        for p in rows(&net["pins"]) {
            terminals.push((
                &net["name"],
                &p["reference"],
                &p["pin"],
                &p["electrical_type"],
            ));
        }
    }
    terminals.sort_by_cached_key(|t| json!(t).to_string());
    let data = &pcb["data"];
    let mut fixed: Vec<_> = rows(&data["objects"])
        .iter()
        .filter(|o| {
            o["locked"] == true
                || matches!(o["type"].as_str(), Some("outline" | "cutout" | "keepout"))
        })
        .collect();
    fixed.sort_by_key(|o| o["id"].as_str());
    let population: BTreeMap<_, _> = rows(&sch["data"]["objects"])
        .iter()
        .filter(|o| o["type"] == "component")
        .map(|o| {
            (
                o["name"].as_str().unwrap_or_default(),
                (&o["model_key"], &o["value"], &o["dnp"]),
            )
        })
        .collect();
    hash(&json!([
        sch["data"]["design_id"],
        data["design_id"],
        data["rules"],
        data["layers"],
        data["board_thickness_nm"],
        fixed,
        terminals,
        population
    ]))
}
fn cases(report: &Value) -> &[Value] {
    rows(&report["baseline"]["simulation"]["cases"])
}

pub(super) fn guidance(report: &Value) -> Value {
    if passed(report) {
        return json!({"state":"accepted","next":"project.publish","requires_repair":false});
    }
    let mut queue = Vec::new();
    for (group, action) in [
        (
            &[
                "plan",
                "design_requirements",
                "parts",
                "requirements",
                "schematic",
                "applications",
                "stackup",
                "routing_rules",
            ][..],
            "correct_design_inputs",
        ),
        (
            &["routing", "layout_drc", "routing_quality", "copper_pour"],
            "repair_layout_and_refill",
        ),
        (&["coverage"], "complete_cases"),
        (&["si", "pi", "emc", "thermal"], "resolve_simulation"),
        (
            &[
                "antenna_design",
                "antenna_conditions",
                "rf_validation",
                "rf_evidence",
            ],
            "rerun_emcraft",
        ),
        (&["acceptance", "fabrication"], "recheck_release"),
    ] {
        let held: Vec<_> = group
            .iter()
            .filter(|k| report["stages"][**k] == "HOLD")
            .collect();
        if !held.is_empty() {
            queue.push(json!({"action":action,"stages":held}));
        }
    }
    let pending: Vec<_> = cases(report)
        .iter()
        .filter(|c| c["advisory"] != true && !satisfied(c))
        .map(|c| {
            json!({"name":c["name"],"mode":c["mode"],"decision":c["decision"],
            "metrics":c["metrics"],"reasons":c["verdict"]["reasons"]})
        })
        .collect();
    json!({"state":"repair_required","next":"project.iterate","requires_repair":true,"queue":queue,
        "routing":report["baseline"]["routing_quality"]["by_code"],"simulation":pending,
        "missing_coverage":report["obligations"]["missing_coverage"]})
}

fn defects(report: &Value) -> BTreeMap<String, usize> {
    let mut map = BTreeMap::new();
    for key in [
        "airwires",
        "mismatched_pins",
        "missing_or_disconnected_nets",
    ] {
        map.insert(key.to_owned(), rows(&report[key]).len());
    }
    for domain in ["erc", "baseline"] {
        for d in rows(&report[domain]["diagnostics"])
            .iter()
            .filter(|d| d["severity"] != "info")
        {
            *map.entry(format!("{domain}/{}/{}", d["code"], d["severity"]))
                .or_default() += 1;
        }
    }
    map.insert(
        "coverage".into(),
        rows(&report["obligations"]["missing_coverage"]).len(),
    );
    map
}

fn compare_metrics(name: &Value, a: &Value, b: &Value) -> Result<bool, String> {
    let mut gain = false;
    for m in rows(&a["metrics"]) {
        let n = rows(&b["metrics"])
            .iter()
            .find(|n| n["key"] == m["key"] && n["limit"] == m["limit"])
            .ok_or_else(|| format!("lost measurement {name}"))?;
        if m["status"] == "satisfied" && n["status"] != "satisfied" {
            return Err(format!("new violation {name}"));
        }
        if m["status"] != "satisfied" {
            gain |= n["status"] == "satisfied";
            if let (Some(before), Some(after)) = (m["value"].as_f64(), n["value"].as_f64()) {
                if after > before && n["status"] != "satisfied" {
                    return Err(format!("worse violation {name}"));
                }
                gain |= after < before;
            }
        }
    }
    Ok(gain)
}

// Newly lost checks are not offset by unrelated improvements.
fn improves(old: &Value, new: &Value) -> Result<bool, String> {
    for key in ["design_lock_sha256", "library"] {
        if old["inputs"][key] != new["inputs"][key] {
            return Err(format!("changed {key}"));
        }
    }
    if old["plan_sha256"] != new["plan_sha256"]
        || ["board", "sheet"]
            .iter()
            .any(|k| old["parts"][*k]["part_lock"] != new["parts"][*k]["part_lock"])
    {
        return Err("changed frozen plan or parts".into());
    }
    let mut gain = false;
    for (key, status) in old["stages"].as_object().ok_or("missing stages")? {
        if status == "PASS" && new["stages"][key] != "PASS" {
            return Err(format!("lost stage {key}"));
        }
        gain |= status == "HOLD" && new["stages"][key] == "PASS";
    }
    if old["baseline"]["acceptance"]["visual_ok"] == true
        && new["baseline"]["acceptance"]["visual_ok"] != true
    {
        return Err("lost visual target".into());
    }
    if old["baseline"]["acceptance"]["visual_ok"] == false {
        gain |= new["baseline"]["aesthetics"]["score"].as_u64()
            > old["baseline"]["aesthetics"]["score"].as_u64();
    }
    for key in ["blockers", "pending"] {
        let before = rows(&old["requirement_review"][key]);
        let after = rows(&new["requirement_review"][key]);
        if after.iter().any(|v| !before.contains(v)) {
            return Err(format!("new requirement {key}"));
        }
        gain |= before.len() > after.len();
    }
    let before = defects(old);
    let after = defects(new);
    for (key, count) in &after {
        if *count > before.get(key).copied().unwrap_or(0) {
            return Err(format!("more {key}"));
        }
    }
    gain |= before
        .iter()
        .any(|(k, n)| *n > after.get(k).copied().unwrap_or(0));
    for a in cases(old).iter().filter(|c| c["advisory"] != true) {
        let name = &a["name"];
        let b = cases(new)
            .iter()
            .find(|b| b["name"] == *name && b["mode"] == a["mode"] && b["advisory"] != true)
            .ok_or_else(|| format!("lost case {name}"))?;
        if (satisfied(a) && !satisfied(b))
            || ["/verdict/qualified", "/verdict/receiver/qualified"]
                .iter()
                .any(|k| a.pointer(k) == Some(&Value::Bool(true)) && b.pointer(k) != a.pointer(k))
        {
            return Err(format!("lost proof {name}"));
        }
        gain |= !satisfied(a) && satisfied(b);
        gain |= compare_metrics(name, a, b)?;
        for prior in rows(&a["envelope"]["corners"]) {
            let next = rows(&b["envelope"]["corners"])
                .iter()
                .find(|n| {
                    ["source_ohm", "load_pf", "branch_load_pf"]
                        .iter()
                        .all(|k| prior[*k] == n[*k])
                })
                .ok_or_else(|| format!("lost SI corner {name}"))?;
            if prior["passed"] == true && next["passed"] != true {
                return Err(format!("lost passing SI corner {name}"));
            }
            gain |= prior["passed"] != true && next["passed"] == true;
            gain |= compare_metrics(name, prior, next)?;
        }
    }
    Ok(gain || passed(new))
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Attempt {
    Cleanup {},
    Search {},
    Candidate {
        path: String,
        requirement_evidence: Option<Value>,
        evidence_dir: Option<String>,
        expected_evidence_sha256: Option<String>,
    },
}

fn apply(attempt: Attempt, base: &Value, path: &Path) -> Result<Value, String> {
    let mut params = base.clone();
    // Geometry-bound proof never follows a board to a new revision.
    for k in [
        "requirement_evidence",
        "evidence_dir",
        "expected_evidence_sha256",
    ] {
        params.as_object_mut().unwrap().remove(k);
    }
    if let Attempt::Candidate {
        path,
        requirement_evidence,
        evidence_dir,
        expected_evidence_sha256,
    } = attempt
    {
        params["path"] = json!(path);
        params["requirement_evidence"] = json!(requirement_evidence);
        params["evidence_dir"] = json!(evidence_dir);
        params["expected_evidence_sha256"] = json!(expected_evidence_sha256);
        return Ok(params);
    }
    let mut s = DesignSession::default();
    let ws = project::request(&mut s, "project.open", &json!({"path":base["path"]}))?;
    let (_, pcb) = linked_documents(&ws)?;
    let id = &pcb["id"];
    if matches!(attempt, Attempt::Cleanup {}) {
        s.request("board.cleanup", json!({"document_id":id,"preview":false}))?;
    } else {
        let steps = base["policy"]["max_iterations"]
            .as_u64()
            .unwrap_or(12)
            .min(12);
        let task=s.request("task.auto",json!({"document_id":id,"objective":base["objective"],"policy":base["policy"],"steps":steps,"review":true}))?;
        if task["recommended_id"].is_null() {
            return Err("no reviewed candidate".into());
        }
        s.request("task.adopt",json!({"document_id":id,"task_id":task["task_id"],"candidate_id":task["recommended_id"],
            "expected_revision":task["revision"],"expected_fingerprint":task["review_fingerprint"]}))?;
    }
    s.request("board.pour", json!({"document_id":id,"preview":false}))?;
    project::request(&mut s, "project.save", &json!({"path":path,"all":true}))?;
    params["path"] = json!(path);
    Ok(params)
}

fn log(work: &Path, index: usize, r: &Value) -> Result<Value, String> {
    let file = work.join(format!("review-{index:02}.json"));
    serde_json::to_writer(fs::File::create_new(&file).map_err(|e| e.to_string())?, r)
        .map_err(|e| e.to_string())?;
    Ok(
        json!({"round":index,"review":file,"fingerprint":r["fingerprint"],"status":r["status"],
        "blockers":r["blockers"],"defects":defects(r)}),
    )
}

fn check_workspace(params: &Value, work: &Path) -> Result<(), String> {
    let root = fs::canonicalize(params["path"].as_str().ok_or("缺少工程路径")?)
        .map_err(|e| e.to_string())?;
    let parent = work
        .parent()
        .filter(|v| !v.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if work.exists()
        || fs::canonicalize(parent)
            .map_err(|e| e.to_string())?
            .starts_with(root)
    {
        return Err("工作目录必须在源工程之外且尚不存在".into());
    }
    Ok(())
}

fn repairable(report: &Value) -> bool {
    [
        "layout_drc",
        "routing",
        "routing_quality",
        "copper_pour",
        "si",
        "pi",
        "emc",
        "thermal",
        "acceptance",
    ]
    .iter()
    .any(|key| report["stages"][*key] == "HOLD")
}

pub(super) fn run(mut params: Value) -> Result<Value, String> {
    if !params["expected_plan_sha256"].is_string() {
        return Err("迭代必须指定冻结的计划指纹".into());
    }
    let limit = params["policy"]["max_iterations"]
        .as_u64()
        .unwrap_or(12)
        .min(32) as usize;
    let options = params.as_object_mut().ok_or("无效参数")?;
    let folder = options.remove("work_dir").ok_or("须指定新的工作目录")?;
    let work = Path::new(folder.as_str().ok_or("无效工作目录")?);
    let auto = options.get("attempts").is_none();
    let attempts: Vec<Attempt> = if let Some(v) = options.remove("attempts") {
        serde_json::from_value(v).map_err(|e| format!("迭代策略无效 {e}"))?
    } else {
        vec![Attempt::Cleanup {}, Attempt::Search {}]
            .into_iter()
            .take(limit)
            .collect()
    };
    if attempts.is_empty() || attempts.len() > limit {
        return Err("修复轮数超出冻结预算或为空".into());
    }
    check_workspace(&params, work)?;
    let mut best = super::run("project.verify", params.clone())?;
    fs::create_dir(work).map_err(|e| e.to_string())?;
    let mut history = vec![log(work, 0, &best)?];
    let mut retained = 0;
    let mut queue = std::collections::VecDeque::from(attempts);
    let mut checkpoint = 0;
    while let Some(attempt) = queue.pop_front() {
        if passed(&best) || history.len() > limit {
            break;
        }
        let index = history.len();
        // A new layout can make a previous repair feasible. Retry the
        // built-ins only after a measured gain in the preceding cycle.
        if auto && !repairable(&best) {
            break;
        }
        let kind = match &attempt {
            Attempt::Cleanup {} => "cleanup",
            Attempt::Search {} => "search",
            Attempt::Candidate { .. } => "candidate",
        };
        let result =
            apply(attempt, &params, &work.join(format!("trial-{index:02}"))).and_then(|p| {
                let r = super::run("project.verify", p.clone())?;
                Ok((p, r))
            });
        let mut entry = match result {
            Ok((p, r)) => {
                let mut entry = log(work, index, &r)?;
                match improves(&best, &r) {
                    Ok(true) => {
                        retained = index;
                        params = p;
                        best = r;
                        entry["decision"] = json!("retain");
                    }
                    other => {
                        entry["decision"] = json!("rollback");
                        entry["reason"] = json!(
                            other
                                .err()
                                .unwrap_or_else(|| "no measurable progress".into())
                        );
                    }
                }
                entry
            }
            Err(e) => json!({"round":index,"decision":"rollback","reason":e}),
        };
        entry["kind"] = json!(kind);
        history.push(entry);
        if auto && queue.is_empty() && retained > checkpoint {
            checkpoint = retained;
            queue.extend([Attempt::Cleanup {}, Attempt::Search {}]);
        }
    }
    let ok = passed(&best);
    Ok(
        json!({"format":"pcbcraft.project-iteration/1","passed":ok,"status":best["status"],
        "blockers":best["blockers"],"iteration":best["iteration"],"plan_sha256":best["plan_sha256"],
        "fingerprint":best["fingerprint"],"retained_round":retained,"history":history,
        "release_scope":best["release_scope"],"physical_validation":best["physical_validation"],
        "si_evidence":best["si_evidence"],"antenna_warning":best["antenna"]["warning"],
        "advisories":cases(&best).iter().filter(|c|c["advisory"]==true).collect::<Vec<_>>(),
        "verified_path":if ok {params["path"].clone()} else {Value::Null},
        "stop":if ok {"accepted"}else if history.len()==limit+1 {"budget_exhausted"}else{"new_strategy_required"}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_when_an_additional_corner_fails_inside_an_already_failed_case() {
        let a = json!({"stages":{"si":"HOLD"},"baseline":{"simulation":{"cases":[
            {"name":"clk","mode":"si","envelope":{"corners":[{"source_ohm":42,"load_pf":3,"passed":true},
            {"source_ohm":50,"load_pf":3,"passed":false}]}}]}}});
        let mut b = a.clone();
        b["baseline"]["simulation"]["cases"][0]["envelope"]["corners"][0]["passed"] = json!(false);
        assert!(improves(&a, &b).is_err());
        assert_eq!(improves(&b, &a), Ok(true));
    }
}
