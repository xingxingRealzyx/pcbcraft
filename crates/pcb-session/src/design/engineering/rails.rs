//! DC rail screening. The graph edges describe *current budgets*, not ideal
//! shorts across components. Mutually exclusive feeds are solved in different
//! runs. Sibling loads share one nodal solve per net, never one solve per tap.
use super::{Result, Value, json, layer_rule, n, power, rows, text};
use std::collections::{BTreeMap as Map, BTreeSet as Set};

type Loads = Map<String, f64>;
const MAX_CASES: usize = 128;

fn list<'a>(p: &'a Value, key: &str) -> Result<&'a [Value]> {
    match p.get(key) {
        Some(items) => items
            .as_array()
            .map(Vec::as_slice)
            .filter(|a| a.len() <= 1024)
            .ok_or_else(|| format!("{key} 必须是最多 1024 项的数组")),
        None => Ok(&[]),
    }
}

fn number(p: &Value, key: &str, fallback: f64, min: f64, max: f64) -> Result<f64> {
    p.get(key)
        .map_or(Some(fallback), Value::as_f64)
        .filter(|n| n.is_finite() && (min..=max).contains(n))
        .ok_or_else(|| format!("{key} 需要在 {min} 至 {max} 范围内"))
}

fn floor(p: &Value, key: &str, default: i64) -> Result<i64> {
    p.get(key)
        .map_or(Some(default), Value::as_i64)
        .filter(|w| (0..=2_000_000_000).contains(w))
        .ok_or_else(|| format!("{key} 需要非负整数纳米值"))
}

struct Pin<'a> {
    net: &'a str,
    part: &'a str,
    value: &'a str,
    label: &'a str,
    role: &'a str,
}
struct Pins<'a> {
    pins: Map<&'a str, Pin<'a>>,
    aliases: Map<&'a str, &'a str>,
}
fn str_at<'a>(o: &'a Value, k: &str) -> &'a str {
    o[k].as_str().unwrap_or("")
}

