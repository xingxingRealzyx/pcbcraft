//! A saved-project gate. Never relies on an agent-supplied verdict or a previous solve.
use crate::project;
use pcb_session::design::{DesignSession, stackup, validate_task_policy, verification_obligations};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

mod antenna;
mod compare;
mod emcraft;
mod iteration;
mod requirements;
mod rf;
mod rf_model;
#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    path: Option<String>,
    expected_plan_sha256: Option<String>,
    #[serde(default)]
    required_pins: BTreeMap<String, String>,
    objective: String,
    layer_count: usize,
    required_nets: Vec<String>,
    policy: Value,
    routing_rules: Option<Value>,
    manufacturing: Option<Value>,
    previous_manifest: Option<String>,
    requirement_evidence: Option<requirements::Evidence>,
    #[serde(default)]
    rf_cases: Vec<rf::Case>,
    #[serde(default)]
    antenna_designs: Vec<Value>,
    antenna_acceptance: Option<antenna::Acceptance>,
    antenna_dir: Option<String>,
    expected_antenna_sha256: Option<String>,
    candidates: Option<Vec<compare::Candidate>>,
    evidence_dir: Option<String>,
    expected_evidence_sha256: Option<String>,
    #[serde(default)]
    exempt_layers: BTreeMap<String, String>,
    expected_fingerprint: Option<String>,
    destination: Option<String>,
}

