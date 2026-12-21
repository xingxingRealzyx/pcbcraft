//! Coverage follows electrical intent and physical contacts. Neither trace
//! angles nor the number of vertices in a routed polyline identify a load.
use super::{BTreeMap, BTreeSet, Circuit, Names, Value, circuit::ground, json, rows, text};
use crate::design::workflow::simulation;

#[derive(Default)]
struct Terminals {
    pins: Names,
    loads: Names,
    aliases: BTreeMap<String, String>,
    outputs: Names,
}

impl Terminals {
    fn resolve(&self, pad: &str) -> Option<&String> {
        self.pins.get(pad).or_else(|| self.aliases.get(pad))
    }

    fn task(&self, net: &str, cases: &[Value], required: bool) -> Value {
        let mut names = Names::new();
        let mut sources = BTreeMap::<_, BTreeSet<_>>::new();
        let mut sinks = BTreeMap::<_, BTreeSet<_>>::new();
        for case in cases {
            let p = &case["params"];
            if p["mode"] != "si"
                || p["signal_net"] != net
                || p.get("negative_net").is_some()
                || !p["branch_load_pf"]
                    .as_f64()
                    .is_some_and(|v| (0.0..=1e4).contains(&v))
                || !p["max_overshoot_pct"].is_number()
            {
                continue;
            }
            let (Some(from), Some(to)) = (
                self.resolve(text(p, "from_pad")),
                self.resolve(text(p, "to_pad")),
            ) else {
                continue;
            };
            if from == to || (!self.outputs.is_empty() && !self.outputs.contains(from)) {
                continue;
            }
            names.insert(text(case, "name").into());
            sources.entry(from).or_default().insert(to);
            sinks.entry(to).or_default().insert(from);
        }
        // A driven fan-out and a set of alternate drivers into one receiver
        // are both valid. A chain of unrelated paths is not full coverage.
        let covered = sources
            .values()
            .chain(sinks.values())
            .any(|others| others.len() + 1 == self.pins.len());
        json!({
            "id":format!("si:branches:{net}"),"domain":"branched_signal","required":required,
            "reason":if required {"逐一仿真公共驱动端或接收端与其余端点之间的路径，明确支路负载与过冲限值"}
                else {"请核对多端信号的收发关系和切换速度，按实际用途配置 SI 工况"},
            "checks":["si","branch_load_pf","max_overshoot_pct"],"nets":[net],
            "terminals":self.pins,"shunts":self.loads,"outputs":self.outputs,"cases":names,
            "status":if !required {"REVIEW"} else if covered {"COVERED"} else {"MISSING"}
        })
    }
}

