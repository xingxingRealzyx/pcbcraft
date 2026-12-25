//! Standalone radiator design. The only dependencies are its declared geometry,
//! stack, feed and performance window. Layout is checked later, independently.
use super::{
    Request, emcraft, hash,
    rf::{
        self,
        bundle::{self, Source},
    },
    rows,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeSet, fs, path::Path};

mod model;
pub(super) use model::sweep::expand;
mod placement;

#[derive(serde::Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Acceptance {
    DualGridDesign,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Study {
    antenna_acceptance: Option<Acceptance>,
    antenna_designs: Vec<Value>,
    antenna_dir: String,
    expected_antenna_sha256: Option<String>,
    #[serde(default)]
    mesh_only: bool,
    #[serde(default)]
    origin_nm: [i64; 2],
}

pub(super) fn validate(designs: &[Value], req: Option<&Request>) -> Result<(), String> {
    if !(1..=16).contains(&designs.len()) {
        return Err("每次可设计 1–16 组天线".into());
    }
    let mut nets = BTreeSet::new();
    let mut total = 0;
    for d in designs {
        model::validate(d)?;
        rf::design_window(d)?;
        let n = d["net"].as_str().ok_or("缺少天线网络")?;
        total += rows(&d["candidates"]).len();
        if !nets.insert(n) || total > 32 {
            return Err("天线馈电网络不可重复，每次最多 32 个方案".into());
        }
        if let Some(req) = req {
            if !req.required_nets.iter().any(|known| known == n)
                || !req
                    .required_nets
                    .iter()
                    .any(|known| d["ground_net"] == *known)
                || rows(&d["layers"]).len() != req.layer_count
            {
                return Err("天线的馈电、参考地及层数须和冻结计划相符".into());
            }
        }
    }
    Ok(())
}

fn cases(designs: &[Value]) -> Vec<Value> {
    designs
        .iter()
        .flat_map(|d| {
            rows(&d["candidates"]).iter().map(|candidate| {
                let mut case = d.clone();
                case["candidates"] = json!([candidate]);
                case
            })
        })
        .collect()
}

pub(super) fn export(case: &Value) -> Result<(Value, Value), String> {
    let c = &case["candidates"][0];
    let project = model::build(case, c)?;
    Ok((
        project,
        json!({"scope":"antenna_design","candidate":c["name"],"net":case["net"],
        "limitations":["基板按外接矩形建模，参考地采用扣除天线净空的平面","未建模其余布线、封装、连接器实体、外壳与线缆"]}),
    ))
}

fn input(designs: &[Value]) -> Result<Value, String> {
    Ok(json!({"format":"pcbcraft.antenna-input/1","designs_sha256":hash(&json!(designs))?}))
}

fn mesh(dir: &Path, cases: &[Value], input: &Value) -> Result<Value, String> {
    let (exe, digest) = bundle::solver()?;
    fs::create_dir(dir).map_err(|e| format!("网格预检需要全新目录，{e}"))?;
    let mut previews = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let (mut project, notes) = export(case)?;
        let name = format!("case-{}.emcraft", i + 1);
        let sha = bundle::write(&dir.join(&name), &project)?;
        let mut levels = vec![project["mesh"].clone()];
        if let Some(level) = emcraft::previous(&project["mesh"])? {
            levels.push(json!(level));
        }
        let mut grids = vec![];
        for level in levels {
            project["mesh"] = level.clone();
            let entry = match emcraft::diagnose(&exe, &project) {
                Ok(diag) => {
                    let path = format!(
                        "case-{}.{}.mesh.json",
                        i + 1,
                        level.as_str().unwrap_or_default()
                    );
                    bundle::write(&dir.join(&path), &diag)?;
                    json!({"mesh":level,"grid":diag["grid"],"steps":diag["steps"],"geometry":diag["geometry"],"path":path})
                }
                Err(error) => json!({"mesh":level,"error":error}),
            };
            grids.push(entry);
        }
        let geometry_ok = grids.iter().all(|g| g["geometry"]["pass"] == true);
        previews.push(json!({"geometry_ok":geometry_ok,"model":name,"model_sha256":sha,"assumptions":notes,"levels":grids}));
    }
    Ok(
        json!({"format":"pcbcraft.antenna-mesh/1","input":input,"solver_sha256":digest,"status":"MESH_ONLY","cases":previews}),
    )
}

