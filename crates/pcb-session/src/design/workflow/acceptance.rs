//! A physical failure always disqualifies a candidate. Explicit operating
//! points are checked independently. A successful measurement has zero
//! additional reward for exceeding its target.
use super::{Document, Goal, Policy, Value, aesthetics, copper, evaluate, json, simulation};

fn rows(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

fn constraints(policy: &Policy, report: &Value) -> Vec<String> {
    let mut blockers = vec![];
    if !copper::passes(policy, report) {
        blockers.extend(
            rows(&report["copper_pour"]["blockers"])
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
        if blockers.is_empty() {
            blockers.push("缺少可验证的覆铜证据".into());
        }
    }
    for (key, message) in [
        ("valid", "存在 DRC 错误"),
        ("fully_connected", "连通性不完整"),
        ("pair_checks_complete", "差分几何检查不完整"),
    ] {
        if report[key] != true {
            blockers.push(message.to_owned());
        }
    }
    let quality = &report["routing_quality"];
    if quality["passed"] != true {
        blockers.push(format!(
            "布线质量检查未通过，按诊断代码修复 {}",
            quality["by_code"]
        ));
    }
    blockers
}

fn simulation_feedback(cases: &[Value], report: &mut Value) {
    let mut hotspots = vec![];
    for (scenario, result) in cases.iter().zip(rows(&report["simulation"]["cases"])) {
        // A nominal miss may be advisory only. Conversely a sample-window
        // violation can occur with no overshoot or skew at all.
        if result["advisory"] == true
            || result["decision"] == "satisfied"
            || result["decision"] == "warning" && result["action"] != "optimize"
            || result["decision"] == "unknown" && result["verdict"]["level"] == "UNKNOWN"
        {
            continue;
        }
        let params = &scenario["params"];
        let nets: Vec<_> = ["signal_net", "negative_net", "net"]
            .iter()
            .filter_map(|k| params[k].as_str())
            .collect();
        hotspots.push(json!({"code":"SIMULATION","action":"review_simulation","nets":nets,
            "case":scenario["name"],"status":result["status"],"decision":result["decision"],"si_action":result["action"],
            "metrics":result["metrics"],"message":result["error"],"reasons":result["verdict"]["reasons"]}));
    }
    if let Some(items) = report["hotspots"].as_array_mut() {
        items.splice(..0, hotspots);
    }
}

// An unrelated PI, EMC, thermal or single-ended case says nothing about
// differential skew. Keep the geometric fallback on every untested pair.
fn geometric_pairs<'a>(report: &'a Value, policy: &Policy) -> Vec<&'a str> {
    rows(&report["pair_analysis"])
        .filter_map(|pair| {
            let nets = &pair["nets"];
            let monitored = policy.simulations.iter().any(|case| {
                let p = &case["params"];
                p["mode"] == "si"
                    && p["negative_net"].is_string()
                    && [0, 1].iter().all(|&i| {
                        nets[i]["net"] == p["signal_net"] || nets[i]["net"] == p["negative_net"]
                    })
            });
            let pending = rows(&report["diagnostics"])
                .any(|d| d["pair"] == pair["name"] && unresolved_pair(d));
            (!monitored || pending)
                .then(|| pair["name"].as_str())
                .flatten()
        })
        .collect()
}

// A frozen coverage task binds unique case names to physical endpoint
// pairs in one direction. Coverage alone, inferred cases and a simple
// shortest-path simulation are not substitutes for the measured trees.
fn assess_branches(report: &mut Value, obligations: &Value, sim: &Value, policy: &Policy) {
    for issue in report["diagnostics"].as_array_mut().into_iter().flatten() {
        if issue["code"] != "PAIR_TOPOLOGY" || !issue["si_scope"].is_object() {
            continue;
        }
        issue["si_status"] = json!("required");
        issue["si_cases"] = json!([]);
        let scope = &issue["si_scope"];
        let Some(task) = rows(&obligations["tasks"]).find(|t| {
            t["domain"] == "branched_differential"
                && ["id", "nets", "common_terminal", "terminals"]
                    .iter()
                    .all(|&k| t[k] == scope[k])
        }) else {
            continue;
        };
        if task["status"] != "COVERED" || sim["inferred"] != false {
            continue;
        }
        let (status, names) = simulation::branch_decision(task, &policy.simulations, sim);
        issue["si_status"] = json!(status);
        issue["si_cases"] = json!(names);
    }
}