impl<'a> Pins<'a> {
    fn collect(data: &'a Value) -> Self {
        let mut symbols = Map::new();
        for net in data["nets"].as_array().into_iter().flatten() {
            for p in net["pins"].as_array().into_iter().flatten() {
                symbols.insert(
                    (
                        str_at(net, "name"),
                        str_at(p, "reference"),
                        str_at(p, "pin"),
                    ),
                    p,
                );
            }
        }
        let parts: Map<_, _> = rows(data)
            .filter(|o| o["type"] == "footprint")
            .map(|o| (str_at(o, "id"), o))
            .collect();
        let pads = rows(data).filter(|o| o["type"] == "pad" && !str_at(o, "net").is_empty());
        let mut counts = Map::new();
        let mut pins = Map::new();
        let mut aliases = Map::new();
        let pads: Vec<_> = pads.collect();
        for o in &pads {
            *counts.entry(str_at(o, "name")).or_insert(0usize) += 1;
        }
        for o in pads {
            let (id, name, net) = (str_at(o, "id"), str_at(o, "name"), str_at(o, "net"));
            let key = if name.is_empty() || counts[name] != 1 {
                id
            } else {
                name
            };
            if key.is_empty() {
                continue;
            }
            if !id.is_empty() {
                aliases.insert(id, key);
            }
            aliases.insert(key, key);
            let part = parts
                .get(str_at(o, "parent"))
                .copied()
                .unwrap_or(&Value::Null);
            let reference = part["name"]
                .as_str()
                .unwrap_or_else(|| name.split_once('-').map_or("", |s| s.0));
            let number = o["number"]
                .as_str()
                .unwrap_or_else(|| name.split_once('-').map_or("", |s| s.1));
            let pin = symbols
                .get(&(net, reference, number))
                .copied()
                .unwrap_or(&Value::Null);
            pins.insert(
                key,
                Pin {
                    net,
                    part: reference,
                    value: str_at(part, "value"),
                    label: str_at(pin, "name"),
                    role: str_at(pin, "electrical_type"),
                },
            );
        }
        Self { pins, aliases }
    }
    fn key(&self, v: &Value, field: &str) -> Result<&'a str> {
        let k = text(v, field)?;
        self.aliases
            .get(k)
            .copied()
            .ok_or_else(|| format!("找不到唯一的供电焊盘 {k}，请核对网络或指定图元 ID"))
    }
    fn load_map(&self, p: &Value, k: &str) -> Result<Loads> {
        let mut out = Loads::new();
        for v in list(p, k)? {
            let name = self.key(v, "pad")?;
            let amp = number(v, "current_a", -1., 0., 10_000.)?;
            if out.insert(name.to_owned(), amp).is_some() {
                return Err(format!("{k} 重复指定焊盘 {name}"));
            }
        }
        Ok(out)
    }

    // Use pin functions from the netlist (not package pin numbers or a
    // board-specific list of designators). Direction must be unambiguous.
    fn auto_links(&self) -> Vec<Link> {
        let mut parts: Map<&str, Vec<(&str, &Pin)>> = Map::new();
        for (&key, pin) in &self.pins {
            if !pin.part.is_empty() {
                parts.entry(pin.part).or_default().push((key, pin));
            }
        }
        let mut out = vec![];
        for (part, ps) in parts {
            let diode = part.starts_with('D') && ps.len() == 2;
            let mut inputs = ps.iter().filter(|(_, pin)| {
                if diode {
                    pin.label == "A"
                } else {
                    pin.role == "power_in" && matches!(pin.label, "VIN" | "IN")
                }
            });
            let mut outputs = ps.iter().filter(|(_, pin)| {
                if diode {
                    pin.label == "K"
                } else {
                    pin.role == "power_out" && matches!(pin.label, "VOUT" | "OUT")
                }
            });
            let (Some(&(input, a)), Some(&(output, b)), None, None) =
                (inputs.next(), outputs.next(), inputs.next(), outputs.next())
            else {
                continue;
            };
            if a.net == b.net || ground(a.net) || ground(b.net) {
                continue;
            }
            out.push(Link {
                input: input.into(),
                output: output.into(),
                ratio: 1.,
                idle: 0.,
                inferred: true,
            });
        }
        out
    }

    fn links(&self, p: &Value) -> Result<Vec<Link>> {
        if p.get("rail_links").is_none() {
            return Ok(self.auto_links());
        }
        let mut out = vec![];
        let mut seen = Set::new();
        for item in list(p, "rail_links")? {
            let (input, output) = (self.key(item, "input")?, self.key(item, "output")?);
            if self.pins[input].net == self.pins[output].net || !seen.insert(output) {
                return Err(format!("rail_links 节点 {output} 重复或未跨网络"));
            }
            out.push(Link {
                input: input.into(),
                output: output.into(),
                ratio: number(item, "ratio", 1., 1e-6, 1000.)?,
                idle: number(item, "quiescent_a", 0., 0., 1000.)?,
                inferred: false,
            });
        }
        Ok(out)
    }
}
fn ground(net: &str) -> bool {
    matches!(
        net.to_ascii_uppercase().as_str(),
        "GND" | "AGND" | "DGND" | "PGND" | "VSS" | "0V" | "0"
    )
}
struct Link {
    input: String,
    output: String,
    ratio: f64,
    idle: f64,
    inferred: bool,
}
#[derive(Clone)]
struct Case {
    source: String,
    origin: &'static str,
    loads: Loads,
    limit: f64,
    min_width: i64,
}
struct Plan<'a> {
    pins: Pins<'a>,
    cases: Map<String, Vec<Case>>,
    links: Vec<Link>,
    unknown: Map<String, Vec<String>>,
    warnings: Set<String>,
    missing: Vec<String>,
}