pub(super) fn run(params: Value) -> Result<Value, String> {
    let study: Study =
        serde_json::from_value(params).map_err(|e| format!("天线设计参数无效，{e}"))?;
    if study.origin_nm.iter().any(|x| x.unsigned_abs() > 1 << 46) {
        return Err("板框原点超出允许范围".into());
    }
    if study.antenna_dir.trim().is_empty() {
        return Err("缺少 antenna_dir".into());
    }
    validate(&study.antenna_designs, None)?;
    let cases = cases(&study.antenna_designs);
    let input = input(&study.antenna_designs)?;
    let dir = Path::new(&study.antenna_dir);
    if study.mesh_only {
        if study.expected_antenna_sha256.is_some() {
            return Err("网格预检不采信已有证据".into());
        }
        return mesh(dir, &cases, &input);
    }
    let report = if let Some(digest) = study.expected_antenna_sha256 {
        bundle::check(dir, &input, Source::Antenna, &cases, Some(&digest))
            .map_err(|(status, reason)| format!("{status} · {reason}"))?
    } else {
        bundle::collect(dir, &input, Source::Antenna, &cases)?
    };
    let mut result = assessment(report, None, study.antenna_acceptance.is_some());
    if result["ready_for_layout"] == true {
        result["placement"] = placement::proposal(rows(&result["layout"]), study.origin_nm);
    }
    Ok(result)
}

// The sampled limits and suitability for handoff are different decisions.
// A single reliable mesh can inform further exploration but cannot select a layout.
fn limits_met(m: &Value, c: &Value) -> bool {
    m["worst_s11_db"]
        .as_f64()
        .zip(c["max_s11_db"].as_f64())
        .is_some_and(|(v, limit)| v <= limit)
        && [
            ("efficiency_pct", "min_efficiency_pct"),
            ("peak_gain_dbi", "min_peak_gain_dbi"),
        ]
        .iter()
        .all(|(metric, target)| {
            c[*target]
                .as_f64()
                .is_none_or(|limit| m[*metric].as_f64().is_some_and(|v| v >= limit))
        })
}

#[cfg(test)]
fn summarize(report: Value, pcb: Option<&Value>) -> Value {
    assessment(report, pcb, false)
}