fn unresolved_pair(d: &Value) -> bool {
    d["code"] == "PAIR_TOPOLOGY"
        && !matches!(d["si_status"].as_str(), Some("satisfied" | "warning"))
}

fn uncertain(report: &Value) -> bool {
    rows(&report["diagnostics"]).any(unresolved_pair)
        || rows(&report["pair_analysis"])
            .flat_map(|p| rows(&p["nets"]))
            .any(|n| {
                let t = &n["return_topology"];
                t["complete"] == false
                    || [
                        "unknown_count",
                        "unknown_gap_nm",
                        "unbridged_count",
                        "plane_gap_nm",
                    ]
                    .iter()
                    .any(|k| t[k].as_i64().is_some_and(|v| v > 0))
            })
}

fn measure_constraints(
    doc: &Document,
    policy: &Policy,
    report: &mut Value,
    art: &Value,
    sim: &Value,
    changes: &Value,
) -> Vec<String> {
    let mut blockers = constraints(policy, report);
    if let Some(brief) = &policy.brief {
        let facts = crate::design::requirements::measure(brief, &doc.file.data, art, sim);
        blockers.extend(
            rows(&facts["blockers"])
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
        report["requirements"] = facts;
    }
    if policy.power_distribution.is_some() {
        let summary = super::distribution::inspect(&doc.file.data, policy, sim, changes);
        blockers.extend(
            rows(&summary["issues"])
                .filter_map(Value::as_str)
                .map(str::to_owned),
        );
        report["power_distribution"] = summary;
    }
    blockers
}

// The inspector owns all status and margin aggregation. Run each case once
// and restore source order so endpoint and hotspot evidence stay aligned.
fn inspect_cases(doc: &Document, policy: &Policy, cases: &[Value]) -> Value {
    let thermal = |case: &Value| case["params"]["mode"] == "thermal";
    if !policy.thermal_advisory
        || !cases.iter().any(thermal)
        || simulation::validate(cases).is_err()
    {
        return simulation::with_envelope(doc, cases, policy.si_envelope.as_ref());
    }
    let (advisory, required): (Vec<_>, Vec<_>) = cases.iter().cloned().partition(thermal);
    let mut sim = simulation::with_envelope(doc, &required, policy.si_envelope.as_ref());
    let mut reference = simulation::inspect(doc, &advisory);
    sim["advisory_count"] = json!(advisory.len());
    let results = sim["cases"].as_array_mut().unwrap();
    let mut readings = reference["cases"].as_array_mut().unwrap().drain(..);
    for (index, case) in cases.iter().enumerate() {
        if thermal(case) {
            let mut reading = readings.next().expect("one reading per validated case");
            reading["advisory"] = json!(true);
            results.insert(index, reading);
        }
    }
    sim
}

pub(super) fn assess(
    doc: &Document,
    policy: &Policy,
    cases: &[Value],
    obligations: &Value,
    report: &mut Value,
    changes: &Value,
) {
    let inferred = policy.simulations.is_empty() && !cases.is_empty();
    let mut sim = inspect_cases(doc, policy, cases);
    sim["inferred"] = json!(inferred);
    if inferred {
        sim["inputs"] = json!(cases);
    }
    let art = aesthetics::inspect(&doc.file.data);
    let mut blockers = measure_constraints(doc, policy, report, &art, &sim, changes);
    let mut reasons = vec![];
    if sim["advisory_count"].as_u64().unwrap_or(0) > 0 {
        reasons.push("热仿真仅供参考，读数保留在工况明细中");
    }
    let visual_ok = policy.aesthetic_target == 0
        || (art["assessed"] == true
            && art["score"]
                .as_i64()
                .is_some_and(|v| v >= i64::from(policy.aesthetic_target) * 100));
    let crossing = report["metrics"]["channel_crossings"].as_u64().unwrap_or(0) > 0;
    assess_branches(report, obligations, &sim, policy);
    let uncertain_path = uncertain(report);
    // Use the source revision's terminal set for every layout candidate.
    let missing: Vec<_> = rows(&obligations["tasks"])
        .filter(|t| {
            t["status"] == "MISSING"
                && matches!(
                    t["domain"].as_str(),
                    Some("branched_signal" | "branched_differential")
                )
        })
        .collect();
    let unresolved = uncertain_path || crossing || !missing.is_empty();
    if !missing.is_empty() {
        reasons.push("多端信号缺少显式支路 SI 工况，请核对收发端点、支路负载和限值");
    }
    if crossing {
        reasons.push("差分通道内有其他网络穿线，需评估绕行或移动器件");
    }
    if uncertain_path {
        reasons.push("回流路径或分支长度仍需单独复核");
    }
    if !visual_ok {
        reasons.push(if art["assessed"] == true {
            "布局观感低于设定目标"
        } else {
            "缺少可评价的布局样本"
        });
    }
    let physical = blockers.is_empty();
    for task in missing {
        blockers.push(format!(
            "缺少支路仿真覆盖 {}",
            task["id"].as_str().unwrap_or_default()
        ));
    }
    let status = if !physical {
        "failed"
    } else if policy.simulations.is_empty() || sim["decision"] == "not_configured" {
        reasons.push(if inferred {
            "自动差分预检仅供参考，需确认端点、负载与限值"
        } else {
            "尚未配置必验仿真工况，仅能比较几何方案"
        });
        "unverified"
    } else {
        match sim["decision"].as_str() {
            Some("satisfied" | "warning") if unresolved => "unverified",
            Some("satisfied" | "warning") if !visual_ok => "improve",
            Some("warning") => {
                reasons.push(if sim["optimization_count"].as_u64().unwrap_or(0) > 0 {
                    "有依据的过冲超出筛查限值，可试算改进方案"
                } else {
                    "SI 工况需要复核驱动、接收端或实际回流"
                });
                "warning"
            }
            Some("satisfied") => {
                reasons.push("必验工况均满足余量目标，布局观感达标");
                "satisfied"
            }
            Some("failed") => {
                blockers.push("仿真超出工况硬限值".into());
                "failed"
            }
            Some("margin") => {
                blockers.push("仿真未超限，仍缺少指定的设计余量".into());
                "margin"
            }
            _ => {
                blockers.push("缺少有效仿真证据，请复核工况".into());
                "unknown"
            }
        }
    };
    report["acceptance"] = json!({"status":status,"satisfied":status=="satisfied","eligible":status=="satisfied","blockers":blockers,
        "physical":physical,"geometric_pairs":geometric_pairs(report,policy),"visual_ok":visual_ok,
        "requires_layout_review":unresolved || report["routing_quality"]["passed"] != true,"requires_review":unresolved || report["routing_quality"]["passed"] != true || sim["decision_counts"]["warning"].as_u64().unwrap_or(0)>0,"reasons":reasons});
    report["simulation"] = sim;
    report["aesthetics"] = art;
    simulation_feedback(cases, report);
}

fn score(r: &Value) -> i64 {
    r["aesthetics"]["score"].as_i64().unwrap_or(0)
}

// Keep reference failures separate from inferred lengths. An SI trace model
// cannot certify a return over a cutout or a missing layer transition.
const RETURN_FIELDS: [&str; 5] = [
    "incomplete_count",
    "unknown_count",
    "unbridged_count",
    "unknown_gap_nm",
    "plane_gap_nm",
];

fn pair_regressions(base: &Value, candidate: &Value) -> Vec<String> {
    let current = evaluate::pair_metrics(candidate);
    let mut regressions: Vec<_> = evaluate::pair_metrics(base)
        .into_iter()
        .filter_map(|(key, before)| {
            let (pair, net, k) = key;
            let after = current.get(&key);
            let tolerance = if k.ends_with("_count") { 0 } else { 2_000 };
            let untested =
                rows(&candidate["acceptance"]["geometric_pairs"]).any(|name| name == pair);
            let loss = untested
                && matches!(k, "trunk_nm" | "length_delta_nm")
                && after.is_some_and(|&v| v - before >= 20_000);
            (after.is_none()
                || loss
                || RETURN_FIELDS.contains(&k)
                    && after.is_some_and(|&v| v > before + tolerance || before == 0 && v > 0))
            .then(|| format!("{pair}:{net}:{k}"))
        })
        .collect();
    // Branching a measured pair may hide a skew violation by suppressing
    // the original length test. Give that change its own blocker.
    for warning in rows(&candidate["diagnostics"]).filter(|d| d["code"] == "PAIR_TOPOLOGY") {
        if !rows(&base["diagnostics"]).any(|d| {
            d["code"] == "PAIR_TOPOLOGY"
                && d["pair"] == warning["pair"]
                && (!unresolved_pair(warning) || unresolved_pair(d))
        }) {
            regressions.push(format!(
                "{} 无法继续验证原差分长度限制",
                warning["pair"].as_str().unwrap_or_default()
            ));
        }
    }
    regressions
}

// An estimated SI result may require better inputs rather than a reroute.
// Pausing exploration for review never grants acceptance.
pub(super) fn stop_exploring(r: &Value) -> bool {
    (r["acceptance"]["satisfied"] == true || r["acceptance"]["status"] == "warning")
        && optimization_count(r) == 0
}

fn optimization_count(report: &Value) -> i64 {
    report["simulation"]["optimization_count"]
        .as_i64()
        .unwrap_or(0)
}

fn nonblocking(r: &Value) -> bool {
    let sim = &r["simulation"];
    matches!(
        sim.get("decision").unwrap_or(&sim["status"]).as_str(),
        Some("satisfied" | "warning")
    )
}

fn rank(r: &Value, policy: &Policy, changes: &Value, appearance: i64) -> Vec<i64> {
    let accept = &r["acceptance"];
    let metric = |k: &str| r["metrics"][k].as_i64().unwrap_or(0);
    let mut result = vec![
        i64::from(accept["physical"] != true),
        i64::from(!policy.simulations.is_empty() && !nonblocking(r)),
        metric("channel_crossings"),
        // Estimated excitations need review even after a gap has been
        // repaired. They must never hide a real layout improvement.
        i64::from(accept["requires_layout_review"] == true),
        // Until the user defines operating points, prefer solutions
        // without extra layer changes or loss of pair matching.
        if policy.simulations.is_empty() {
            metric("via_count")
        } else {
            0
        },
        rows(&r["pair_analysis"])
            .filter(|p| rows(&accept["geometric_pairs"]).any(|name| name == &p["name"]))
            .filter_map(|p| p["length_delta_nm"].as_i64())
            .sum::<i64>()
            / 20_000,
        i64::from(accept["visual_ok"] != true),
        optimization_count(r),
    ];
    if policy.brief.is_some() {
        result
            .push(i64::try_from(rows(&r["requirements"]["warnings"]).count()).unwrap_or(i64::MAX));
    }
    // Inferred cases never confer acceptance or veto a proposal. Use them
    // as guidance when comparing candidates of otherwise equal standing.
    result.push(-appearance.min(i64::from(policy.aesthetic_target) * 100));
    if r["simulation"]["inferred"] == true {
        result.push(i64::from(!nonblocking(r)));
    }
    if policy.power_distribution.is_some() {
        result.push(
            r["power_distribution"]["above_preferred"]
                .as_i64()
                .unwrap_or(0),
        );
        result.push(
            r["power_distribution"]["complexity"]
                .as_i64()
                .unwrap_or(i64::MAX),
        );
    }
    result.extend([
        metric("via_count"),
        metric("bend_count"),
        metric("track_length_nm") / 20_000,
        metric("detour_nm") / 20_000,
    ]);
    if policy.power_distribution.is_some() {
        // Once electrical targets and shape costs tie, keep more ground.
        let ground = rows(&r["power_distribution"]["ground"])
            .filter_map(|g| g["coverage"].as_f64())
            .sum::<f64>();
        result.push(-(ground * 1e6).round() as i64);
    }
    if policy.simulations.is_empty() {
        // Geometric proxy only when there is no user-defined margin.
        result.extend([
            metric("unreferenced_nm") / 20_000,
            metric("uncoupled_nm") / 20_000,
        ]);
    }
    result.extend([
        i64::try_from(rows(&changes["placements"]).count()).unwrap_or(i64::MAX),
        i64::try_from(rows(&changes["nets"]).count()).unwrap_or(i64::MAX),
    ]);
    result
}

fn route_gain(delta: &Value) -> bool {
    ["via_count", "bend_count"]
        .iter()
        .any(|k| delta[k].as_i64().is_some_and(|v| v < 0))
        || [
            "track_length_nm",
            "detour_nm",
            "uncoupled_nm",
            "unreferenced_nm",
            "length_delta_nm",
        ]
        .iter()
        .any(|k| delta[k].as_i64().is_some_and(|v| v <= -20_000))
}

// Keep the trial visible and eligible for geometric comparison, but never
// recommend erasing an available measurement in exchange for prettier lines.
fn lost_screening(base: &Value, next: &Value) -> bool {
    next["simulation"]["inferred"] == true
        && rows(&base["simulation"]["cases"])
            .zip(rows(&next["simulation"]["cases"]))
            .any(|(a, b)| {
                matches!(a["decision"].as_str(), Some("satisfied" | "warning"))
                    && b["decision"] == "failed"
                    || a["status"] != "unknown" && b["status"] == "unknown"
            })
}

fn strict_comparison(
    policy: &Policy,
    next: &Value,
    mut result: Value,
    mut barriers: Vec<Value>,
) -> Value {
    if !copper::passes(policy, next)
        || !barriers.is_empty()
        || !policy.simulations.is_empty() && !nonblocking(next)
    {
        result["eligible"] = json!(false);
        result["improved"] = json!(false);
        let regressions = result["regressions"].as_array_mut().unwrap();
        regressions.append(&mut barriers);
    }
    result
}

pub(super) fn compare(base: &Value, next: &Value, policy: &Policy, changes: &Value) -> Value {
    let result = evaluate::compare(base, next, &Value::Null);
    let acceptance = &next["acceptance"];
    let mut barriers: Vec<Value> = rows(&acceptance["blockers"]).cloned().collect();
    if simulation::lost_qualification(&base["simulation"], &next["simulation"]) {
        barriers.push(json!("候选降低了已有 SI 工况的可信度"));
    }
    let power = changes["power"].is_array();
    if policy.goal == Goal::Optimize && policy.power_distribution.is_none() {
        return strict_comparison(policy, next, result, barriers);
    }
    barriers.extend(
        evaluate::new_crossings(base, next)
            .into_iter()
            .map(Value::String),
    );
    barriers.extend(pair_regressions(base, next).into_iter().map(Value::String));
    let eligible = barriers.is_empty();
    let visual = score(next) - score(base);
    let same_look = visual.abs() <= i64::from(policy.aesthetic_tolerance) * 100;
    let old = rank(base, policy, &Value::Null, score(base));
    let order = rank(
        next,
        policy,
        changes,
        if same_look { score(base) } else { score(next) },
    );
    let mut benefits = vec![];
    let physical = base["acceptance"]["physical"] != true && acceptance["physical"] == true;
    let verified = !policy.simulations.is_empty() && !nonblocking(base) && nonblocking(next);
    let fewer_misses = optimization_count(next) < optimization_count(base);
    let relieved = result["delta"]["channel_crossings"]
        .as_i64()
        .is_some_and(|n| n < 0);
    let resolved = uncertain(base) && !uncertain(next);
    let appearance = (!same_look && visual > 0)
        || (base["acceptance"]["visual_ok"] != true && acceptance["visual_ok"] == true);
    let trim = evaluate::pad_trim_only(base, next);
    let simpler = power
        && next["power_distribution"]["complexity"].as_i64()
            < base["power_distribution"]["complexity"].as_i64();
    let routing = !power && !trim && route_gain(&result["delta"]);
    let screening =
        next["simulation"]["inferred"] == true && nonblocking(next) && !nonblocking(base);
    let lost = lost_screening(base, next);
    let gain = physical
        || verified
        || relieved
        || resolved
        || fewer_misses
        || appearance
        || (same_look && (routing || screening || simpler));
    // When SI is the only reason to reopen an otherwise adequate board,
    // a cosmetic change alone cannot justify adopting the trial.
    let improved = eligible
        && (base["acceptance"]["eligible"] != true && base["acceptance"]["status"] != "warning"
            || fewer_misses
            || (super::distribution::compare_only(policy) && simpler && stop_exploring(next)))
        && order < old
        && gain
        && (!trim || verified || fewer_misses)
        && !lost;
    for (changed, reason) in [
        (simpler, "减少供电线段和铜区边界复杂度"),
        (physical, "修复物理约束"),
        (verified, "解除仿真阻断项"),
        (fewer_misses, "减少有驱动依据的过冲超限工况"),
        (relieved, "减少差分通道穿线"),
        (resolved, "消除回流或拓扑疑点"),
        (appearance, "布局观感改善"),
        (routing, "部分走线指标改善"),
        (screening, "自动预检改善，仍需确认"),
    ] {
        if changed {
            benefits.push(reason);
        }
    }
    let mut costs: Vec<_> = rows(&result["tradeoffs"])
        .chain(rows(&result["regressions"]))
        .cloned()
        .collect();
    costs.retain(|x| !barriers.contains(x));
    if next["power_distribution"]["above_preferred"].as_u64()
        > base["power_distribution"]["above_preferred"].as_u64()
    {
        costs.push(json!("部分主干超过规则首选线宽"));
    }
    if lost {
        costs.push(json!("自动预检失去已有证据或出现新超限，暂不推荐"));
    }
    if visual < 0 && !same_look {
        costs.push(json!("布局观感下降"));
    }
    json!({"eligible":eligible,"improved":improved,"rank":order,"regressions":barriers,
        "improvements":benefits,"tradeoffs":costs,"delta":result["delta"],"aesthetic_delta":visual})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_advisory_is_opt_in_and_respects_project_limits() {
        use super::super::read_policy;
        let strict = read_policy(json!({}), None).unwrap();
        assert!(!strict.thermal_advisory);
        assert!(json!(strict).get("thermal_advisory").is_none());
        let mut raw = json!({"thermal_advisory":true});
        assert_eq!(
            json!(read_policy(raw.clone(), None).unwrap())["thermal_advisory"],
            true
        );
        let brief = json!({"format":"pcbcraft.requirements/1","items":{
            "environment":{"state":"required","max_temp_c":80}
        }});
        let stored = json!({"design_brief":brief});
        assert!(read_policy(raw.clone(), Some(&stored)).is_err());
        raw["brief"] = brief;
        assert!(
            read_policy(raw.clone(), None)
                .unwrap_err()
                .contains("max_temp_c")
        );
        raw["brief"]["items"]["environment"]["state"] = json!("preference");
        assert!(read_policy(raw.clone(), None).is_ok());
        assert!(read_policy(raw, Some(&stored)).is_err());
    }

    #[test]
    fn thermal_advisory_preserves_measurements_without_masking_other_failures() {
        let mut session = crate::design::DesignSession::default();
        session
            .request("document.new", json!({"kind":"pcb"}))
            .unwrap();
        session
            .request("board.outline", json!({"w":16_000_000,"h":12_000_000}))
            .unwrap();
        let doc = &mut session.docs[0];
        doc.file.data["objects"].as_array_mut().unwrap().extend([
            json!({"type":"footprint","id":"u","name":"IC","x":0,"y":2_000_000,"w":1_000_000,"h":1_000_000}),
            json!({"type":"pad","net":"P","id":"a","x":-4_000_000,"y":0,"layer":"F.Cu","w":250_000,"h":250_000,"shape":"rect"}),
            json!({"type":"pad","net":"P","id":"b","x":4_000_000,"y":0,"layer":"F.Cu","w":250_000,"h":250_000,"shape":"rect"}),
            json!({"type":"track","net":"P","id":"w","x":-4_000_000,"y":0,"x2":4_000_000,"y2":0,"width":200_000,"layer":"F.Cu"}),
        ]);
        let mut policy = Policy {
            aesthetic_target: 0,
            simulations: vec![
                json!({"name":"hot","params":{"mode":"thermal","heat_sources":[{"reference":"IC","watts":0.03}],"max_temp_c":20.}}),
                json!({"name":"rail","params":{"mode":"pi","net":"P","source":"a","loads":[{"pad":"b","current_a":0.5}],"max_drop_mv":100.}}),
                json!({"name":"missing","params":{"mode":"thermal","heat_sources":[{"reference":"absent","watts":0.1}]}}),
            ],
            ..Policy::default()
        };
        let check = |p: &Policy| {
            let mut report = json!({"valid":true,"fully_connected":true,"pair_checks_complete":true,
                "hotspots":[],"routing_quality":{"passed":true}});
            assess(
                doc,
                p,
                &p.simulations,
                &Value::Null,
                &mut report,
                &Value::Null,
            );
            report
        };
        let strict = check(&policy);
        assert_eq!(strict["acceptance"]["status"], "failed");
        policy.thermal_advisory = true;
        let optional = check(&policy);
        let sim = &optional["simulation"];
        assert_eq!(optional["acceptance"]["status"], "satisfied", "{optional}");
        assert_eq!(optional["hotspots"], json!([]));
        assert_eq!(sim["advisory_count"], 2);
        assert_eq!(sim["counts"]["failed"], 0);
        assert_eq!(sim["decision_counts"]["unknown"], 0);
        assert_eq!(sim["counts"]["satisfied"], 1);
        let mut original = strict["simulation"]["cases"].clone();
        original[0]["advisory"] = json!(true);
        original[2]["advisory"] = json!(true);
        assert_eq!(sim["cases"], original);
        policy.simulations[1]["params"]["max_drop_mv"] = json!(0.);
        let bad = check(&policy);
        assert_eq!(bad["acceptance"]["status"], "failed");
        assert_eq!(bad["hotspots"][0]["case"], "rail");
        policy.simulations.remove(1);
        let alone = check(&policy);
        assert_eq!(alone["simulation"]["decision"], "not_configured");
        assert_eq!(alone["acceptance"]["status"], "unverified");
    }

    fn sample() -> Value {
        json!({"valid":true,"fully_connected":true,"pair_checks_complete":true,
            "metrics":{"via_count":0,"bend_count":3,"length_delta_nm":10_000,"uncoupled_nm":0,
                "track_length_nm":12_000_000,"detour_nm":2_000_000,"unreferenced_nm":0},
            "aesthetics":{"score":6500},
            "simulation":{"status":"satisfied","cases":[{"status":"satisfied","metrics":[{"key":"skew_ps","target":16,"value":15}]}]},
            "acceptance":{"physical":true,"requires_review":false,"visual_ok":false,"satisfied":false,"blockers":[]},
            "pair_analysis":[{"name":"link","length_delta_nm":10_000,"nets":[
                {"net":"A","uncoupled_by_region_nm":{"trunk":0}},{"net":"B"}]}]})
    }
    fn si() -> Policy {
        Policy {
            simulations: vec![json!({"params":{"mode":"si","signal_net":"A","negative_net":"B"}})],
            ..Policy::default()
        }
    }

    #[test]
    fn sufficient_board_reopened_for_si_needs_an_actual_si_improvement() {
        let mut base = sample();
        base["simulation"]["optimization_count"] = json!(1);
        base["simulation"]["decision"] = json!("warning");
        base["acceptance"]["status"] = json!("warning");
        base["acceptance"]["eligible"] = json!(true);
        base["acceptance"]["visual_ok"] = json!(true);
        let mut next = base.clone();
        next["metrics"]["bend_count"] = json!(0);
        next["metrics"]["track_length_nm"] = json!(8_000_000);
        assert!(!stop_exploring(&base));
        assert_eq!(
            compare(&base, &next, &si(), &Value::Null)["improved"],
            false
        );
        next["simulation"]["optimization_count"] = json!(0);
        assert!(stop_exploring(&next));
        assert_eq!(compare(&base, &next, &si(), &Value::Null)["improved"], true);
    }

    #[test]
    fn losing_receiver_evidence_with_a_default_peak_limit_is_not_a_fix() {
        let mut base = sample();
        base["simulation"]["cases"][0]["verdict"] = json!({
            "qualified":false,"receiver":{"qualified":true,"status":"ERROR"}
        });
        let mut next = base.clone();
        next["simulation"]["cases"][0]["verdict"]["receiver"] =
            json!({"qualified":false,"status":"WARNING"});
        next["aesthetics"]["score"] = json!(9200);
        assert_eq!(
            compare(&base, &next, &si(), &Value::Null)["eligible"],
            false
        );
    }

    #[test]
    fn losing_a_qualified_si_case_never_improves_a_candidate() {
        let mut base = sample();
        base["simulation"]["cases"][0]["verdict"] = json!({"qualified":true});
        let mut next = base.clone();
        next["aesthetics"]["score"] = json!(9200);
        next["simulation"]["cases"][0]["verdict"] = json!({"qualified":false});
        for goal in [Goal::Sufficient, Goal::Optimize] {
            let result = compare(&base, &next, &Policy { goal, ..si() }, &Value::Null);
            assert_eq!(result["eligible"], false);
            assert_eq!(result["improved"], false);
        }
    }

    #[test]
    fn passing_si_does_not_erase_a_channel_crossing_or_allow_transferring_it() {
        let mut base = sample();
        let mut next = base.clone();
        base["diagnostics"] = json!([{"code":"PAIR_COMPONENT_CROSSING","pair":"link","net":"ENABLE",
            "protected_refs":["X1","X2"],"layer":"F.Cu"}]);
        base["metrics"]["channel_crossings"] = json!(1);
        base["acceptance"]["requires_review"] = json!(true);
        next["metrics"]["channel_crossings"] = json!(0);
        next["metrics"]["via_count"] = json!(2);
        let comparison = compare(&base, &next, &si(), &Value::Null);
        assert_eq!(comparison["improved"], true, "{comparison}");
        assert_eq!(comparison["delta"]["channel_crossings"], -1);
        for mode in [Goal::Sufficient, Goal::Optimize] {
            let p = Policy { goal: mode, ..si() };
            let mut shifted = base.clone();
            shifted["diagnostics"][0]["protected_refs"] = json!(["X3", "X4"]);
            assert_eq!(
                compare(&base, &shifted, &p, &Value::Null)["eligible"],
                false
            );
            assert_eq!(compare(&next, &base, &p, &Value::Null)["eligible"], false);
        }
    }

    #[test]
    fn extra_margin_earns_no_points_but_better_alignment_does() {
        let policy = si();
        let base = sample();
        let mut next = base.clone();
        next["simulation"]["cases"][0]["metrics"][0]["value"] = json!(0.5);
        assert_eq!(
            rank(&base, &policy, &Value::Null, 6500),
            rank(&next, &policy, &Value::Null, 6500)
        );
        assert_eq!(
            compare(&base, &next, &policy, &Value::Null)["improved"],
            false
        );
        next["aesthetics"]["score"] = json!(6550);
        assert_eq!(
            compare(&base, &next, &policy, &Value::Null)["improved"],
            false
        );
        next["aesthetics"]["score"] = json!(7400);
        next["pair_analysis"][0]["length_delta_nm"] = json!(110_000);
        next["diagnostics"] =
            json!([{"severity":"warning","pair":"link","net":"A","code":"PAIR_UNCOUPLED"}]);
        let result = compare(&base, &next, &policy, &Value::Null);
        assert_eq!(result["improved"], true);
        assert!(
            result["tradeoffs"]
                .as_array()
                .unwrap()
                .contains(&json!("link:A:PAIR_UNCOUPLED"))
        );
    }

    #[test]
    fn unmeasured_pair_or_new_branch_cannot_bypass_comparison() {
        let base = sample();
        let p = si();
        assert!(geometric_pairs(&base, &p).is_empty());
        let mut next = base.clone();
        next["pair_analysis"][0]["length_delta_nm"] = json!(1_000_000);
        for params in [
            json!({"mode":"thermal"}),
            json!({"mode":"pi"}),
            json!({"mode":"si","signal_net":"A"}),
            json!({"mode":"si","signal_net":"A","negative_net":"C"}),
        ] {
            let other = Policy {
                simulations: vec![json!({"params":params})],
                ..Policy::default()
            };
            next["acceptance"]["geometric_pairs"] = json!(geometric_pairs(&next, &other));
            assert_eq!(
                compare(&base, &next, &other, &Value::Null)["eligible"],
                false
            );
        }
        next["acceptance"]["geometric_pairs"] = json!([]);
        next["diagnostics"] = json!([{"severity":"warning","pair":"link","code":"PAIR_TOPOLOGY"}]);
        assert_eq!(compare(&base, &next, &p, &Value::Null)["eligible"], false);
    }

    #[test]
    fn new_solver_failure_does_not_look_like_an_improvement() {
        let mut base = sample();
        base["simulation"]["inferred"] = json!(true);
        let mut next = base.clone();
        next["aesthetics"]["score"] = json!(7600);
        next["simulation"]["cases"][0]["status"] = json!("unknown");
        next["simulation"]["status"] = json!("unknown");
        let comparison = compare(&base, &next, &Policy::default(), &Value::Null);
        assert_eq!(comparison["eligible"], true);
        assert_eq!(comparison["improved"], false);
    }
}