fn hash(value: &Value) -> Result<String, String> {
    let mut hash = Sha256::new();
    serde_json::to_writer(&mut hash, value).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", hash.finalize()))
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

fn requirements(req: &Request) -> Result<Value, String> {
    validate_task_policy(&req.policy)?;
    let names = stackup::canonical(req.layer_count);
    let copper = &req.policy["copper_pour"];
    let layers = copper["layers"]
        .as_object()
        .ok_or("必须显式指定 policy.copper_pour.layers")?;
    if req.objective.trim().is_empty()
        || req.required_nets.is_empty()
        || req.required_nets.iter().any(|n| n.trim().is_empty())
        || !(2..=64).contains(&req.layer_count)
        || req.layer_count % 2 != 0
        || req.policy.get("goal").is_some_and(|v| v != "sufficient")
        || copper["required"] != true
        || copper["remove_islands"] != true
        || copper["max_floating_islands"] != 0
        || copper["refill_after_routing"] != true
        || copper["require_ground_stitching"] != true
    {
        return Err(
            "工程验收需要目标、偶数层数、必需网络、sufficient、重铺、去孤岛、零浮铜及地缝合".into(),
        );
    }
    if (!rows(&req.policy["differential_pairs"]).is_empty()
        || rows(&req.policy["simulations"])
            .iter()
            .any(|v| v["params"]["mode"] == "si" && v["params"]["negative_net"].is_string()))
        && copper["require_reference_continuity"] != true
    {
        return Err("差分板必须显式检查参考面连续性".into());
    }
    if layers.is_empty()
        || layers.keys().any(|key| !names.contains(key))
        || req.exempt_layers.iter().any(|(name, why)| {
            why.trim().is_empty() || layers.contains_key(name) || !names.contains(name)
        })
        || names
            .iter()
            .any(|n| !layers.contains_key(n) && !req.exempt_layers.contains_key(n))
    {
        return Err("每个铜层都需要覆铜要求或非空的 exempt_layers 豁免理由，不能重复".into());
    }
    if req
        .required_pins
        .iter()
        .any(|(pin, net)| pin.trim().is_empty() || !req.required_nets.contains(net))
    {
        return Err("required_pins 的物理焊盘名不能为空且其网络必须在 required_nets 中".into());
    }
    let mut plan = json!({"objective":req.objective,"layer_count":req.layer_count,"required_nets":req.required_nets,
        "required_pins":req.required_pins,"policy":req.policy,"exempt_layers":req.exempt_layers});
    if let Some(rules) = &req.routing_rules {
        pcb_session::design::validate_routing_rules(rules, req.layer_count)?;
        if rules.as_object().is_none_or(serde_json::Map::is_empty) {
            return Err("冻结的 routing_rules 不可为空".into());
        }
        plan["routing_rules"] = rules.clone();
    }
    if let Some(options) = &req.manufacturing {
        pcb_session::design::validate_manufacturing(options)?;
        plan["manufacturing"] = options.clone();
    }
    // Keep the original digest for pre-existing plans without external cases.
    if !req.antenna_designs.is_empty() {
        antenna::validate(&req.antenna_designs, Some(req))?;
        plan["antenna_designs"] = json!(req.antenna_designs);
    }
    if let Some(policy) = &req.antenna_acceptance {
        if req.antenna_designs.is_empty() {
            return Err("天线验收策略需要对应的设计工况".into());
        }
        plan["antenna_acceptance"] = json!(policy);
    }
    if !req.rf_cases.is_empty() {
        plan["rf_cases"] = rf::cases(req)?;
    }
    Ok(plan)
}

const MODES: [(&str, &str); 4] = [
    ("si", "max_overshoot_pct"),
    ("pi", "max_drop_mv"),
    ("emc", "max_field_ut"),
    ("thermal", "max_temp_c"),
];

fn planned(policy: &Value, mode: &str, limit: &str) -> bool {
    let scenarios: Vec<_> = rows(&policy["simulations"])
        .iter()
        .map(|case| &case["params"])
        .filter(|p| p["mode"] == mode)
        .collect();
    !scenarios.is_empty()
        && scenarios.iter().all(|p| {
            p[limit].is_number()
                && (mode != "si" || p.get("negative_net").is_none() || p["max_skew_ps"].is_number())
        })
}

pub fn run(method: &str, mut params: Value) -> Result<Value, String> {
    if method == "project.iterate" {
        return iteration::run(params);
    }
    antenna::expand(&mut params)?;
    if method == "project.antenna" {
        return antenna::run(params);
    }
    if params.get("manufacturing").is_some_and(Value::is_null) {
        return Err("manufacturing 须为制造配置对象".into());
    }
    if params.get("routing_rules").is_some_and(Value::is_null) {
        return Err("routing_rules 须为完整规则对象".into());
    }
    let req: Request = serde_json::from_value(params).map_err(|e| format!("验收参数无效，{e}"))?;
    if req.antenna_dir.is_some() != req.expected_antenna_sha256.is_some()
        || req.antenna_dir.as_deref().is_some_and(|s| {
            s.trim().is_empty() || matches!(method, "project.plan" | "project.simulate")
        })
    {
        return Err("请在复核时一起提供 antenna_dir 和 expected_antenna_sha256".into());
    }
    let publish = method == "project.publish";
    let compare = method == "project.compare";
    if compare != req.candidates.is_some() {
        return Err("只有 project.compare 接受并要求 candidates".into());
    }
    let simulate = method == "project.simulate";
    if req
        .evidence_dir
        .as_deref()
        .is_some_and(|s| s.trim().is_empty())
        || (req.expected_evidence_sha256.is_some() && req.evidence_dir.is_none())
        || (simulate
            && (req.evidence_dir.is_none()
                || req.expected_evidence_sha256.is_some()
                || req.previous_manifest.is_some()))
    {
        return Err("射频采集需要新 evidence_dir，核验时可指定 expected_evidence_sha256".into());
    }
    if !publish && (req.destination.is_some() || req.expected_fingerprint.is_some()) {
        return Err("验收预检不接受发布参数".into());
    }
    if req.requirement_evidence.is_some() && (simulate || compare || method == "project.plan") {
        return Err("需求证据仅随复核、发布或独立候选提交".into());
    }
    let plan = requirements(&req)?;
    let intake = requirements::plan(&req)?;
    let plan_sha256 = hash(&plan)?;
    if method == "project.plan" {
        if req.path.is_some()
            || req.evidence_dir.is_some()
            || req.expected_plan_sha256.is_some()
            || req.previous_manifest.is_some()
        {
            return Err("制定计划不使用已有工程或指纹".into());
        }
        for (mode, limit) in MODES {
            if mode == "thermal" && req.policy["thermal_advisory"] == true {
                continue;
            }
            if !planned(&req.policy, mode, limit) {
                return Err(format!(
                    "请配置 {mode} 工况及显式硬限值 {limit}，差分 SI 还需 max_skew_ps"
                ));
            }
        }
        let scope = verification_obligations(&plan, None, None);
        let missing = rf::uncovered(&scope, &plan);
        let pending = !missing.is_empty() || !rows(&scope["missing_coverage"]).is_empty();
        let mut result = json!({"format":"pcbcraft.project-plan/1","plan":plan,"plan_sha256":plan_sha256,
            "status":"PLANNED","obligations":scope,"missing_antenna_designs":missing,
            "coverage":if pending {"INCOMPLETE"} else {"PLANNED"}});
        if let Some(intake) = intake {
            if intake["ready"] != true {
                result["status"] = json!("DRAFT");
                result["coverage"] = json!("INCOMPLETE");
            }
            result["requirement_review"] = intake;
        }
        return Ok(result);
    }
    if req
        .expected_plan_sha256
        .as_ref()
        .is_some_and(|expected| expected != &plan_sha256)
        || (publish || simulate || compare) && req.expected_plan_sha256.is_none()
    {
        return Err("HOLD · 工程要求或验收策略与原计划指纹不符".into());
    }
    if compare {
        return compare::run(req, &plan, &plan_sha256);
    }
    verify(&req, &plan, &plan_sha256, publish, simulate)
}

struct Evidence<'a> {
    task: &'a Value,
    pcb: &'a Value,
    nets: &'a Value,
    erc: &'a Value,
    eco: &'a Value,
    conn: &'a Value,
    stack: &'a Value,
    preview: &'a Value,
    parts: &'a Value,
    scope: &'a Value,
    rf: &'a Value,
    antenna: &'a Value,
}