fn assessment(mut report: Value, pcb: Option<&Value>, dual: bool) -> Value {
    let mut complete = true;
    let mut matches = true;
    let mut selected = BTreeSet::new();
    let mut pending = BTreeSet::new();
    let mut layouts = vec![];
    let mut options = vec![];
    for result in rows(&report["cases"]) {
        let case = &result["config"];
        let candidate = &case["candidates"][0];
        let net = case["net"].as_str().unwrap_or_default();
        let decision = if dual {
            &result["assessment"]["dual_grid"]["passed"]
        } else {
            &result["assessment"]["design_passed"]
        };
        let qualified = result["recorded"] == true && decision == true;
        complete &= result["recorded"] == true;
        pending.insert(net);
        let pick = qualified && selected.insert(net);
        let mismatch = pcb.and_then(|board| model::check(board, case, candidate).err());
        if pick {
            matches &= mismatch.is_none();
            layouts.push(case.clone());
        }
        let assessment = &result["assessment"];
        let metrics = &assessment["metrics"];
        let exploratory = metrics["field_reliable"] == true && result["recorded"] == true;
        let meets = exploratory.then(|| limits_met(metrics, case));
        options.push(json!({"net":net,"usable_for_exploration":exploratory,"sampled_targets_met":meets,"candidate":candidate["name"],"eligible":qualified,"selected":pick,
            "matches_layout":pcb.map(|_|mismatch.is_none()),"mismatch":mismatch,
            "action":result["assessment"]["guidance"]["action"],"metrics":result["assessment"]["metrics"],"error":result["error"]}));
    }
    let ready = complete && !pending.is_empty() && pending == selected;
    let status = if !complete {
        "INCOMPLETE"
    } else if !ready {
        "NO_ELIGIBLE_DESIGN"
    } else if !matches {
        "CONDITIONS_CHANGED"
    } else if pcb.is_none() {
        "READY_FOR_LAYOUT"
    } else {
        "PASS"
    };
    report["status"] = json!(status);
    report["required"] = json!(true);
    if dual {
        report["acceptance"] = json!("dual_grid_design");
        report["production_qualified"] = json!(false);
        if rows(&report["cases"])
            .iter()
            .any(|c| c["assessment"]["metrics"]["mesh_convergence"] != true)
        {
            report["warning"] =
                json!("相邻网格尚未证明空间收敛。双网格带内结果仅供设计筛查，量产前须实测。");
        }
    }
    report["options"] = json!(options);
    report["ready_for_layout"] = json!(ready);
    report["conditions_passed"] = json!(pcb.map(|_| ready && matches));
    report["layout"] = if ready { json!(layouts) } else { json!([]) };
    report["physical_validation"] = json!("UNMEASURED");
    report["model_notes"] = json!([
        "相对板框左下角给出原生几何。馈线沿 X 时将整个求解模型绕 Z 正转 90° 以对齐端口",
        "统一采用顶层铜厚。方柱短接需核对真实接地过孔及网络连接"
    ]);
    report["next"] = json!(match status {
        "INCOMPLETE" => "修复未完成的建模或求解后重新比较",
        "NO_ELIGIBLE_DESIGN" => "逐项查看数值诊断，数值可靠时调整辐射体或馈点，重新比较",
        "CONDITIONS_CHANGED" => "恢复设计条件，或按实际条件重做受影响的天线设计",
        "READY_FOR_LAYOUT" => "按 layout 的馈点、铜线、参考地与各层净空布局",
        _ => "保留已选方案，打样后验证匹配与辐射",
    });
    report
}

pub(super) fn review(
    req: &Request,
    plan: &Value,
    pcb: &Value,
    scope: &Value,
) -> Result<Value, String> {
    let missing = rf::uncovered(scope, plan);
    if !missing.is_empty() {
        return Ok(
            json!({"required":true,"status":"MISSING_DESIGN","missing_designs":missing,"next":"在布局前补充 antenna_designs 并运行 project.antenna"}),
        );
    }
    if req.antenna_designs.is_empty() {
        if req.antenna_dir.is_some() {
            return Err("工程未声明天线设计，不能使用其他工程的天线报告".into());
        }
        return Ok(json!({"required":false,"status":"NOT_APPLICABLE"}));
    }
    let Some(dir) = req.antenna_dir.as_deref() else {
        return Ok(
            json!({"required":true,"status":"MISSING_EVIDENCE","next":"运行 project.antenna 并提交天线证据指纹"}),
        );
    };
    let input = input(&req.antenna_designs)?;
    let cases = cases(&req.antenna_designs);
    match bundle::check(
        Path::new(dir),
        &input,
        Source::Antenna,
        &cases,
        req.expected_antenna_sha256.as_deref(),
    ) {
        Ok(report) => Ok(assessment(
            report,
            Some(pcb),
            req.antenna_acceptance.is_some(),
        )),
        Err((status, reason)) => Ok(
            json!({"required":true,"status":status,"reason":reason,"next":"核对天线模型与证据，必要时重新设计"}),
        ),
    }
}
