//! Whole-board screening with independent failure domains. A clipped path,
//! unsupported plane or missing load cannot turn into a green board.
use super::{
    Document, Result, Value, json, n, pdn, power, rails, return_dc, rows, signal, sweep, traces,
};
use std::collections::{BTreeMap, BTreeSet};

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn attempt(r: Result<Value>) -> Value {
    r.unwrap_or_else(
        |why| json!({"passed":false,"complete":false,"message":why,"status":"unavailable"}),
    )
}

fn check_signals(
    r: &Value,
    net: &str,
    checks: &mut Vec<&'static str>,
    reasons: &mut BTreeSet<String>,
    failed: &mut bool,
    tested: &mut bool,
) {
    for row in array(&r["sweep"]["nets"])
        .iter()
        .filter(|v| v["net"] == net)
    {
        for (key, name) in [("si_paths", "SI"), ("emc_paths", "EMC")] {
            if n(row, key, 0) > 0 {
                checks.push(name);
                *tested = true;
            }
        }
        if row["source_assumed"] == true {
            reasons.insert("激励端由程序推断".into());
        }
        *failed |= row["status"] == "failed";
        if row["status"] != "passed" {
            reasons.insert("信号或近场路径需复核".into());
        }
        for msg in array(&row["risks"]).iter().filter_map(Value::as_str) {
            reasons.insert(msg.into());
        }
    }
    if array(&r["sweep"]["couplings"])
        .iter()
        .any(|c| c["a"] == net || c["b"] == net)
    {
        reasons.insert("存在同层近平行走线".into());
    }
}
fn check_drc(data: &Value, r: &Value, net: &str, reasons: &mut BTreeSet<String>) -> bool {
    let mut failed = false;
    for issue in array(&r["drc"]["diagnostics"]) {
        let affected = issue["net"] == net
            || ["object_id", "related_id"].iter().any(|key| {
                issue[key].is_string()
                    && rows(data).any(|o| o["id"] == issue[key] && o["net"] == net)
            })
            || array(&issue["object_ids"])
                .iter()
                .any(|id| rows(data).any(|o| o["id"] == *id && o["net"] == net))
            || issue["pair"].is_string()
                && array(&data["rules"]["differential_pairs"])
                    .iter()
                    .any(|pair| {
                        pair["name"] == issue["pair"]
                            && (pair["positive"] == net || pair["negative"] == net)
                    });
        if affected {
            reasons.insert(issue["message"].as_str().unwrap_or("DRC").into());
            failed |= issue["severity"] == "error";
        }
    }
    failed
}
fn inventory(data: &Value) -> BTreeMap<&str, [usize; 3]> {
    let mut inventory = BTreeMap::new();
    for o in
        rows(data).filter(|v| matches!(v["type"].as_str(), Some("pad" | "via" | "track" | "zone")))
    {
        if let Some(net) = o["net"].as_str().filter(|k| !k.is_empty()) {
            let counts = inventory.entry(net).or_insert([0; 3]);
            match o["type"].as_str() {
                Some("pad") => counts[0] += 1,
                Some("track") => counts[1] += 1,
                Some("via") => counts[2] += 1,
                _ => {}
            }
        }
    }
    inventory
}
fn coverage(data: &Value, r: &Value) -> Value {
    let mut all = vec![];
    let mut totals = BTreeMap::<&str, usize>::from([
        ("passed", 0),
        ("untested", 0),
        ("review", 0),
        ("failed", 0),
    ]);
    for (net, [pads, tracks, vias]) in inventory(data) {
        let mut checks = vec![];
        let mut reasons = BTreeSet::new();
        let mut failed = false;
        let mut tested = false;
        let gaps: Vec<_> = array(&r["reference_gaps"])
            .iter()
            .filter(|v| v["net"] == net)
            .collect();
        let missing: i64 = gaps.iter().map(|v| n(v, "length_nm", 0)).sum();
        if missing > 0 {
            reasons.insert(format!("参考铜投影缺失 {:.3} mm", missing as f64 / 1e6));
        }
        check_signals(r, net, &mut checks, &mut reasons, &mut failed, &mut tested);
        for s in array(&r["rails"]["scenarios"])
            .iter()
            .filter(|s| s["net"] == net)
        {
            if s["status"] == "solved" {
                if !checks.contains(&"PI") {
                    checks.push("PI");
                }
                tested = true;
                failed |= s["passed"] == false;
            } else {
                failed |= s["status"] == "disconnected";
                reasons.insert(s["message"].as_str().unwrap_or("直流求解未完成").to_owned());
            }
            if !array(&s["unknown_pads"]).is_empty() {
                reasons.insert("负载预算未完整录入".into());
            }
            if s["origin"] == "inferred" {
                reasons.insert("电源端由程序推断".into());
            }
        }
        if array(&r["rails"]["suggestions"])
            .iter()
            .any(|s| s["net"] == net)
        {
            failed = true;
            reasons.insert("有载流段未达到工况要求的线宽".into());
        }
        if r["ground"]["net"] == net {
            tested = true;
            checks.push("回流");
            failed |= r["ground"]["passed"] == false;
            if r["ground"]["assumed"] == true {
                reasons.insert("按同一器件最近地脚估算".into());
            }
        }
        if r["pdn"]["net"] == net {
            checks.push("PDN");
            tested = true;
            failed |= r["pdn"]["passed"] == false;
            if array(&r["pdn"]["bypass"])
                .iter()
                .any(|v| v["review"] == true)
            {
                reasons.insert("去耦路径过长或不可解".into());
            }
            if !array(&r["pdn"]["skipped"]).is_empty() {
                reasons.insert("存在未建模电容".into());
            }
        }
        for c in array(&r["pdn"]["dedicated_bypass"])
            .iter()
            .filter(|c| c["net"] == net)
        {
            checks.push("去耦布局");
            reasons.insert("仅检查专用电容的供电侧铜路径，缺少片内稳压器电气模型".into());
            if c["review"] == true {
                reasons.insert("专用电容路径超限或不可解".into());
            }
        }
        failed |= check_drc(data, r, net, &mut reasons);
        let status = if failed {
            "failed"
        } else if !tested {
            "untested"
        } else if reasons.is_empty() {
            "passed"
        } else {
            "review"
        };
        *totals.entry(status).or_default() += 1;
        all.push(json!({"net":net,"pad_count":pads,"track_count":tracks,"via_count":vias,"models":checks,"tested":tested,
            "status":status,"reasons":reasons,"unreferenced_nm":missing}));
    }
    let tested = all.iter().filter(|v| v["tested"] == true).count();
    json!({"nets":all,"total":all.len(),"tested":tested,"counts":totals,
      "scope":"按网络统计至少有一个端点或电源模型算出结果的网络。通过仅指已运行的筛查项，未包含器件全功能和法规认证。"})
}