fn release_request(req: &Request, mut export: Value) -> Value {
    export["format"] = json!("release");
    export["block_warnings"] = json!(true);
    export["preview"] = json!(true);
    if let Some(options) = &req.manufacturing {
        export["manufacturing"] = options.clone();
    }
    if let Some(previous) = &req.previous_manifest {
        export["previous_manifest"] = json!(previous);
    }
    export
}

fn unmodeled_heat_sources(baseline: &Value) -> Value {
    json!(
        rows(&baseline["simulation"]["cases"])
            .iter()
            .filter(|c| c["mode"] == "thermal" && !rows(&c["unmodeled"]).is_empty())
            .map(|c| json!({"case":c["name"],"references":c["unmodeled"]}))
            .collect::<Vec<_>>()
    )
}

fn linked_documents(ws: &Value) -> Result<(&Value, &Value), String> {
    let docs = rows(&ws["documents"]);
    let member = |kind: &str| {
        docs.iter()
            .find(|d| d["kind"] == kind)
            .ok_or("工程需含一份 PCB 和一张关联原理图")
    };
    let sch = member("sch")?;
    let pcb = member("pcb")?;
    if docs.len() != 2 || pcb["data"]["source_sheet"] != sch["data"]["design_id"] {
        return Err("目前仅支持一板一图的关联工程，多图工程需单独复核".into());
    }
    Ok((sch, pcb))
}

fn baseline_task(s: &mut DesignSession, board: &Value, req: &Request) -> Result<Value, String> {
    let mut start = board.clone();
    start["objective"] = json!(req.objective);
    start["policy"] = req.policy.clone();
    let task = s.request("task.create", start)?;
    let mut cancel = board.clone();
    cancel["task_id"] = task["task_id"].clone();
    s.request("task.cancel", cancel)?;
    Ok(task)
}

fn mark_antenna_task(scope: &mut Value, antenna: &Value) {
    if let Some(tasks) = scope["tasks"].as_array_mut() {
        for task in tasks.iter_mut().filter(|t| t["id"] == "antenna") {
            task["status"] = antenna["status"].clone();
        }
    }
}

fn application_checks(
    s: &mut DesignSession,
    sch: &Value,
    pcb: &Value,
    sheet: &Value,
    board: &Value,
) -> Result<Option<(Value, Value)>, String> {
    let application_audits =
        if sch["data"].get("applications").is_some() || pcb["data"].get("applications").is_some() {
            Some((
                s.request("application.audit", sheet.clone())?,
                s.request("application.audit", board.clone())?,
            ))
        } else {
            None
        };
    Ok(application_audits)
}