impl<'a> Plan<'a> {
    fn infer(
        pads: &[(&str, &Pin<'_>)],
        links: &[Link],
        default_limit: f64,
        default_width: i64,
    ) -> Vec<Case> {
        let mut options = vec![];
        // Prefer component output or identified connector. Each pin
        // of a multi-contact source is a separate single-feed case.
        let mut candidates: Vec<_> = pads
            .iter()
            .filter(|(k, pin)| pin.role == "power_out" || links.iter().any(|e| e.output == *k))
            .collect();
        if candidates.is_empty() {
            let ports: Vec<_> = pads
                .iter()
                .filter(|(_, pin)| pin.part.starts_with(['J', 'P', 'X']))
                .collect();
            candidates = ports
                .iter()
                .copied()
                .filter(|(_, pin)| {
                    let model = pin.value.to_ascii_uppercase();
                    pin.label == "VBUS"
                        || ["BEC", "POWER IN", "PWR IN", "DC IN"]
                            .iter()
                            .any(|s| model.contains(s))
                })
                .collect();
            if candidates.is_empty() && ports.len() == 1 {
                candidates = ports;
            }
        }
        for &(name, _) in candidates {
            options.push(Case {
                source: name.into(),
                origin: "inferred",
                loads: Loads::new(),
                limit: default_limit,
                min_width: default_width,
            });
        }
        options
    }
    fn discover(
        data: &Value,
        pins: &Pins<'_>,
        loads: &Loads,
        links: Vec<Link>,
        requested: &Map<String, Vec<Case>>,
    ) -> Result<(Set<String>, Vec<Link>)> {
        let mut nets: Set<String> = requested.keys().cloned().collect();
        for pad in loads.keys() {
            nets.insert(pins.pins[pad.as_str()].net.into());
        }
        for c in data["rules"]["net_classes"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if matches!(
                str_at(c, "name").to_ascii_uppercase().as_str(),
                "POWER" | "PWR" | "电源"
            ) {
                for net in c["nets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                {
                    if !ground(net) && pins.pins.values().any(|v| v.net == net) {
                        nets.insert(net.into());
                    }
                }
            }
        }
        for pin in pins.pins.values() {
            if !ground(pin.net)
                && (pin.role == "power_in"
                    || matches!(pin.net, "VBUS" | "VCC" | "VDD" | "VIN" | "VBAT")
                    || pin.net.starts_with('+'))
            {
                nets.insert(pin.net.to_owned());
            }
        }
        // Walk back from the requested rails. Do not introduce unrelated
        // signal/indicator diodes as power links.
        loop {
            let mut changed = false;
            for edge in &links {
                let upstream = pins.pins[edge.input.as_str()].net;
                let downstream = pins.pins[edge.output.as_str()].net;
                if !edge.inferred || nets.contains(downstream) {
                    changed |= nets.insert(upstream.to_owned());
                    changed |= nets.insert(downstream.to_owned());
                }
            }
            if !changed {
                break;
            }
        }
        if nets.len() > MAX_CASES {
            return Err("供电网络超过 128 路，请拆分分析".into());
        }
        let links: Vec<_> = links
            .into_iter()
            .filter(|e| nets.contains(pins.pins[e.output.as_str()].net))
            .collect();
        Ok((nets, links))
    }
    fn build(data: &'a Value, p: &Value) -> Result<Self> {
        let pins = Pins::collect(data);
        let links = pins.links(p)?;
        let loads = pins.load_map(p, "rail_loads")?;
        let default_limit = number(p, "max_drop_mv", 20., 0., 1e6)?;
        let default_width = floor(p, "rail_min_width_nm", 0)?;
        let mut requested = Map::<String, Vec<Case>>::new();
        let extra = list(p, "rail_cases")?;
        let mut warnings = Set::new();
        let mut missing = vec![];
        let primary = p.get("net").is_some() && !extra.iter().any(|c| c["net"] == p["net"]);
        for item in extra.iter().chain(primary.then_some(p)) {
            let net = text(item, "net")?;
            let source = pins.key(item, "source")?;
            let sinks = pins.load_map(item, "loads")?;
            if pins.pins[source].net != net
                || sinks.keys().any(|s| pins.pins[s.as_str()].net != net)
            {
                return Err(format!("{net} 的源或负载焊盘不在该网络"));
            }
            requested.entry(net.into()).or_default().push(Case {
                source: source.into(),
                origin: "specified",
                loads: sinks,
                limit: number(item, "max_drop_mv", default_limit, 0., 1e6)?,
                min_width: floor(item, "min_width_nm", default_width)?,
            });
        }
        let (nets, links) = Self::discover(data, &pins, &loads, links, &requested)?;
        let mut cases = Map::new();
        let mut unknown = Map::new();
        for net in &nets {
            let pads: Vec<_> = pins
                .pins
                .iter()
                .filter(|(_, v)| v.net == net)
                .map(|(&key, v)| (key, v))
                .collect();
            let mut options = requested.remove(net).unwrap_or_default();
            if options.is_empty() {
                options = Self::infer(&pads, &links, default_limit, default_width);
            }
            for c in &mut options {
                for (pad, &amp) in &loads {
                    if pins.pins[pad.as_str()].net == net {
                        c.loads.insert(pad.clone(), amp);
                    }
                }
                if c.loads.contains_key(&c.source) {
                    return Err(format!("{} 同时作为供电源与负载", c.source));
                }
            }
            let unassigned: Vec<_> = pads
                .into_iter()
                .filter(|(key, pin)| {
                    !pin.part
                        .strip_prefix('C')
                        .is_some_and(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
                        && (options.is_empty()
                            || !options.iter().all(|c| c.loads.contains_key(*key)))
                        && !options.iter().any(|c| c.source == *key)
                        && !links.iter().any(|e| e.input == *key || e.output == *key)
                })
                .map(|(key, _)| key.to_owned())
                .collect();
            if !unassigned.is_empty() {
                unknown.insert(net.clone(), unassigned);
            }
            if options.is_empty() {
                missing.push(net.clone());
                warnings.insert(format!("{net} 缺少明确供电源，请用 rail_cases 指定"));
            } else {
                cases.insert(net.clone(), options);
            }
        }
        if cases.values().flatten().any(|c| c.origin == "inferred") {
            warnings.insert("依据引脚功能和连接器型号推测供电源，多源按逐脚独供分别计算，需复核实际方向及分流。".into());
        }
        if links.iter().any(|l| l.inferred) {
            warnings.insert(
                "推断的跨网元件按 1∶1 传递电流，忽略静态电流。开关转换器需指定输入输出电流比。"
                    .into(),
            );
        }
        if !unknown.is_empty() {
            warnings.insert("未指定的支路负载没有计入电流，请复核 unknown_pads 并在 rail_loads 补上预算，包括外设和额外电源脚。".into());
        }
        if nets.is_empty() {
            warnings.insert("未发现电源网络，请指定供电工况。".into());
        }
        Ok(Self {
            pins,
            cases,
            links,
            unknown,
            warnings,
            missing,
        })
    }
}

// Accumulate sinks before solving their upstream source. An upstream
// network sees one load at each active converter input, including sibling
// branches; inactive OR-ing diodes do not draw the alternate source current.
fn fold(plan: &Plan, run: usize) -> Result<Map<String, Case>> {
    let mut id = run;
    let mut cases = Map::new();
    for (net, options) in &plan.cases {
        let index = id % options.len();
        id /= options.len();
        cases.insert(net.clone(), options[index].clone());
    }
    let mut waiting: Set<_> = cases.keys().cloned().collect();
    let mut parents = Map::new();
    for edge in &plan.links {
        let child = plan.pins.pins[edge.output.as_str()].net;
        if cases.get(child).is_some_and(|c| c.source == edge.output) {
            let parent = plan.pins.pins[edge.input.as_str()].net;
            parents.insert(child, (parent, edge));
        }
    }
    while !waiting.is_empty() {
        let Some(key) = waiting
            .iter()
            .find(|k| !parents.values().any(|(up, _)| *up == k.as_str()))
            .cloned()
        else {
            return Err("电源树存在回环，请检查 rail_links 的元件方向".into());
        };
        waiting.remove(&key);
        let Some((parent, edge)) = parents.remove(key.as_str()) else {
            continue;
        };
        let total = cases[&key].loads.values().sum::<f64>() * edge.ratio + edge.idle;
        let Some(target) = cases.get_mut(parent) else {
            continue;
        };
        if target.source == edge.input || target.loads.contains_key(&edge.input) {
            return Err(format!(
                "跨网输入 {} 已作为电源或负载声明，请避免重复计流",
                edge.input
            ));
        }
        if total > 10_000. || !total.is_finite() {
            return Err(format!("{parent} 输入电流超出求解范围"));
        }
        if total > 0. {
            target.loads.insert(edge.input.clone(), total);
        }
    }
    Ok(cases)
}

fn solve(data: &Value, p: &Value, plan: &Plan, net: &str, c: &Case) -> Value {
    let loads: Vec<_> = c
        .loads
        .iter()
        .map(|(pad, current)| json!({"pad":pad,"current_a":current}))
        .collect();
    let mut params =
        json!({"mode":"pi","net":net,"source":c.source,"loads":loads,"max_drop_mv":c.limit});
    for k in [
        "copper_um",
        "via_plating_um",
        "copper_temp_c",
        "pi_model",
        "sheet_cells",
    ] {
        if let Some(v) = p.get(k) {
            params[k] = v.clone();
        }
    }
    let mut result = match power::solve(data, &params) {
        Ok(mut solution) => solution["pi"].take(),
        Err(msg) => {
            json!({"net":net,"source":c.source,"loads":loads,"total_current_a":c.loads.values().sum::<f64>(),"status":"unsupported","passed":false,"message":msg})
        }
    };
    result["origin"] = json!(c.origin);
    result["limit_mv"] = json!(c.limit);
    result["min_width_nm"] = json!(c.min_width);
    result["unknown_pads"] = json!(plan.unknown.get(net).map_or(&[][..], Vec::as_slice));
    result
}

// Follow potential downhill from each failing load towards its source.
// The largest fixed via contribution along any supplying path is reserved
// separately. Proportional widening then covers the remaining copper budget
// for a tree. Re-solve meshes, rounded widths and geometry edits to verify.
fn width_factors(pi: &Value) -> Vec<f64> {
    let segments = pi["segments"].as_array().unwrap();
    let mut factors = vec![0.; segments.len()];
    let limit = pi["limit_mv"].as_f64().unwrap();
    let mut incoming = Map::<i64, Vec<(i64, usize)>>::new();
    let mut adj = Map::<i64, Vec<(i64, usize)>>::new();
    for (i, s) in segments.iter().enumerate() {
        let mut from = n(s, "from_node", -1);
        let mut to = n(s, "to_node", -1);
        let dv = s["drop_mv"].as_f64().unwrap();
        if dv.abs() < 1e-12 {
            continue;
        }
        if dv > 0. {
            std::mem::swap(&mut from, &mut to);
        }
        incoming.entry(to).or_default().push((from, i));
        adj.entry(from).or_default().push((to, i));
    }
    // Compute worst fixed drop through vias, by increasing potential drop.
    // Segment drops are gradients of the single nodal solution.
    let mut count: Map<_, _> = incoming
        .iter()
        .map(|(&node, edges)| (node, edges.len()))
        .collect();
    let mut pending: Vec<_> = adj
        .keys()
        .filter(|n| !count.contains_key(*n))
        .copied()
        .collect();
    let mut via = Map::<i64, f64>::new();
    while let Some(node) = pending.pop() {
        for &(child, i) in adj.get(&node).into_iter().flatten() {
            let mut v = via.get(&node).copied().unwrap_or(0.);
            if segments[i]["layer"] == "via" {
                v += segments[i]["drop_mv"].as_f64().unwrap().abs();
            }
            let best = via.entry(child).or_default();
            *best = best.max(v);
            let k = count.get_mut(&child).unwrap();
            *k -= 1;
            if *k == 0 {
                pending.push(child);
            }
        }
    }
    for load in pi["loads"].as_array().unwrap() {
        let drop = load["drop_mv"].as_f64().unwrap();
        let node = n(load, "node", -1);
        let fixed = via.get(&node).copied().unwrap_or(0.).min(drop);
        if limit <= fixed {
            continue;
        }
        let factor = (drop - fixed) / (limit - fixed);
        let mut stack = vec![node];
        while let Some(child) = stack.pop() {
            for &(parent, i) in incoming.get(&child).into_iter().flatten() {
                if factors[i] < factor {
                    factors[i] = factor;
                    stack.push(parent);
                }
            }
        }
    }
    factors
}

#[derive(Default)]
struct Demand {
    current: f64,
    ratio: f64,
    min: i64,
    sheet: bool,
}

// IPC-2221 historical external/internal trace curves, for screening only:
// https://www.digikey.com/en/resources/conversion-calculators/conversion-calculator-pcb-trace-width
fn thermal_width(amp: f64, copper_um: f64, rise: f64, internal: bool) -> i64 {
    let k = if internal { 0.024 } else { 0.048 };
    let area_mil2 = (amp / (k * rise.powf(0.44))).powf(1. / 0.725);
    (area_mil2 * 25.4 * 25_400. / copper_um).ceil() as i64
}
fn widths(
    data: &Value,
    p: &Value,
    scenarios: &[Value],
    warnings: &mut Set<String>,
) -> Result<Vec<Value>> {
    let copper = number(p, "copper_um", 35., 1., 500.)?;
    let rise = number(p, "rail_rise_c", 10., 1., 100.)?;
    let mut demand: Map<&str, Demand> = Map::new();
    for pi in scenarios.iter().filter(|pi| pi["status"] == "solved") {
        if pi["model"] == "sheet_dc" {
            // Heat bins are not centerline segments. Sheet current cannot be
            // attributed to a single track where it overlaps a copper pour.
            // Still enforce every explicit trace-width floor on this rail.
            for o in rows(data).filter(|o| o["type"] == "track" && o["net"] == pi["net"]) {
                let d = demand.entry(str_at(o, "id")).or_default();
                d.min = d.min.max(n(pi, "min_width_nm", 0));
                d.sheet = true;
            }
            if pi["passed"] == false {
                warnings.insert(format!(
                    "{} 片电阻网压降超限，请复核覆铜、铜颈和过孔",
                    pi["net"]
                ));
            }
            continue;
        }
        let ratios = width_factors(pi);
        let segments = pi["segments"].as_array().unwrap();
        if pi["passed"] == false && ratios.iter().all(|&x| x <= 1.) {
            warnings.insert(format!(
                "{} 压降预算不足，需检查过孔及供电拓扑，仅加宽走线可能无法达标",
                pi["net"]
            ));
        }
        for (i, s) in segments.iter().enumerate() {
            let amp = s["current_a"].as_f64().unwrap().abs();
            if s["layer"] == "via" || amp < 1e-9 {
                continue;
            }
            let d = demand.entry(str_at(s, "object_id")).or_default();
            d.current = d.current.max(amp);
            d.ratio = d.ratio.max(ratios[i]);
            d.min = d.min.max(n(pi, "min_width_nm", 0));
        }
    }
    let mut out = vec![];
    for o in rows(data).filter(|o| o["type"] == "track") {
        let id = str_at(o, "id");
        let Some(d) = demand.get(id) else { continue };
        let net = str_at(o, "net");
        let layer = super::layer(o);
        let width = n(o, "width", 250_000);
        let floor = d
            .min
            .max(layer_rule(&data["rules"], net, layer, "min_track_width"));
        let ceiling = layer_rule(&data["rules"], net, layer, "max_track_width");
        let copper =
            crate::design::stackup::copper_nm(data, layer).map_or(copper, |t| t as f64 / 1e3);
        let internal = !matches!(layer, "F.Cu" | "B.Cu");
        let thermal = thermal_width(d.current, copper, rise, internal);
        let drop = (width as f64 * d.ratio).ceil() as i64;
        let required = thermal.max(drop).max(floor);
        let conflict = ceiling > 0 && required > ceiling;
        if conflict {
            warnings.insert(format!(
                "{net} 的线宽需求超过规则上限，需调整供电拓扑或修改工况"
            ));
        }
        if !d.sheet
            && (d.current > 35.
                || rise < 10.
                || !(17.5..=105.).contains(&copper)
                || thermal > 10_160_000)
        {
            warnings.insert("温升经验式超出常用拟合范围，请使用热仿真和实测验证载流能力。".into());
        }
        out.push(json!({"object_id":id,"net":net,"layer":layer,"width_nm":width,
            "required_width_nm":required,"width_check":if d.sheet{"rule_only"}else{"centerline"},
            "current_a":(!d.sheet).then_some(d.current),"drop_width_nm":(!d.sheet).then_some(drop),"thermal_width_nm":(!d.sheet).then_some(thermal),"copper_um":copper,"internal":internal,
            "min_width_nm":floor,"max_width_nm":ceiling,"rule_conflict":conflict}));
    }
    Ok(out)
}

// The sum measures routing losses in mV along the selected chain; a regulator
// resets the voltage budget. Never use this sum as a load-voltage prediction.
fn path_drops(plan: &Plan, scenarios: &[Value], indices: &[usize]) -> Vec<Value> {
    let mut out = vec![];
    let sources: Map<_, _> = indices
        .iter()
        .map(|&i| (str_at(&scenarios[i], "source"), i))
        .collect();
    for &i in indices {
        let s = &scenarios[i];
        if s["status"] != "solved" {
            continue;
        }
        for load in s["loads"].as_array().into_iter().flatten() {
            let mut via = vec![i];
            let mut drop = load["drop_mv"].as_f64().unwrap();
            let mut curr = i;
            let mut complete = true;
            while let Some(edge) = plan
                .links
                .iter()
                .find(|e| e.output == str_at(&scenarios[curr], "source"))
            {
                let input = plan.pins.pins[edge.input.as_str()].net;
                let Some(&parent) = indices.iter().find(|&&k| scenarios[k]["net"] == input) else {
                    complete = false;
                    break;
                };
                let pi = &scenarios[parent];
                let Some(mv) = pi["loads"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|l| l["pad"] == edge.input)
                    .and_then(|l| l["drop_mv"].as_f64())
                else {
                    complete = false;
                    break;
                };
                drop += mv;
                curr = parent;
                via.push(parent);
            }
            if !plan
                .links
                .iter()
                .any(|e| load["pad"] == e.input && sources.contains_key(e.output.as_str()))
            {
                via.reverse();
                out.push(json!({"source":scenarios[curr]["source"],"pad":load["pad"],"scenario_indices":via,
                    "copper_drop_sum_mv":drop,"source_traced":complete}));
            }
        }
    }
    out
}

pub(super) fn analyze(data: &Value, p: &Value) -> Result<Value> {
    let mut plan = Plan::build(data, p)?;
    let count = plan.cases.values().try_fold(1usize, |n, v| {
        n.checked_mul(v.len())
            .filter(|&v| v <= MAX_CASES)
            .ok_or("独立供电组合超过 128 组，请指定输入源")
    })?;
    let mut scenarios = vec![];
    let mut runs = vec![];
    let mut paths = vec![];
    let mut best = -1.;
    let mut thermal_indices = vec![];
    let mut seen = Map::<String, usize>::new();
    let mut visited = Set::new();
    for index in 0..count {
        let cases = fold(&plan, index)?;
        let mut indices = vec![];
        for (net, c) in &cases {
            if c.loads.is_empty() {
                continue;
            }
            let key = json!([net, c.source, c.loads, c.limit, c.min_width]).to_string();
            let i = if let Some(&j) = seen.get(&key) {
                j
            } else {
                let j = scenarios.len();
                if j >= MAX_CASES {
                    return Err("供电求解工况超过 128 组，请指定输入源".into());
                }
                let pi = solve(data, p, &plan, net, c);
                if let Some(msg) = pi["message"].as_str() {
                    plan.warnings.insert(format!("{net}（{}）{msg}", c.source));
                }
                scenarios.push(pi);
                visited.insert(net.clone());
                seen.insert(key, j);
                j
            };
            indices.push(i);
        }
        if indices.is_empty()
            || runs
                .iter()
                .any(|r: &Value| r["scenario_indices"] == json!(indices))
        {
            continue;
        }
        let solved = indices.iter().all(|&i| scenarios[i]["status"] == "solved");
        let loss: f64 = indices
            .iter()
            .filter_map(|&i| scenarios[i]["copper_loss_w"].as_f64())
            .sum();
        let passed = indices.iter().all(|&i| scenarios[i]["passed"] == true);
        if solved && loss > best {
            best = loss;
            thermal_indices.clone_from(&indices);
        }
        paths.extend(path_drops(&plan, &scenarios, &indices));
        runs.push(json!({"scenario_indices":indices,"copper_loss_w":loss,"passed":passed,"solved":solved}));
    }
    for net in plan.cases.keys().filter(|k| !visited.contains(*k)) {
        plan.missing.push(net.clone());
        plan.warnings
            .insert(format!("{net} 无有效负载预算，未执行直流求解"));
    }
    let tracks = widths(data, p, &scenarios, &mut plan.warnings)?;
    let suggestions: Vec<_> = tracks
        .iter()
        .filter(|v| n(v, "required_width_nm", 0) > n(v, "width_nm", 0))
        .collect();
    let solved = !scenarios.is_empty() && scenarios.iter().all(|v| v["status"] == "solved");
    let complete = solved && plan.missing.is_empty() && plan.warnings.is_empty();
    let passed = solved && suggestions.is_empty() && scenarios.iter().all(|v| v["passed"] == true);
    let unknown: Vec<_> = plan.unknown.values().flatten().collect();
    let links:Vec<_>=plan.links.iter().map(|e|json!({"input":e.input,"output":e.output,"ratio":e.ratio,"quiescent_a":e.idle,"inferred":e.inferred})).collect();
    Ok(
        json!({"passed":passed,"complete":complete,"screening_only":true,"backend":"cpu",
        "unknown_pads":unknown,"unmodeled_nets":plan.missing,"warnings":plan.warnings,"links":links,
        "scenarios":scenarios,"runs":runs,"paths":paths,"thermal_indices":thermal_indices,
        "tracks":tracks,"suggestions":suggestions,"rail_rise_c":p["rail_rise_c"].as_f64().unwrap_or(10.),
        "assumptions":"直流逐网求解。跨元件合计仅为各段铜降之和，不表示稳压器输出偏差，未计入二极管压降、地回路及交流响应。纯走线按所在层铜厚、IPC-2221 经验式和路径压降估算线宽。片电阻网只校验线宽下限，需按网格热点复核铜颈及温升。"}),
    )
}
