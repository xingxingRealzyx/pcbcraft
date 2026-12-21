//! Local widening on a private document. Re-solve all exclusive supply cases
//! and refill both faces before exposing a proposal or a single undoable edit.
use super::{
    Document, Result, Value, geometry, items, json, layer, layer_rule, n, rails, rows, signal,
    simulation,
};
use std::collections::{BTreeMap, BTreeSet};

fn array(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
pub(super) fn route_priority(data: &Value, net: &str) -> u8 {
    let class = array(&data["rules"]["net_classes"])
        .iter()
        .find(|c| array(&c["nets"]).iter().any(|v| v == net))
        .and_then(|c| c["name"].as_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    let key = net.to_ascii_uppercase();
    if data["parameters"]["simulation"]["net"] == net
        || net.starts_with('+')
        || key != "0V"
            && key.split_once('V').is_some_and(|(a, b)| {
                !a.is_empty() && a.bytes().chain(b.bytes()).all(|v| v.is_ascii_digit())
            })
        || array(&data["rules"]["decoupling"]).iter().any(|c| {
            rows(data).any(|o| o["type"] == "pad" && o["name"] == c["pad"] && o["net"] == net)
        })
        || matches!(key.as_str(), "VBUS" | "VIN" | "VBAT" | "VDD" | "VCC")
        || matches!(class.as_str(), "POWER" | "PWR" | "电源")
    {
        0
    } else if matches!(
        key.as_str(),
        "GND" | "VSS" | "AGND" | "DGND" | "PGND" | "0V"
    ) || matches!(class.as_str(), "GND" | "GROUND" | "地")
    {
        1
    } else if array(&data["rules"]["differential_pairs"])
        .iter()
        .any(|p| p["positive"] == net || p["negative"] == net)
    {
        3
    } else if matches!(class.as_str(), "CLOCK" | "CLK" | "时钟")
        || key.ends_with("_CLK")
        || key.ends_with("_CK")
        || key.starts_with("XTAL")
        || key == "CLK"
        || array(&data["rules"]["clock_nets"]).iter().any(|v| v == net)
    {
        2
    } else if array(&data["rules"]["routing_groups"])
        .iter()
        .any(|g| array(&g["nets"]).iter().any(|v| v == net))
    {
        4
    } else {
        5
    }
}

fn metrics(pi: &Value) -> Vec<Value> {
    array(&pi["scenarios"])
        .iter()
        .map(|s| {
            json!({"net":s["net"],"source":s["source"],"max_drop_mv":s["max_drop_mv"],
      "limit_mv":s["limit_mv"],"copper_loss_w":s["copper_loss_w"],"passed":s["passed"]})
        })
        .collect()
}
fn gaps(data: &Value, nets: &BTreeSet<&str>, reference: &str) -> BTreeMap<String, i64> {
    let mut map = BTreeMap::new();
    for q in signal::reference_gaps(data, reference, nets) {
        *map.entry(q["net"].as_str().unwrap_or_default().to_owned())
            .or_default() += n(&q, "length_nm", 0);
    }
    map
}
fn worsened(before: &Value, after: &Value) -> bool {
    let a = array(&before["scenarios"]);
    let b = array(&after["scenarios"]);
    a.len() != b.len()
        || a.iter().zip(b).any(|(u, v)| {
            u["source"] != v["source"]
                || u["net"] != v["net"]
                || (u["status"] == "solved"
                    && (v["status"] != "solved"
                        || v["max_drop_mv"].as_f64().unwrap_or(f64::MAX)
                            > u["max_drop_mv"].as_f64().unwrap_or(0.) + 1e-6))
        })
}

// Try one entire supply on an isolated scene. Pads, zones, tagged and
// locked objects cannot be replaced. Reject partial routes and regressions.
fn reroute(
    local: &mut Value,
    params: &Value,
    pi: &mut Value,
    filter: Option<&Vec<Value>>,
    original: &Value,
) -> Result<Value> {
    let ratio = |case: &Value| {
        case["max_drop_mv"].as_f64().unwrap_or(0.)
            / case["limit_mv"].as_f64().unwrap_or(1.).max(1e-12)
    };
    let Some(worst) = array(&pi["scenarios"])
        .iter()
        .filter(|case| ratio(case) > 1. && filter.is_none_or(|names| names.contains(&case["net"])))
        .max_by(|a, b| ratio(a).total_cmp(&ratio(b)))
    else {
        return Ok(Value::Null);
    };
    let net = worst["net"].clone();
    let affected =
        |o: &Value| o["net"] == net && matches!(o["type"].as_str(), Some("track" | "via"));
    if rows(original).any(|o| {
        (o["net"] == net && super::is_plane(o)) || (affected(o) && !super::quality::editable(o))
    }) {
        return Ok(
            json!({"net":net,"accepted":false,"reason":"含锁定、附加属性或铺铜，保留原路径"}),
        );
    }
    let mut fresh = local.clone();
    let removed: Vec<_> = rows(local)
        .filter(|o| affected(o))
        .map(|o| o["id"].clone())
        .collect();
    items(&mut fresh)?.retain(|o| !affected(o));
    let rules = &local["rules"];
    let drill = super::positive(params, "via_drill", n(rules, "min_drill", 0).max(200_000))?;
    let diameter = super::positive(
        params,
        "via_diameter",
        n(rules, "min_via_diameter", 0)
            .max(450_000)
            .max(drill.saturating_add(n(rules, "min_annular_ring", 0).saturating_mul(2))),
    )?;
    let width = super::positive(params, "reroute_width_nm", 450_000)?;
    if width > 10_000_000 {
        return Err("重布线宽不能超过 10 mm".into());
    }
    let step = super::positive(params, "grid_nm", 100_000)?;
    let grid = super::grid::route(
        &mut fresh,
        &json!({"nets":[net],"width":width,"grid_nm":step,
        "via_diameter":diameter,"via_drill":drill,"limit":256}),
    )?;
    if grid["attempted"] != grid["connected"]
        || grid["budget_exhausted"] == true
        || array(&grid["segments"]).is_empty()
    {
        return Ok(json!({"net":net,"accepted":false,"reason":"未找到完整路径，保留原路径"}));
    }
    super::check_changes(local, &fresh)?;
    let candidate = rails::analyze(&fresh, params)?;
    if worsened(pi, &candidate)
        || !array(&pi["scenarios"])
            .iter()
            .zip(array(&candidate["scenarios"]))
            .any(|(a, b)| a["net"] == net && ratio(a) > ratio(b) + 1e-6)
    {
        return Ok(json!({"net":net,"accepted":false,"reason":"重布后压降未改善，保留原路径"}));
    }
    *local = fresh;
    *pi = candidate;
    Ok(json!({"net":net,"accepted":true,"removed":removed,"added":grid["segments"]}))
}

fn ground_check(data: &Value, p: &Value) -> Value {
    match super::return_dc::solve(data, p) {
        Ok(g) => {
            json!({"max_drop_mv":g["max_drop_mv"],"source":g["source"],"assumed":g["assumed"],"passed":g["passed"]})
        }
        Err(reason) => json!({"message":reason}),
    }
}

fn reference_nets(data: &Value, params: &Value) -> Result<(BTreeSet<String>, BTreeSet<String>)> {
    // Keep out of the opposite-layer return corridors of declared pairs.
    let mut protected = BTreeSet::new();
    for pair in array(&data["rules"]["differential_pairs"]) {
        for key in ["positive", "negative"] {
            if let Some(name) = pair[key].as_str() {
                protected.insert(name.to_owned());
            }
        }
    }
    for net in ["signal_net", "negative_net"]
        .iter()
        .filter_map(|k| params[k].as_str())
    {
        protected.insert(net.to_owned());
    }
    let mut signals = super::sweep::signal_names(data, params)?;
    for case in array(&params["signal_cases"]) {
        for key in ["signal_net", "negative_net"] {
            if let Some(net) = case[key].as_str() {
                protected.insert(net.to_owned());
            }
        }
    }
    signals.extend(protected.iter().cloned());
    Ok((signals, protected))
}
fn apply_widths(
    data: &mut Value,
    local: &Value,
    indexes: &BTreeMap<String, usize>,
) -> Result<Vec<Value>> {
    let mut changes = vec![];
    for o in items(data)?.iter_mut().filter(|o| o["type"] == "track") {
        let Some(i) = o["id"].as_str().and_then(|k| indexes.get(k)) else {
            continue;
        };
        let new = &local["objects"][*i];
        if o["width"] != new["width"] {
            changes.push(json!({"object_id":o["id"],"net":o["net"],"old_nm":o["width"],"new_nm":new["width"],"layer":layer(o),"locations_nm":[super::xy(o),super::end(o)]}));
            o["width"] = new["width"].clone();
        }
    }
    Ok(changes)
}
fn widen(
    base: &Value,
    local: &mut Value,
    indexes: &BTreeMap<String, usize>,
    filter: Option<&Vec<Value>>,
    params: &Value,
    pi: &mut Value,
) -> Result<(BTreeMap<String, String>, usize, usize)> {
    let mut denied = BTreeMap::new();
    let mut iterations = 0;
    let mut steps = 0;
    for round in 0..5 {
        let mut progress = false;
        let mut proposals: Vec<_> = array(&pi["suggestions"]).iter().collect();
        proposals.sort_by(|a, b| {
            b["current_a"]
                .as_f64()
                .partial_cmp(&a["current_a"].as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for hint in proposals {
            if filter.is_some_and(|names| !names.contains(&hint["net"])) {
                continue;
            }
            let Some(id) = hint["object_id"].as_str() else {
                continue;
            };
            let Some(&idx) = indexes.get(id) else {
                continue;
            };
            let track = &local["objects"][idx];
            let net = track["net"].as_str().ok_or("走线网络缺失")?;
            let current = n(track, "width", 250_000);
            let ceiling = layer_rule(&local["rules"], net, layer(track), "max_track_width");
            let max = if ceiling > 0 {
                ceiling.min(10_000_000)
            } else {
                10_000_000
            };
            // Fixed bottlenecks need compensation on free segments. Increase
            // the step only for actual drop violations, never just to meet a floor.
            let mut aim = n(hint, "required_width_nm", current);
            if round > 0 && n(hint, "drop_width_nm", 0) > current {
                aim = aim.max(current.saturating_add(current / 5));
            }
            let target = aim.saturating_add(24_999) / 25_000 * 25_000;
            let mut width = target.min(max);
            let mut why = "网络规则限制最大宽度".to_owned();
            if track["locked"] == true || track.get("mid_x").is_some() || track.get("pts").is_some()
            {
                denied.insert(id.to_owned(), "锁定走线或曲线".to_string());
                continue;
            }
            let mut best = current;
            if round > 0 && denied.contains_key(id) {
                // Other tracks can only grow. Skip a known blocked next increment.
                width = width.min(current + 25_000);
            }
            // Bound work independently of board size and requested width.
            for _ in 0..7 {
                if width <= best || steps >= 256 {
                    break;
                }
                steps += 1;
                local["objects"][idx]["width"] = json!(width);
                if let Some(diag) = super::route_violation(base, local) {
                    diag["message"]
                        .as_str()
                        .unwrap_or("引入间距冲突")
                        .clone_into(&mut why);
                    local["objects"][idx]["width"] = json!(best);
                    width = best + ((width - best) / 50_000) * 25_000;
                } else {
                    progress = true;
                    best = width;
                    break;
                }
            }
            if best < n(hint, "required_width_nm", current) {
                denied.insert(
                    id.to_owned(),
                    if steps >= 256 {
                        "本轮达到寻优预算".into()
                    } else {
                        why
                    },
                );
            } else {
                denied.remove(id);
            }
        }
        if !progress {
            break;
        }
        let next = rails::analyze(local, params)?;
        if worsened(pi, &next) {
            return Err("复算显示部分供电路径压降升高，本次变更已回退".into());
        }
        *pi = next;
        iterations += 1;
        if steps >= 256 {
            break;
        }
    }
    Ok((denied, iterations, steps))
}

fn apply_replacement(
    data: &mut Value,
    local: &Value,
    indexes: &BTreeMap<String, usize>,
    replacement: &mut Value,
) -> Result<()> {
    if replacement["accepted"] == true {
        let objects = items(data)?;
        objects.retain(|o| !array(&replacement["removed"]).contains(&o["id"]));
        for o in replacement["added"].as_array_mut().ok_or("缺少重布结果")? {
            let i = indexes[o["id"].as_str().ok_or("缺少重布标识")?];
            *o = local["objects"][i].clone();
            objects.push(o.clone());
        }
    }
    Ok(())
}

fn selected_nets(p: &Value) -> Result<Option<&Vec<Value>>> {
    p.get("nets")
        .map(|v| {
            v.as_array()
                .filter(|xs| !xs.is_empty() && xs.iter().all(Value::is_string))
                .ok_or_else(|| "nets 须为非空网络名称数组".to_owned())
        })
        .transpose()
}

// The coupled solve is shared with whole-board review. A missing budget,
// missing thermal result or failed model cannot silently approve a run.
fn feedback(data: &Value, params: &Value) -> (Value, Value) {
    let mut result = json!({});
    let mut steady = params.clone();
    steady["duration_s"] = json!(0);
    super::review::electrothermal(data, &steady, &mut result);
    let heat = &result["thermal"];
    let ground = &result["ground"];
    let reference = params["ground_net"].as_str().unwrap_or("GND");
    let check_return = params.get("ground_source").is_some()
        || params.get("ground_loads").is_some()
        || rows(data).any(|o| o["type"] == "pad" && o["net"] == reference);
    let passed = heat["passed"] == true
        && (!check_return || (ground["passed"] == true && ground["complete"] == true))
        && result["rails"]["passed"] == true
        && (result["feedback"]["enabled"] == false || result["feedback"]["converged"] == true);
    let summary = json!({"max_temp_c":heat["max_temp_c"],"limit_c":heat["limit_c"],
        "message":heat["message"],"passed":heat["passed"]==true,"feedback":result["feedback"],
        "ground_required":check_return,"ground_passed":ground["passed"],"ground_complete":ground["complete"],
        "complete":super::review::heat_solved(heat),"coverage_complete":heat["coverage"]["complete"],
        "unmodeled":heat["coverage"]["unmodeled"],"electrothermal_passed":passed});
    (summary, result["rails"].take())
}

fn protect_references(
    before: &Value,
    after: &Value,
    new_gaps: &BTreeMap<String, i64>,
    old_gaps: &BTreeMap<String, i64>,
    protected: &BTreeSet<String>,
) -> Result<()> {
    if new_gaps
        .iter()
        .any(|(k, v)| protected.contains(k) && *v > old_gaps.get(k).copied().unwrap_or(0) + 1)
        || array(&after["diagnostics"]).iter().any(|q| {
            q["code"] == "RETURN_PATH"
                && !array(&before["diagnostics"]).iter().any(|prev| {
                    prev["code"] == q["code"]
                        && prev["pair"] == q["pair"]
                        && prev["object_id"] == q["object_id"]
                        && prev["actual_nm"].as_i64() >= q["actual_nm"].as_i64()
                })
        })
    {
        return Err(
            "加宽后关键信号的回流投影缺口增大，本次变更已回退。请调整供电路径或减小目标宽度".into(),
        );
    }
    Ok(())
}

fn review_widths(
    d: &Document,
    data: &Value,
    params: &Value,
    supplies: &BTreeSet<&str>,
    proposal: &mut Value,
) -> Result<()> {
    proposal["width_before"] = super::width::metrics(&d.file.data, supplies);
    proposal["width_after"] = super::width::metrics(data, supplies);
    let (baseline, original) = feedback(&d.file.data, params);
    let (candidate, updated) = feedback(data, params);
    let ready = proposal["passed"] == true
        && proposal["complete"] == true
        && proposal["drc_valid"] == true
        && proposal["unconnected_count"] == 0
        && baseline["complete"] == true
        && original["complete"] == true
        && candidate["complete"] == true
        && candidate["electrothermal_passed"] == true
        && updated["complete"] == true
        && !worsened(&original, &updated)
        && proposal["width_after"]["changes"].as_u64()
            <= proposal["width_before"]["changes"].as_u64();
    proposal["thermal_before"] = baseline;
    proposal["thermal_after"] = candidate;
    proposal["ready_to_apply"] = json!(ready);
    if !ready && params["preview"] == false {
        return Err("连续段优化需通过供电、温升、覆盖和布线质量复查后才可应用".into());
    }
    Ok(())
}

fn electrical_baseline(data: &Value, p: &Value) -> Result<(Value, Value)> {
    let params = simulation::inputs(data, p)?;
    if params
        .get("backend")
        .is_some_and(|v| !matches!(v.as_str(), Some("auto" | "cpu" | "metal")))
        || params
            .get("electrothermal")
            .is_some_and(|v| !v.is_boolean())
    {
        return Err("请检查仿真后端和电热反馈设置".into());
    }
    let first = rails::analyze(data, &params)?;
    if array(&first["scenarios"])
        .iter()
        .any(|s| s["status"] != "solved")
        || array(&first["scenarios"]).is_empty()
    {
        return Err("请先为供电网络设置可解的电源和负载，并处理断路".into());
    }
    Ok((params, first))
}
pub(super) fn run(d: &Document, data: &mut Value, p: &Value) -> Result<Value> {
    crate::design::stackup::validate(data)?;
    super::traces::safe_coords(data)?;
    let (params, first) = electrical_baseline(data, p)?;
    let filter = selected_nets(p)?;
    let mut pi = first.clone();
    let before = super::drc(d)?;
    if before["valid"] != true {
        return Err("请先修复 DRC 错误和未完成的连接，再自动优化供电".into());
    }
    let (signals, protected) = reference_nets(data, &params)?;
    let references: BTreeSet<_> = signals.iter().map(String::as_str).collect();
    let gnd = params["ground_net"].as_str().unwrap_or("GND");
    let old_gaps = gaps(data, &references, gnd);
    let mut local = data.clone();
    items(&mut local)?.retain(|o| o["type"] != "zone");
    let mut replacement = match p.get("reroute").map(Value::as_bool) {
        Some(Some(true)) => reroute(&mut local, &params, &mut pi, filter, data)?,
        Some(None) => return Err("reroute 必须为布尔值".into()),
        _ => Value::Null,
    };
    let base = local.clone();
    let indexes: BTreeMap<String, usize> = rows(&local)
        .enumerate()
        .filter_map(|(i, v)| Some((v["id"].as_str()?.to_owned(), i)))
        .collect();
    let smooth = p
        .get("tighten_continuity")
        .map_or(Some(false), Value::as_bool)
        .ok_or("tighten_continuity 需要布尔值")?;
    let supplies: BTreeSet<_> = array(&first["scenarios"])
        .iter()
        .filter(|s| filter.is_none_or(|names| names.contains(&s["net"])))
        .filter_map(|s| s["net"].as_str())
        .collect();
    let (mut denied, iterations, mut steps) =
        widen(&base, &mut local, &indexes, filter, &params, &mut pi)?;
    if smooth {
        super::width::smooth(&base, &mut local, &supplies, &mut steps);
    }
    let changes = apply_widths(data, &local, &indexes)?;
    let mut after = before.clone();
    let mut gap_changes = vec![];
    let old_ground = ground_check(data, &params);
    let mut new_ground = old_ground.clone();
    apply_replacement(data, &local, &indexes, &mut replacement)?;
    if !changes.is_empty() || replacement["accepted"] == true {
        super::refill(data)?;
        geometry::check_storage("pcb", data)?;
        super::check_changes(&d.file.data, data)?;
        let mut work = d.preview_copy();
        work.file.data = data.clone();
        after = super::drc(&work)?;
        let new_gaps = gaps(data, &references, gnd);
        for name in &signals {
            let old = old_gaps.get(name).copied().unwrap_or(0);
            let new = new_gaps.get(name).copied().unwrap_or(0);
            if old.abs_diff(new) > 1 {
                gap_changes.push(json!({"net":name,"before_nm":old,"after_nm":new}));
            }
        }
        new_ground = ground_check(data, &params);
        if old_ground["passed"] == true && new_ground["passed"] != true {
            return Err("修改后地压降超限或地回路无法求解，已回退".into());
        }
        protect_references(&before, &after, &new_gaps, &old_gaps, &protected)?;
        if after["valid"] != true || after["unconnected_count"] != before["unconnected_count"] {
            return Err("重铺后出现 DRC 错误或断路，本次变更已回退".into());
        }
        let final_pi = rails::analyze(data, &params)?;
        if worsened(&first, &final_pi) {
            return Err("复算未通过，本次变更已回退".into());
        }
        pi = final_pi;
    }
    denied.retain(|id, _| {
        array(&pi["suggestions"])
            .iter()
            .any(|s| s["object_id"] == *id)
    });
    let mut proposal = json!({"reference_changes":gap_changes,"ground_before":old_ground,"ground_after":new_ground,"reroute":replacement,"changes":changes,"blocked":denied,"remaining":pi["suggestions"],"iterations":iterations,
      "before":metrics(&first),"after":metrics(&pi),"passed":pi["passed"],"complete":pi["complete"],
      "warnings":pi["warnings"],"unknown_pads":pi["unknown_pads"],"drc_valid":after["valid"],"unconnected_count":after["unconnected_count"],
      "diagnostics":after["diagnostics"],"screening_only":true,"budget_exhausted":steps>=256});
    if smooth {
        review_widths(d, data, &params, &supplies, &mut proposal)?;
    }
    Ok(proposal)
}
