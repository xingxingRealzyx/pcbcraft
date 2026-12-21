//! A bare ANT pin may feed a coax connector, a chip antenna or a printed
//! radiator. Follow series matching components and look for open copper.
use super::{BTreeMap, Circuit, Names, Value, circuit::ground, contains_any, json, rows, text};
use crate::design::{geometry, routing};
use std::collections::VecDeque;

pub(super) struct Scope {
    pub required: bool,
    pub nets: Names,
    pub detected: Names,
    pub unknown: Vec<String>,
    pub full_board: Names,
}

pub(super) fn printed(s: &str) -> bool {
    let normalized: String = s
        .to_ascii_uppercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    contains_any(
        &normalized,
        &[
            "PCBANTENNA",
            "ANTENNAONPCB",
            "ONBOARDANTENNA",
            "PRINTEDANTENNA",
            "PRINTEDMONOPOLE",
            "ETCHEDMONOPOLE",
            "MEANDERANTENNA",
            "INVERTEDFANTENNA",
            "PIFAANTENNA",
            "TRACEANTENNA",
            "PRINTEDLOOP",
            "PRINTEDPATCH",
            "COPPERANTENNA",
            "PCBPATCH",
            "PCBLOOP",
            "ETCHANTENNA",
            "ETCHEDANTENNA",
            "板载环形天线",
            "PCB环形天线",
            "PCB贴片天线",
            "铜箔天线",
            "覆铜天线",
            "PCB天线",
            "板载天线",
            "板上天线",
            "印刷天线",
            "印制天线",
            "蚀刻天线",
            "走线天线",
            "倒F天线",
            "折线天线",
            "板载单极子",
        ],
    ) && !contains_any(
        &normalized,
        &[
            "NOPCBANTENNA",
            "NOONBOARDANTENNA",
            "WITHOUTPCBANTENNA",
            "WITHOUTONBOARDANTENNA",
            "无板载天线",
            "无PCB天线",
            "不用PCB天线",
            "不要板载天线",
            "不要PCB天线",
            // A module's integrated radiator is outside the host PCB.
            // Actual copper on the board is inspected independently.
            "MODULEWITHPCBANTENNA",
            "MODULEWITHAPCBANTENNA",
            "MODULEWITHONBOARDANTENNA",
            "MODULEWITHPRINTEDANTENNA",
            "模组自带PCB天线",
            "模块自带PCB天线",
            "模组集成PCB天线",
            "模块集成PCB天线",
            "天线的模组",
            "天线的模块",
        ],
    )
}

fn radio_name(net: &str) -> (bool, bool) {
    let upper = net.to_ascii_uppercase();
    let tokens = upper
        .split(|c: char| !c.is_alphanumeric())
        .collect::<Vec<_>>();
    if tokens.iter().any(|s| {
        matches!(
            *s,
            "CTRL" | "EN" | "SEL" | "SW" | "DET" | "VDD" | "VDDA" | "VCC" | "PWR" | "BIAS"
        )
    }) {
        return (false, false);
    }
    let antenna = upper.contains("天线")
        || tokens.iter().any(|s| {
            ["ANT", "ANTENNA", "PCBANT", "ANTFEED"]
                .iter()
                .any(|prefix| {
                    s.strip_prefix(prefix)
                        .is_some_and(|suffix| suffix.bytes().all(|b| b.is_ascii_digit()))
                })
        });
    (
        antenna,
        antenna || tokens.contains(&"RF") || tokens.contains(&"RFIO") || upper.contains("射频"),
    )
}

fn signal(net: &str, circuit: &Circuit) -> bool {
    !ground(&net.to_ascii_uppercase()) && !circuit.power.contains(net)
}

fn candidates(circuit: &Circuit) -> Names {
    let mut nets = circuit.radio.clone();
    nets.extend(circuit.printed_parts.values().flatten().cloned());
    nets.extend(circuit.nets.iter().filter(|n| radio_name(n).1).cloned());
    nets.retain(|n| signal(n, circuit));
    // Do not follow shunt components into a common supply/ground plane.
    let mut neighbors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for [a, b] in &circuit.passives {
        if signal(a, circuit) && signal(b, circuit) {
            neighbors.entry(a).or_default().push(b);
            neighbors.entry(b).or_default().push(a);
        }
    }
    let mut queue: VecDeque<_> = nets.iter().cloned().collect();
    while let Some(net) = queue.pop_front() {
        if let Some(next) = neighbors.get(net.as_str()) {
            for &n in next {
                if nets.insert(n.into()) {
                    queue.push_back(n.into());
                }
            }
        }
    }
    nets
}

/// A degree-one endpoint must also be clear of pads, vias and T-junctions.
/// This is a routing clue, not a connectivity or tuning verdict.
fn radiator(objects: &[&Value], antenna_hint: bool) -> Option<&'static str> {
    if antenna_hint
        && objects.iter().any(|o| {
            o["type"] == "zone"
                && (!rows(&o["filled_polygons"]).is_empty() || rows(&o["points"]).len() >= 3)
        })
    {
        return Some("feed_copper_zone");
    }
    let mut edges = 0;
    let mut ends = BTreeMap::new();
    for &o in objects.iter().filter(|o| o["type"] == "track") {
        edges += 1;
        let layer = geometry::layer_name(text(o, "layer"));
        for (x, y) in [("x", "y"), ("x2", "y2")] {
            if let (Some(x), Some(y)) = (o[x].as_i64(), o[y].as_i64()) {
                ends.entry((x, y, layer))
                    .and_modify(|tip| *tip = None)
                    .or_insert(Some(o));
            }
        }
    }
    // Three or more segments with at least as many edges as vertices
    // contain a cycle. Keep this heuristic restricted to antenna feeds.
    if antenna_hint && edges >= 3 && ends.len() >= 3 && edges >= ends.len() {
        return Some("feed_loop");
    }
    let open = ends.into_iter().any(|((x, y, layer), tip)| {
        tip.is_some_and(|o| {
            !objects.iter().any(|&item| {
                !std::ptr::eq(item, o)
                    && routing::on_layer(item, layer)
                    && geometry::covers(item, [x, y])
            })
        })
    });
    open.then_some("open_rf_trace")
}