fn apply_application_checks(
    application_audits: Option<(Value, Value)>,
    report: &mut Value,
    inputs: &mut Value,
) -> Result<(), String> {
    if let Some((sheet_apps, board_apps)) = application_audits {
        let bindings = |apps: &Value| {
            rows(&apps["items"])
                .iter()
                .map(|a| a["binding"].clone())
                .collect::<Vec<_>>()
        };
        let pass = sheet_apps["passed"] == true
            && board_apps["passed"] == true
            && bindings(&sheet_apps) == bindings(&board_apps)
            && bindings(&sheet_apps).iter().all(Value::is_string);
        report["applications"] = json!({"sheet":sheet_apps,"board":board_apps,"passed":pass});
        inputs["applications_sha256"] = json!(hash(&report["applications"])?);
        report["stages"]["applications"] = json!(if pass { "PASS" } else { "HOLD" });
        if !pass {
            report["passed"] = json!(false);
            report["status"] = json!("HOLD");
            report["blockers"]
                .as_array_mut()
                .unwrap()
                .push(json!("applications"));
        }
    }
    Ok(())
}

fn verify(
    req: &Request,
    plan: &Value,
    plan_sha256: &str,
    publish: bool,
    simulate: bool,
) -> Result<Value, String> {
    let path = req
        .path
        .as_deref()
        .filter(|p| !p.trim().is_empty())
        .ok_or("缺少工程目录 path")?;
    let mut s = DesignSession::default();
    let ws = project::request(&mut s, "project.open", &json!({"path":path}))?;
    let (sch, pcb) = linked_documents(&ws)?;
    requirements::check_documents(req, sch, pcb)?;
    let mut scope = verification_obligations(plan, Some(sch), Some(pcb));
    let rf = rf::review(req, plan, plan_sha256, sch, pcb, &scope, simulate)?;
    rf::update_task(&mut scope, &rf);
    if simulate {
        return Ok(
            json!({"format":"pcbcraft.project-simulation/1","plan_sha256":plan_sha256,
            "obligations":scope, "recorded":rf["recorded"], "rf":rf}),
        );
    }
    let antenna = antenna::review(req, plan, pcb, &scope)?;
    mark_antenna_task(&mut scope, &antenna);
    let board = json!({"document_id":pcb["id"],"expected_revision":pcb["revision"]});
    let sheet = json!({"document_id":sch["id"],"expected_revision":sch["revision"]});
    let stack = s.request("board.stackup", board.clone())?;
    if !rows(&pcb["data"]["rules"]["differential_pairs"]).is_empty()
        && req.policy["copper_pour"]["require_reference_continuity"] != true
    {
        return Err("差分板必须显式检查参考面连续性".into());
    }
    let erc = s.request("sheet.erc", sheet.clone())?;
    let nets = s.request("sheet.netlist", sheet.clone())?;
    let parts = json!({"sheet":s.request("parts.audit",sheet.clone())?,
                     "board":s.request("parts.audit",board.clone())?});
    let application_audits = application_checks(&mut s, sch, pcb, &sheet, &board)?;
    let mut link = sheet;
    link["board_id"] = pcb["id"].clone();
    let eco = s.request("sheet.eco", link)?;
    let conn = s.request("board.connectivity", board.clone())?;
    let routing_plan = s.request("board.routing_plan", board.clone())?;
    let task = baseline_task(&mut s, &board, req)?;
    let export = release_request(req, board);
    let preview = s.request("board.export", export.clone())?;
    let requirement_review = requirements::verify(req, plan_sha256, &task, &preview)?;
    let mut report = assess(
        req,
        &Evidence {
            task: &task,
            pcb,
            nets: &nets,
            erc: &erc,
            eco: &eco,
            conn: &conn,
            stack: &stack,
            preview: &preview,
            parts: &parts,
            scope: &scope,
            rf: &rf,
            antenna: &antenna,
        },
    );
    let baseline = &task["baseline"];
    // Omit transient tab IDs, but cover documents, requirements, all solver
    // inputs, and each output file digest. The native export also pins its own preview.
    let mut inputs = json!({"plan":plan,"library":parts["sheet"]["library"],
        "effective_policy":task["policy"],"sheet_sha256":hash(&sch["data"])?,
        "board_sha256":task["source_sha256"],"sheet_revision":sch["revision"],"board_revision":pcb["revision"]});
    inputs["design_lock_sha256"] = iteration::design_lock(sch, pcb, &nets)?.into();
    if let Some(comparison) = preview["manifest"].get("comparison") {
        inputs["comparison"] = comparison.clone();
    }
    if let Some(mfg) = preview["manifest"].get("manufacturing") {
        inputs["manufacturing_sha256"] = json!(hash(mfg)?);
    }
    inputs["obligations_sha256"] = json!(hash(&scope)?);
    inputs["rf_evidence_sha256"] = rf["evidence_sha256"].clone();
    report["obligations"] = scope;
    inputs["antenna_evidence_sha256"] = antenna["evidence_sha256"].clone();
    record_scope(&mut report, req, baseline, antenna, rf);
    requirements::apply(req, requirement_review, &mut report, &mut inputs)?;
    apply_application_checks(application_audits, &mut report, &mut inputs)?;
    let fingerprint = hash(&json!([
        inputs,
        baseline["simulation"],
        baseline["copper_pour"],
        baseline["acceptance"],
        preview["manifest"]["items"]
    ]))?;
    // Optional package dissipation is not an acceptance budget. The
    // underlying case still has to solve and meet every explicit limit.
    report["unmodeled_heat_sources"] = unmodeled_heat_sources(baseline);
    report["parts"] = parts;
    report["inputs"] = inputs;
    report["routing_plan"] = routing_plan;
    report["next_stage"] = report["blockers"][0].clone();
    report["fingerprint"] = json!(fingerprint);
    report["plan_sha256"] = json!(plan_sha256);
    report["iteration"] = iteration::guidance(&report);
    if publish {
        publish_report(&mut s, req, &mut report, export, &preview)?;
    }
    Ok(report)
}