// Optional component losses are reported separately in coverage.unmodeled.
// A failed or missing solve must still not count as a completed model.
pub(super) fn heat_solved(heat: &Value) -> bool {
    heat["max_temp_c"].is_number()
        && heat["limit_c"].is_number()
        && heat["passed"].is_boolean()
        && heat["message"].is_null()
        && heat["total_power_w"].as_f64().is_some_and(|v| v > 0.)
}

// One uniform copper-temperature feedback loop, using the hottest cell as
// a conservative material temperature. The full transient is run only once.
pub(super) fn electrothermal(data: &Value, p: &Value, r: &mut Value) {
    let mut params = p.clone();
    let mut series = vec![];
    let mut converged = false;
    let mut rail = Value::Null;
    let mut ground = Value::Null;
    let mut heat = Value::Null;
    let coupled = p["electrothermal"] != false && p.get("copper_temp_c").is_none();
    for j in 0..4 {
        rail = attempt(rails::analyze(data, &params));
        ground = attempt(return_dc::solve(data, &params));
        let mut segments = vec![];
        for i in array(&rail["thermal_indices"])
            .iter()
            .filter_map(Value::as_u64)
        {
            segments.extend_from_slice(array(&rail["scenarios"][i as usize]["segments"]));
        }
        if let Some(v) = ground.as_object_mut().and_then(|g| g.remove("losses")) {
            segments.extend_from_slice(array(&v));
        }
        let mut trial = params.clone();
        trial["duration_s"] = json!(0);
        heat = attempt(power::thermal_with_segments(data, &trial, &segments));
        let Some(peak) = heat["max_temp_c"].as_f64() else {
            break;
        };
        let temp = params["copper_temp_c"].as_f64().unwrap_or(20.);
        series.push(json!({"copper_temp_c":temp,"max_temp_c":peak,"loss_w":heat["copper_loss_w"]}));
        converged = (peak - temp).abs() < 0.05;
        if !coupled || converged || j == 3 || !(-100.0..=500.).contains(&peak) {
            if params.get("duration_s").is_some() && params["duration_s"].as_f64() != Some(0.) {
                heat = attempt(power::thermal_with_segments(data, &params, &segments));
            }
            break;
        }
        params["copper_temp_c"] = json!(peak);
    }
    r["rails"] = rail;
    r["ground"] = ground;
    r["thermal"] = heat;
    r["feedback"] = json!({"enabled":coupled,"converged":converged,"iterations":series,
      "assumptions":"铜温取全板峰值作均匀电阻率修正，最多四轮。热源叠加可解组合中的最高供电铜损和所选回路地铜损，未计入未知负载、输入器件压降与额外地回路。"});
}

pub(super) fn run(doc: &Document, p: &Value, mut r: Value) -> Result<Value> {
    let data = &doc.file.data;
    traces::safe_coords(data)?;
    r["drc"] = super::drc(doc)?;
    r["sweep"] = attempt(sweep::analyze(data, p));
    r["pdn"] = attempt(pdn::solve(data, p));
    electrothermal(data, p, &mut r);
    let signals = array(&r["sweep"]["nets"])
        .iter()
        .filter_map(|v| v["net"].as_str())
        .collect();
    let reference = p["ground_net"].as_str().unwrap_or("GND");
    let missing = signal::reference_gaps(data, reference, &signals);
    r["reference_gaps"] = json!(missing);
    r["coverage"] = coverage(data, &r);
    let complete = r["sweep"]["complete"] == true
        && r["rails"]["complete"] == true
        && heat_solved(&r["thermal"])
        && r["ground"]["assumed"] == false
        && r["coverage"]["total"] == r["coverage"]["tested"]
        && r["pdn"]["complete"] == true
        && (r["feedback"]["enabled"] == false || r["feedback"]["converged"] == true);
    let pass = r["drc"]["valid"] == true
        && ["rails", "sweep", "ground", "pdn", "thermal"]
            .into_iter()
            .all(|k| r[k]["passed"] == true);
    r["complete"] = json!(complete);
    r["models_passed"] = json!(pass);
    r["passed"] = json!(
        pass && complete
            && r["coverage"]["counts"]["review"] == 0
            && r["coverage"]["counts"]["failed"] == 0
            && array(&r["drc"]["diagnostics"]).is_empty()
    );
    Ok(r)
}