fn inspect(
    board: &Value,
    circuit: &Circuit,
    radio: &Names,
    objective: bool,
    has_design: bool,
) -> (BTreeMap<String, &'static str>, Vec<String>) {
    let mut copper: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for o in rows(&board["objects"]) {
        let net = text(o, "net");
        if radio.contains(net) && matches!(text(o, "type"), "track" | "pad" | "via" | "zone") {
            copper.entry(net).or_default().push(o);
        }
    }
    let mut feeds = BTreeMap::new();
    let mut unknown = vec![];
    for (part, terminals) in &circuit.printed_parts {
        let mut found = false;
        for net in terminals.intersection(radio) {
            let source = if part.starts_with("track:") {
                "antenna_keepout_nm"
            } else {
                "printed_antenna"
            };
            feeds.insert(net.clone(), source);
            found = true;
        }
        if !found {
            unknown.push(format!("{part} 标明印制天线，但无法确认馈电网络"));
        }
    }
    for net in radio {
        let upper = net.to_ascii_uppercase();
        let named = radio_name(net).0;
        if !circuit.outlets.contains(net) {
            if printed(net) || upper.starts_with("PCB_ANT") || upper.starts_with("PCBANT") {
                feeds.entry(net.clone()).or_insert("printed_net");
            } else if let Some(kind) = copper
                .get(net.as_str())
                .and_then(|v| radiator(v, named || objective))
            {
                feeds.entry(net.clone()).or_insert(kind);
            }
        }
    }
    if objective && feeds.is_empty() {
        for n in radio
            .iter()
            .filter(|n| radio_name(n).0 && !circuit.outlets.contains(*n))
        {
            feeds.insert(n.clone(), "antenna_intent");
        }
        // A pre-layout study can designate an arbitrary net before copper
        // exists. Its physical match is checked against the assembled PCB.
        if feeds.is_empty() && !has_design {
            unknown.push("设计目标包含印制天线，但无法从网络或铜线独立确认馈点".into());
        }
    }
    (feeds, unknown)
}

pub(super) fn infer(
    plan: &Value,
    board: Option<&Value>,
    circuit: &Circuit,
    tasks: &mut Vec<Value>,
) -> Scope {
    let designs = rows(&plan["antenna_designs"]);
    let mut nets: Names = designs.iter().map(|d| text(d, "net").into()).collect();
    let radio = candidates(circuit);
    let intent = text(plan, "objective");
    let objective = printed(intent);
    let (feeds, unknown) = inspect(
        board.unwrap_or(&Value::Null),
        circuit,
        &radio,
        objective,
        !designs.is_empty(),
    );
    let detected: Names = feeds.keys().cloned().collect();
    nets.extend(detected.iter().cloned());
    let required = !unknown.is_empty() || !nets.is_empty();
    if required {
        let covered = unknown.is_empty()
            && !designs.is_empty()
            && nets.iter().all(|n| designs.iter().any(|d| d["net"] == *n));
        tasks.push(json!({"id":"antenna","domain":"antenna","required":true,
            "reason":if objective {"设计目标包含板载天线"} else if !detected.is_empty()||!unknown.is_empty() {"识别到印制天线器件或射频辐射结构"} else {"已明确声明前置天线设计"},
            "nets":nets,"inference":feeds,"checks":["project.antenna","design_conditions"],
            "status":if covered {"NEEDS_EVIDENCE"} else {"NEEDS_DESIGN"},
            "cases":designs.iter().map(|d| d.get("name").unwrap_or(&d["net"])).collect::<Vec<_>>()}));
    }
    if !radio.is_empty()
        || !circuit.antennas.is_empty()
        || required
        || contains_any(&intent.to_ascii_uppercase(), &["ANTENNA", "天线"])
    {
        tasks.push(json!({"id":"review:rf","domain":"rf","required":false,
            "reason":"核对射频链路、匹配器件、叠层、阻抗与连续参考地，确认终端形式",
            "nets":radio,"references":circuit.antennas,
            "checks":["impedance","matching","reference_continuity"],"status":"REVIEW","cases":[]}));
    }
    // Explicit full-board cases retain their own evidence obligations. A
    // simulation of the assembled board cannot supply a prior design.
    let cases = rows(&plan["rf_cases"]);
    let full_board: Names = cases.iter().map(|c| text(c, "net").into()).collect();
    if !cases.is_empty() {
        let names: Vec<_> = cases.iter().map(|c| &c["name"]).collect();
        tasks.push(
            json!({"id":"full_board_rf","domain":"full_board_rf","required":true,
            "reason":"计划明确要求整板射频复核","nets":full_board,
            "checks":["emcraft","convergence","s11","radiation"],
            "status":"NEEDS_EVIDENCE","cases":names}),
        );
    }
    Scope {
        required,
        nets,
        detected,
        unknown,
        full_board,
    }
}