fn record_scope(report: &mut Value, req: &Request, baseline: &Value, antenna: Value, rf: Value) {
    if antenna["required"] == true || rf["required"] == true {
        report["release_scope"] = json!("PROTOTYPE_ONLY");
        report["physical_validation"] = json!("UNMEASURED");
    }
    if req.policy["si_envelope"].is_object() {
        report["release_scope"] = json!("PROTOTYPE_ONLY");
        report["si_evidence"] = json!({"kind":"estimated_envelope","production_qualified":false,
            "bounds":req.policy["si_envelope"],"cases":rows(&baseline["simulation"]["cases"]).iter().filter(|r|r["envelope"].is_object()).count()});
    }
    report["antenna"] = antenna;
    report["rf"] = rf;
}

fn publish_report(
    s: &mut DesignSession,
    req: &Request,
    report: &mut Value,
    mut export: Value,
    preview: &Value,
) -> Result<(), String> {
    if !passed(report)
        || req.expected_fingerprint.is_none()
        || req.expected_fingerprint.as_deref() != report["fingerprint"].as_str()
    {
        return Err(format!(
            "HOLD · 需通过验收并匹配最新指纹。未通过的阶段 {}",
            report["blockers"]
        ));
    }
    export["preview"] = json!(false);
    export["preview_sha256"] = preview["preview_sha256"].clone();
    export["path"] = json!(req.destination.as_ref().ok_or("缺少 destination")?);
    report["files"] = s.request("board.export", export)?["files"].take();
    Ok(())
}

// A review or an optimization opportunity is useful in an exploration task.
// Neither is evidence that the operating point met the delivery target.
fn satisfied(case: &Value) -> bool {
    let metrics = rows(&case["metrics"]);
    case["status"] == "satisfied"
        && case["decision"] == "satisfied"
        && !metrics.is_empty()
        && metrics.iter().all(|m| m["status"] == "satisfied")
        && (case["mode"] != "si"
            || (case["envelope"]["passed"] == true
                && case["envelope"]["production_qualified"] == false
                && case["action"] == "verify_driver_before_production"
                && case["driver"]["kind"] == "estimated"
                && case["verdict"]["qualified"] == false
                && case["verdict"]["nominal_passed"] == true
                && rows(&case["envelope"]["corners"]).len() == 4
                && rows(&case["envelope"]["corners"])
                    .iter()
                    .all(|r| r["passed"] == true))
            || (case["verdict"]["level"] == "PASS"
                && case["verdict"]["qualified"] == true
                && case["action"] == "none"))
}

