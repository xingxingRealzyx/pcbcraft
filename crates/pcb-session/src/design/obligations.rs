//! Derive work independently of the agent's chosen simulations. A matching
//! case is coverage, never a verdict. The gate still reruns the solvers.
mod antenna;
mod branches;
mod circuit;
mod protection;
#[cfg(test)]
mod tests;

use circuit::Circuit;
pub(super) use protection::AntennaProtection;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

type Names = BTreeSet<String>;

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item[key].as_str().unwrap_or_default()
}

fn contains_any(s: &str, hints: &[&str]) -> bool {
    hints.iter().any(|hint| s.contains(hint))
}

/// The simulation names refer to the frozen policy. The task ID stays the
/// same when the user adds a missing case or changes a load.
fn coverage(plan: &Value, circuit: &Circuit, tasks: &mut Vec<Value>) {
    let policy = &plan["policy"];
    let cases = rows(&policy["simulations"]);
    let matching = |mode: &str, accept: &dyn Fn(&Value) -> bool| -> Names {
        cases
            .iter()
            .filter(|c| c["params"]["mode"] == mode && accept(&c["params"]))
            .map(|case| text(case, "name").to_owned())
            .collect()
    };
    for (p, n) in &circuit.pairs {
        let matches = matching("si", &|v| {
            v["signal_net"] == *p && v["negative_net"] == *n && v["max_skew_ps"].is_number()
        });
        let reference = policy["copper_pour"]["require_reference_continuity"] == true;
        tasks.push(json!({
            "id":format!("si:{p}:{n}"),"domain":"differential","required":true,
            "reason":"差分对需要同一工况下的两路信号、时差限值和连续参考面",
            "nets":[p,n],"checks":["si","reference_continuity"],"cases":matches,
            "reference_continuity":reference,
            "status":if !matches.is_empty() && reference {"COVERED"} else {"MISSING"}
        }));
    }
    for net in &circuit.power {
        let matches = matching("pi", &|v| v["net"] == *net);
        tasks.push(json!({
            "id":format!("pi:{net}"),"domain":"power","required":true,
            "reason":"供电网络需要本网络的直流负载与压降限值",
            "nets":[net],"checks":["pi"],"cases":matches,
            "status":if matches.is_empty() {"MISSING"} else {"COVERED"}
        }));
    }
    for net in &circuit.memory {
        for mode in ["si", "emc"] {
            if mode == "emc" && !circuit.memory_clocks.contains(net) {
                continue;
            }
            let matches = matching(mode, &|v| {
                v["signal_net"] == *net || v["negative_net"] == *net
            });
            tasks.push(json!({
                "id":format!("{mode}:{net}"),"domain":"memory","required":true,
                "reason":if mode=="si" {"存储器数据或时钟网络需要信号完整性检查"} else {"存储器时钟网络需要近场筛查"},
                "nets":[net],"checks":[mode],"cases":matches,
                "status":if matches.is_empty() {"MISSING"} else {"COVERED"}
            }));
        }
    }
    for (domain, reason, checks) in [
        (
            "crystal",
            "核对晶体负载、振荡回路与干扰隔离",
            &["crystal_load", "layout"][..],
        ),
        ("connector", "核对接口防护、插拔和机械干涉", &["esd", "fit"]),
        (
            "converter",
            "核对开关回路、去耦和热源覆盖",
            &["switch_loop", "thermal"],
        ),
        ("memory", "核对存储器时序、负载和实际接口模式", &["timing"]),
    ] {
        if let Some(refs) = circuit.reviews.get(domain) {
            let heat: Names = if domain == "converter" {
                matching("thermal", &|v| {
                    rows(&v["heat_sources"])
                        .iter()
                        .any(|h| refs.contains(text(h, "reference")))
                })
            } else {
                Names::new()
            };
            tasks.push(json!({"id":format!("review:{domain}"),"domain":domain,"reason":reason,
                "required":false,"status":"REVIEW","checks":checks,"references":refs,"nets":[],"cases":heat}));
        }
    }
}

pub fn infer(plan: &Value, sheet: Option<&Value>, board: Option<&Value>) -> Value {
    let board = board.map(|v| v.get("data").unwrap_or(v));
    let sheet = sheet.map(|v| v.get("data").unwrap_or(v));
    let circuit = Circuit::read(plan, sheet, board);
    let mut tasks = vec![];
    let rf = antenna::infer(plan, board, &circuit, &mut tasks);
    coverage(plan, &circuit, &mut tasks);
    branches::coverage(plan, board, &circuit, &mut tasks);
    let missing: Vec<_> = tasks
        .iter()
        .filter(|t| t["status"] == "MISSING")
        .map(|t| &t["id"])
        .collect();
    json!({"tasks":tasks,"antenna_required":rf.required,"antenna_nets":rf.nets,
           "inferred_antenna_nets":rf.detected,"antenna_mapping_unknown":!rf.unknown.is_empty(),
           "full_board_rf_nets":rf.full_board,"full_board_rf_required":!rf.full_board.is_empty(),
           "antenna_mapping_reasons":rf.unknown,"missing_coverage":missing})
}