fn contacts(
    plan: &Value,
    board: Option<&Value>,
    circuit: &Circuit,
    supplies: &Names,
) -> BTreeMap<String, Terminals> {
    let mut nets = BTreeMap::<String, Terminals>::new();
    let rail = |net: &str| supplies.contains(net) || ground(&net.to_ascii_uppercase());
    if let Some(data) = board {
        let owners: BTreeMap<_, _> = rows(&data["objects"])
            .iter()
            .filter(|o| o["type"] == "footprint")
            .map(|o| (text(o, "id"), text(o, "name")))
            .collect();
        for pad in rows(&data["objects"]) {
            let net = text(pad, "net");
            if pad["type"] != "pad" || pad["intentional_nc"] == true || net.is_empty() || rail(net)
            {
                continue;
            }
            let id = text(pad, "id");
            let name = pad["name"].as_str().filter(|s| !s.is_empty()).unwrap_or(id);
            let owner = owners.get(text(pad, "parent")).copied().unwrap_or_default();
            let t = nets.entry(net.into()).or_default();
            // A passive to a rail is an attached load. A series component
            // terminating this copper net remains a path endpoint.
            if circuit.omitted.contains(owner)
                || circuit
                    .passive_nets
                    .get(owner)
                    .is_some_and(|ns| ns.iter().any(|n| rail(n)))
            {
                t.loads.insert(name.into());
            } else {
                t.pins.insert(name.into());
                if !id.is_empty() {
                    t.aliases.insert(id.into(), name.into());
                }
            }
        }
        for net in rows(&data["nets"]) {
            if let Some(t) = nets.get_mut(text(net, "name")) {
                for pin in rows(&net["pins"]) {
                    let name = format!("{}-{}", text(pin, "reference"), text(pin, "pin"));
                    if pin["electrical_type"] == "output" && t.pins.contains(&name) {
                        t.outputs.insert(name);
                    }
                }
            }
        }
    } else if let Some(pins) = plan["required_pins"].as_object() {
        // The pre-layout plan has no part types. Treat two-pin connections
        // to a rail provisionally as loads. Verify against real footprints.
        let mut parts = BTreeMap::<_, Vec<_>>::new();
        for (pin, v) in pins {
            if let (Some((part, _)), Some(net)) = (pin.rsplit_once('-'), v.as_str()) {
                parts.entry(part).or_default().push(net);
            }
        }
        for (pin, v) in pins {
            let Some(net) = v.as_str().filter(|n| !rail(n)) else {
                continue;
            };
            let t = nets.entry(net.into()).or_default();
            let peers = pin.rsplit_once('-').and_then(|(part, _)| parts.get(part));
            if peers.is_some_and(|ns| ns.len() == 2 && ns.iter().any(|n| rail(n))) {
                t.loads.insert(pin.clone());
            } else {
                t.pins.insert(pin.clone());
            }
        }
    }
    nets
}

pub(super) fn coverage(
    plan: &Value,
    board: Option<&Value>,
    circuit: &Circuit,
    tasks: &mut Vec<Value>,
) {
    let cases = rows(&plan["policy"]["simulations"]);
    let mut supplies = circuit.power.clone();
    let mut paired = Names::new();
    let mut monitored = circuit.memory.clone();
    let mut timed = Names::new();
    for (p, n) in &circuit.pairs {
        paired.extend([p.clone(), n.clone()]);
    }
    for case in cases {
        let p = &case["params"];
        match text(p, "mode") {
            "si" if p.get("negative_net").is_none() => {
                monitored.insert(text(p, "signal_net").into());
            }
            "si" => paired.extend([text(p, "signal_net").into(), text(p, "negative_net").into()]),
            "pi" => {
                supplies.insert(text(p, "net").into());
            }
            _ => {}
        }
    }
    let mut rules = BTreeMap::new();
    let data = board.unwrap_or(&Value::Null);
    for r in [&plan["policy"], &plan["routing_rules"], &data["rules"]] {
        for pair in rows(&r["differential_pairs"]) {
            rules.insert(
                (text(pair, "positive"), text(pair, "negative")),
                pair.clone(),
            );
        }
        timed.extend(
            rows(&r["clock_nets"])
                .iter()
                .filter_map(Value::as_str)
                .map(String::from),
        );
        for group in rows(&r["routing_groups"]) {
            if group["synchronized"] == true
                || group.get("max_delay_ps").is_some()
                || group.get("max_skew_nm").is_some()
            {
                timed.extend(
                    rows(&group["nets"])
                        .iter()
                        .filter_map(Value::as_str)
                        .map(String::from),
                );
            }
        }
    }
    for (net, t) in contacts(plan, board, circuit, &supplies) {
        if paired.contains(&net) || circuit.radio.contains(&net) || t.pins.len() < 2 {
            continue;
        }
        let monitor = monitored.contains(&net);
        if t.pins.len() >= 3 || (monitor && !t.loads.is_empty()) {
            tasks.push(t.task(&net, cases, monitor || timed.contains(&net)));
        }
    }
    if board.is_some() && !rules.is_empty() {
        tasks.extend(simulation::branch_tasks(
            data,
            &rules.into_values().collect::<Vec<_>>(),
            cases,
        ));
    }
}