fn simulation_checks(task: &Value, scope: &Value, mut check: impl FnMut(&str, bool)) {
    let sim = &task["baseline"]["simulation"];
    let explicit = rows(&task["policy"]["simulations"]);
    for (mode, limit) in MODES {
        if mode == "thermal" && task["policy"]["thermal_advisory"] == true {
            continue;
        }
        let names = explicit
            .iter()
            .filter(|c| c["params"]["mode"] == mode)
            .map(|c| &c["name"]);
        let results: Vec<_> = rows(&sim["cases"])
            .iter()
            .filter(|c| c["mode"] == mode)
            .collect();
        let missing = rows(&scope["tasks"]).iter().any(|item| {
            item["required"] == true
                && item["status"] == "MISSING"
                && rows(&item["checks"]).iter().any(|check| check == mode)
        });
        check(
            mode,
            !missing
                && planned(&task["policy"], mode, limit)
                && names.eq(results.iter().map(|c| &c["name"]))
                && results.into_iter().all(|r| {
                    satisfied(r)
                        && (r.get("envelope").is_none()
                            || task["policy"]["si_envelope"].is_object()
                                && task["policy"]["si_envelope"] == r["envelope"]["bounds"])
                }),
        );
    }
}

fn rule_changes(expected: &Value, actual: &Value) -> Vec<Value> {
    let mut keys = std::collections::BTreeSet::new();
    for value in [expected, actual] {
        if let Some(m) = value.as_object() {
            keys.extend(m.keys());
        }
    }
    keys.into_iter()
        .filter(|key| expected.get(*key) != actual.get(*key))
        .map(|key| {
            let change = match (expected.get(key), actual.get(key)) {
                (_, None) => "removed",
                (None, _) => "added",
                _ => "modified",
            };
            json!({"field":key,"change":change,"expected":expected[key],"actual":actual[key]})
        })
        .collect()
}

fn probe_matches(pcb: &Value, nets: &Value, pad: &str, net: &str) -> bool {
    if nets["test_points"].get(pad).is_none_or(|v| v != net) {
        return false;
    }
    let mut pads = rows(&pcb["data"]["objects"])
        .iter()
        .filter(|o| o["type"] == "pad" && o["name"] == pad);
    pads.next().is_some_and(|o| {
        o["net"] == net
            && o["parent"].is_null()
            && o["test_point"] == true
            && o["mount"] == "smd"
            && o["mask"] == true
            && o["paste"] == false
            && matches!(o["layer"].as_str(), Some("F.Cu" | "B.Cu"))
            && ["w", "h"]
                .iter()
                .all(|k| o[*k].as_u64().is_some_and(|v| v > 0))
    }) && pads.next().is_none()
}

fn mismatched_pins<'a>(
    req: &'a Request,
    pcb: &Value,
    nets: &Value,
) -> Vec<(&'a String, &'a String)> {
    req.required_pins
        .iter()
        .filter(|(pad, net)| {
            !probe_matches(pcb, nets, pad, net)
                && !rows(&pcb["data"]["objects"]).iter().any(|o| {
                    o["type"] == "pad"
                        && o["name"] == pad.as_str()
                        && o["net"] == net.as_str()
                        && o["parent"].is_string()
                        && nets["test_points"].get(pad.as_str()).is_none()
                })
        })
        .collect()
}

fn missing_nets<'a>(req: &'a Request, pcb: &Value, nets: &Value, conn: &Value) -> Vec<&'a String> {
    req.required_nets
        .iter()
        .filter(|n| {
            !rows(&nets["nets"]).iter().any(|v| {
                v["name"] == n.as_str()
                    && (rows(&v["pins"]).len() >= 2
                        || (rows(&v["pins"]).len() == 1
                            && req
                                .required_pins
                                .iter()
                                .any(|(pad, net)| net == *n && probe_matches(pcb, nets, pad, net))))
            }) || !rows(&conn["nets"])
                .iter()
                .any(|v| v["name"] == n.as_str() && v["component_count"] == 1)
        })
        .collect()
}

