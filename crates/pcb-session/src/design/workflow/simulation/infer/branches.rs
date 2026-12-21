//! Case coverage is distinct from solving the circuit. A reversible contact
//! must be exercised as a complete pair against a single common boundary.
use super::{BTreeSet, Contacts, Group, Pins, Value, endpoints, json, label};

fn terminal([p, n]: Pins<'_>) -> Value {
    json!({"positive":label(p),"negative":label(n),"positive_id":p["id"],"negative_id":n["id"]})
}

fn eligible(case: &Value, nets: [&str; 2]) -> bool {
    let p = &case["params"];
    p["mode"] == "si"
        && p["signal_net"] == nets[0]
        && p["negative_net"] == nets[1]
        && p["branch_load_pf"].is_number()
        && p["max_overshoot_pct"].is_number()
        && p["max_skew_ps"].is_number()
        && super::super::validate(std::slice::from_ref(case)).is_ok()
}

pub(in crate::design) fn branch_tasks(
    data: &Value,
    pairs: &[Value],
    cases: &[Value],
) -> Vec<Value> {
    let contacts = Contacts::new(data);
    let mut seen = BTreeSet::new();
    let mut out = vec![];
    for pair in pairs {
        let (Some(p), Some(n)) = (pair["positive"].as_str(), pair["negative"].as_str()) else {
            continue;
        };
        let nets = [p, n];
        if p.is_empty() || n.is_empty() || p == n || !seen.insert(nets) {
            continue;
        }
        // Do not turn ordinary multi-drop buses into reversible interfaces.
        // Keep positive evidence of alternate contacts even if other pads
        // prevent establishing a unique common terminal.
        let mut terminals = vec![];
        for owner in contacts.owners(p) {
            let pads = &contacts.parts[owner];
            let pins: Group<'_> =
                nets.map(|net| pads.iter().copied().filter(|o| o["net"] == net).collect());
            if pins[0].len() >= 2 && pins[0].len() == pins[1].len() {
                if let Some(options) = contacts.alternatives(owner, &pins) {
                    terminals.extend(options);
                }
            }
        }
        if terminals.is_empty() {
            continue;
        }
        let common = contacts
            .groups(nets, &pair["reference_net"], usize::MAX)
            .and_then(|groups| endpoints(groups, &contacts, nets, pairs))
            .filter(|paths| paths.len() == terminals.len())
            .map(|paths| paths[0].0);
        let mut matches = [vec![None; terminals.len()], vec![None; terminals.len()]];
        if let Some(start) = common {
            for case in cases.iter().filter(|c| eligible(c, nets)) {
                let name = case["name"].as_str().unwrap_or_default();
                if cases
                    .iter()
                    .filter(|c| c["name"].as_str().is_some_and(|s| s.trim() == name.trim()))
                    .count()
                    != 1
                {
                    continue;
                }
                let params = &case["params"];
                let from = |[a, b]: Pins<'_>| {
                    contacts.matches(a, &params["from_pad"])
                        && contacts.matches(b, &params["negative_from_pad"])
                };
                let to = |[a, b]: Pins<'_>| {
                    contacts.matches(a, &params["to_pad"])
                        && contacts.matches(b, &params["negative_to_pad"])
                };
                for (i, &end) in terminals.iter().enumerate() {
                    if from(start) && to(end) {
                        matches[0][i].get_or_insert(name);
                    }
                    if to(start) && from(end) {
                        matches[1][i].get_or_insert(name);
                    }
                }
            }
        }
        // Never union complementary directions: each complete set must use
        // either the common source or the common receiver for both legs.
        let count = |m: &[Option<&str>]| m.iter().flatten().count();
        let reversed = count(&matches[1]) > count(&matches[0]);
        let selected = &matches[usize::from(reversed)];
        let missing: Vec<_> = terminals
            .iter()
            .zip(selected)
            .filter(|(_, name)| name.is_none())
            .map(|(&pins, _)| terminal(pins))
            .collect();
        let cases: Vec<_> = selected.iter().flatten().collect();
        out.push(json!({
            "id":format!("si:branches:{p}:{n}"), "domain":"branched_differential", "required":true,
            "checks":["si","branch_load_pf","max_skew_ps","max_overshoot_pct"],
            "reason": if common.is_some() {"每组差分触点需以同一对焊盘为源端或接收端，逐组声明分支负载、时差和过冲限值"}
                else {"已识别多组差分触点，无法唯一确定公共端和配对，请核对焊盘归属及串联器件两侧的差分规则"},
            "nets":nets, "common_terminal":common.map(terminal),
            "terminals":terminals.into_iter().map(terminal).collect::<Vec<_>>(),
            "cases":cases, "missing_terminals":missing,
            "status":if missing.is_empty() {"COVERED"} else {"MISSING"}
        }));
    }
    out
}