fn simulation_warnings(baseline: &Value) -> Vec<Value> {
    rows(&baseline["simulation"]["cases"])
        .iter()
        .filter(|c| c["mode"] == "si" && c["decision"] == "warning")
        .map(|c| {
            json!({"case":c["name"],"level":"WARNING","reasons":c["verdict"]["reasons"],
            "action":c["action"],"receiver":c["verdict"]["receiver"],
            "nominal_status":c["status"],"metrics":c["metrics"],
            "reference_status":c["reference_analysis"]["status"],"driver":c["driver"]["kind"]})
        })
        .collect()
}

fn verification_checks(
    task: &Value,
    scope: &Value,
    antenna: &Value,
    rf: &Value,
    mut check: impl FnMut(&str, bool),
) {
    simulation_checks(task, scope, &mut check);
    check(
        "coverage",
        rows(&scope["missing_coverage"]).is_empty() && rows(&antenna["missing_designs"]).is_empty(),
    );
    if antenna["required"] == true {
        check("antenna_design", antenna["ready_for_layout"] == true);
        check("antenna_conditions", antenna["conditions_passed"] == true);
    }
    if rf["required"] == true {
        check("rf_evidence", rf["recorded"] == true);
        check("rf_validation", rf["validated"] == true);
    }
}

fn passed(report: &Value) -> bool {
    report["passed"] == true && report["status"] == "PASS" && report["blockers"] == json!([])
}

// ERC and DRC valid only mean "no errors". Require the actual diagnostic
// records too, even if a separate manufacturing preview is already clean.
fn clean(report: &Value) -> bool {
    report["valid"] == true
        && report["diagnostics"]
            .as_array()
            .is_some_and(|items| items.iter().all(|issue| issue["severity"] == "info"))
}

fn task_satisfied(baseline: &Value) -> bool {
    baseline["acceptance"]["satisfied"] == true
        && baseline["acceptance"]["status"] == "satisfied"
        && baseline["acceptance"]["requires_review"] == false
        && baseline["acceptance"]["blockers"] == json!([])
        && baseline["acceptance"]["geometric_pairs"] == json!([])
        && baseline["simulation"]["inferred"] == false
        && baseline["simulation"]["status"] == "satisfied"
        && baseline["simulation"]["decision"] == "satisfied"
}

fn assess(req: &Request, evidence: &Evidence<'_>) -> Value {
    let Evidence {
        task,
        pcb,
        nets,
        erc,
        eco,
        conn,
        stack,
        preview,
        parts,
        scope,
        rf,
        antenna,
    } = evidence;
    let baseline = &task["baseline"];

    let missing = missing_nets(req, pcb, nets, conn);
    let mismatched_pins = mismatched_pins(req, pcb, nets);
    let mut blockers = vec![];
    let mut stages = json!({});
    let mut check = |name: &str, ok: bool| {
        stages[name] = json!(if ok { "PASS" } else { "HOLD" });
        if !ok {
            blockers.push(name.to_owned());
        }
    };
    check("plan", req.expected_plan_sha256.is_some());
    check(
        "parts",
        parts["sheet"]["part_lock"].is_object()
            && parts["sheet"]["part_lock"] == parts["board"]["part_lock"]
            && parts["sheet"]["library"] == parts["board"]["library"],
    );
    let current = &pcb["data"]["rules"];
    let changes = check_rules(req, current, baseline, &mut check);
    check(
        "requirements",
        missing.is_empty() && mismatched_pins.is_empty(),
    );
    check(
        "schematic",
        clean(erc)
            && erc["pin_count"].as_u64().unwrap_or(0) > 0
            && nets["valid"] == true
            && eco["changes"] == json!([])
            && eco["warnings"] == json!([]),
    );
    check(
        "stackup",
        stack["layer_count"] == req.layer_count
            && stack["board_thickness_nm"].as_u64().unwrap_or(0) > 0,
    );
    check(
        "layout_drc",
        clean(baseline) && baseline["pair_checks_complete"] == true,
    );
    check(
        "routing_quality",
        baseline["routing_quality"]["passed"] == true,
    );
    check(
        "routing",
        conn["complete"] == true
            && conn["fully_connected"] == true
            && conn["unconnected_count"] == 0,
    );
    check(
        "copper_pour",
        baseline["copper_pour"]["passed"] == true
            && (rows(&baseline["pair_analysis"]).is_empty()
                || baseline["copper_pour"]["reference_passed"] == true),
    );
    verification_checks(task, scope, antenna, rf, &mut check);
    check("acceptance", task_satisfied(baseline));
    check(
        "fabrication",
        preview["ready"] == true && preview["manifest"]["board_sha256"] == task["source_sha256"],
    );

    let warnings = simulation_warnings(baseline);
    if task["policy"]["thermal_advisory"] == true {
        stages["thermal"] = json!("ADVISORY");
    }
    let passed = blockers.is_empty();
    let status = if passed { "PASS" } else { "HOLD" };
    json!({
        "format":"pcbcraft.project-verification/1", "passed":passed,
        "status":status, "stages":stages, "blockers":blockers, "simulation_warnings":warnings,
        "rule_lock":{"status":match &changes{None=>"NOT_CONFIGURED",Some(d) if d.is_empty()=>"PASS",Some(_)=>"HOLD"},"changes":changes},
        "exemptions":{"layers":req.exempt_layers,"style":current["routing_style"]["waivers"]},
        "missing_or_disconnected_nets":missing,"mismatched_pins":mismatched_pins,
        "erc":erc,"eco":eco,"stackup":stack,"airwires":conn["airwires"],
        "baseline":baseline,"fabrication":preview["manifest"]
    })
}

fn check_rules(
    req: &Request,
    current: &Value,
    baseline: &Value,
    check: &mut impl FnMut(&str, bool),
) -> Option<Vec<Value>> {
    // Legacy plans without routing intent remain usable. New grouped, style or
    // bypass constraints require a frozen snapshot on both verify and publish.
    let changes = req
        .routing_rules
        .as_ref()
        .map(|rules| rule_changes(rules, current))
        .or_else(|| {
            [
                "routing_groups",
                "decoupling",
                "clock_nets",
                "routing_style",
                "routing_quality",
            ]
            .iter()
            .any(|key| current.get(key).is_some())
            .then(|| vec![json!({"key":"routing_rules","reason":"未在原计划中冻结布线约束"})])
        });
    if let Some(delta) = &changes {
        check("routing_rules", delta.is_empty());
    }
    for key in ["routing_groups", "decoupling"] {
        if !rows(&current[key]).is_empty() {
            check(
                key,
                rows(&baseline[key]).len() == rows(&current[key]).len()
                    && rows(&baseline[key]).iter().all(|v| v["status"] == "pass"),
            );
        }
    }
    changes
}

#[cfg(test)]
mod application_tests {
    use super::{apply_application_checks, json};
    #[test]
    fn saved_design_requires_the_same_application_on_both_sides() {
        let audit = |binding, passed| json!({"items":[{"binding":binding}],"passed":passed});
        let baseline = json!({"passed":true,"status":"PASS","stages":{},"blockers":[]});
        let mut original = baseline.clone();
        let mut inputs = json!({});
        apply_application_checks(None, &mut original, &mut inputs).unwrap();
        assert_eq!(original, baseline);
        assert_eq!(inputs, json!({}));
        for (key, passed, expected) in [
            ("one", true, true),
            ("two", true, false),
            ("one", false, false),
        ] {
            let mut report = baseline.clone();
            apply_application_checks(
                Some((audit("one", true), audit(key, passed))),
                &mut report,
                &mut inputs,
            )
            .unwrap();
            assert_eq!(report["passed"], expected);
            assert_eq!(report["applications"]["passed"], expected);
            assert_eq!(report["blockers"].as_array().unwrap().is_empty(), expected);
            assert!(inputs["applications_sha256"].is_string());
        }
    }
}
