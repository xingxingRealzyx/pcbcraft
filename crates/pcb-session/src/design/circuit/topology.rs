//! Translate sealed primitives and reviewed model ports. The generated identifiers
//! are private to the solver: schematic names need not be ASCII or case-foldable.
use super::{Analysis, Result, Setup, rows, spice};
use crate::design::text;
use crate::library::bundle_geometry;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::sync::Arc;

#[derive(Serialize)]
pub(super) struct Component {
    reference: String,
    part_id: String,
    model_key: String,
    value: String,
    element: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    value_si: Option<f64>,
    pins: Vec<String>,
    #[serde(skip)]
    model: Option<Arc<spice::Model>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    spice: Option<Value>,
    branch: Option<String>,
}

impl Component {
    pub(super) fn passive(&self, reference: &str) -> Option<(&str, f64)> {
        if self.reference == reference && matches!(self.element, "R" | "L" | "C") {
            Some((self.branch.as_deref()?, self.value_si?))
        } else {
            None
        }
    }
}

pub(super) struct Circuit {
    pub components: Vec<Component>,
    pub has_spice: bool,
    // Exact for nominal circuits. Only the engine knows the final number
    // of internal nodes and storage branches after subcircuit expansion.
    pub unknowns: usize,
    pub nodes: BTreeMap<String, String>,
    pub deck: String,
    pub voltage: Option<String>,
    pub current: Option<String>,
    pub boundary: Vec<Value>,
}

impl Circuit {
    /// Preserve the exact spelling of each reviewed primitive. A model name can
    /// recur in many instances, so collect its local identifiers only once.
    pub(super) fn noise_sources(&self) -> BTreeMap<String, &str> {
        let mut sources = BTreeMap::new();
        for (index, c) in self.components.iter().enumerate() {
            let k = index + 1;
            if let Some(model) = &c.model {
                for path in &model.noise {
                    let local = path.rsplit(':').next().unwrap();
                    sources.insert(format!("{}:X{k}:{path}", &local[..1]), c.reference.as_str());
                }
            } else if c.element == "R" {
                sources.insert(format!("R{k}"), c.reference.as_str());
            }
        }
        sources
    }
}

// Same SI convention as craft-library nominal. The native R_0603 template
// predates the unit field and uses "10k" without an ohm sign.
pub(in crate::design) fn nominal(kind: &str, value: &str) -> Option<(&'static str, f64)> {
    let (element, raw) = match kind {
        "resistor" => ("R", value.strip_suffix('Ω').unwrap_or(value)),
        "capacitor" => ("C", value.strip_suffix('F')?),
        "inductor" => ("L", value.strip_suffix('H')?),
        _ => return None,
    };
    let unit = raw.chars().last()?;
    let scale = match unit {
        'p' => 1e-12,
        'n' => 1e-9,
        'u' | 'μ' | 'µ' => 1e-6,
        'm' => 1e-3,
        'k' | 'K' => 1e3,
        'M' => 1e6,
        '0'..='9' => 1.,
        _ => return None,
    };
    let number = if unit.is_ascii_digit() {
        raw
    } else {
        raw.strip_suffix(unit)?
    };
    let si = number.parse::<f64>().ok()? * scale;
    if element == "R" && si == 0. && number.chars().all(|c| matches!(c, '0' | '.')) {
        Some(("jumper", 0.))
    } else {
        (si > 0. && (si * 1e12).is_finite()).then_some((element, si))
    }
}

type PinMap = BTreeMap<String, BTreeMap<String, String>>;

fn pin_map(nl: &Value) -> Result<PinMap> {
    let mut seen = BTreeSet::new();
    let mut terminals = PinMap::new();
    for net in rows(nl, "nets") {
        let name = text(net, "name")?;
        if !seen.insert(name) {
            return Err(format!("网络名称重复，请显式命名 · {name}"));
        }
        for pin in rows(net, "pins") {
            let reference = text(pin, "reference")?;
            let id = text(pin, "pin")?;
            let pins = terminals.entry(reference.to_owned()).or_default();
            if pins.insert(id.to_owned(), name.to_owned()).is_some() {
                return Err(format!("引脚编号重复 · {reference}.{id}"));
            }
        }
    }
    Ok(terminals)
}

fn component(
    obj: &Value,
    item: &Value,
    data: &Value,
    terminals: &PinMap,
    library: Option<&mut spice::Library>,
) -> Result<Component> {
    let reference = text(obj, "name")?;
    if obj["dnp"] == true {
        return Err(format!("{reference} 标记为不装配，请从支路中排除"));
    }
    if item["origin"]["baseline"] != true || item["id"] != obj["id"] {
        return Err(format!(
            "{reference} 未绑定当前自有库或实例已更改，请先核对器件来源"
        ));
    }
    let key = text(obj, "model_key")?;
    let model = &data["models"][key];
    let symbol = bundle_geometry(model, "symbol")?;
    let value = text(&model["manifest"]["part"], "value")?;
    if obj["value"] != value || obj["symbol_kind"] != symbol["kind"] {
        return Err(format!(
            "{reference} 的实例值或符号与库不符，请核对标称值 {value}"
        ));
    }
    let nominal = nominal(text(&symbol, "kind")?, value);
    let binding = if nominal.is_none() {
        library
            .map(|l| l.resolve(&model["manifest"]))
            .transpose()?
            .flatten()
    } else {
        None
    };
    let nets = terminals
        .get(reference)
        .ok_or_else(|| format!("{reference} 缺少网络连接"))?;
    let (element, value_si, pins) = if let Some(model) = &binding {
        let mut covered = BTreeSet::new();
        let mut pins = Vec::new();
        for port in &model.ports {
            let pin = &port.symbol_pin;
            if !covered.insert(pin) || !nets.contains_key(pin) {
                return Err(format!("{reference} 的 SPICE 模型引脚重复或未连接 · {pin}"));
            }
            pins.push(nets[pin].clone());
        }
        if covered.len() != nets.len() || covered.len() != rows(&symbol, "pins").count() {
            return Err(format!("{reference} 的 SPICE 模型未覆盖全部符号引脚"));
        }
        ("X", None, pins)
    } else {
        let (element, si) = nominal.ok_or_else(|| {
            format!(
                "{reference} 缺少已复核的电路模型（{value}），请核对自有库或明确选择 R/L/C 支路"
            )
        })?;
        if nets.len() != 2 || !nets.contains_key("1") || !nets.contains_key("2") {
            return Err(format!("{reference} 须有且仅有两个引脚 1、2"));
        }
        (
            element,
            Some(si),
            vec![nets["1"].clone(), nets["2"].clone()],
        )
    };
    Ok(Component {
        reference: reference.to_owned(),
        part_id: text(obj, "component_id")?.to_owned(),
        model_key: key.to_owned(),
        value: value.to_owned(),
        element,
        value_si,
        pins,
        spice: binding.as_deref().map(|m| json!(m)),
        model: binding,
        branch: None,
    })
}

// Disjoint sets on node indices. Always prefer the earlier node so ground
// remains index 0, even when a chain of 0 Ω links joins a return path.
struct Groups(Vec<usize>);

impl Groups {
    fn new(count: usize) -> Self {
        Self((0..count).collect())
    }
    fn root(&mut self, mut x: usize) -> usize {
        while self.0[x] != x {
            self.0[x] = self.0[self.0[x]];
            x = self.0[x];
        }
        x
    }
    fn join(&mut self, a: usize, b: usize) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        self.0[a.max(b)] = a.min(b);
        a != b
    }
}

fn node_names(setup: &Setup, components: &[Component]) -> Result<BTreeMap<String, String>> {
    let names: BTreeSet<_> = components.iter().flat_map(|c| &c.pins).collect();
    for n in [&setup.drive, &setup.ground] {
        if !names.contains(n) {
            return Err(format!("激励或参考地未接入所选器件 · {n}"));
        }
    }
    let mut map = BTreeMap::from([(&setup.ground, 0)]);
    for name in names {
        let index = map.len();
        map.entry(name).or_insert(index);
    }
    let mut groups = Groups::new(map.len());
    for c in components.iter().filter(|c| c.element == "jumper") {
        groups.join(map[&c.pins[0]], map[&c.pins[1]]);
    }
    if groups.root(map[&setup.drive]) == 0 {
        return Err("激励和参考地相同或被 0 Ω 跳线短接".into());
    }
    let mut aliases = BTreeMap::from([(0, "0".to_owned())]);
    let mut nodes = BTreeMap::new();
    for (name, index) in map {
        let id = aliases.len();
        nodes.insert(
            name.clone(),
            aliases
                .entry(groups.root(index))
                .or_insert_with(|| format!("N{id}"))
                .clone(),
        );
    }
    if let Some(supply) = &setup.supply {
        let Some(net) = nodes.get(&supply.net) else {
            return Err("辅助供电未接入所选器件".into());
        };
        if net == "0" || net == &nodes[&setup.drive] {
            return Err("辅助供电不可与激励或地重合、短接".into());
        }
    }
    Ok(nodes)
}

fn check_paths(
    setup: &Setup,
    components: &[Component],
    nodes: &BTreeMap<String, String>,
) -> Result<usize> {
    let mut ids = BTreeMap::from([("0", 0)]);
    for node in nodes.values() {
        let index = ids.len();
        ids.entry(node).or_insert(index);
    }
    let drive = ids[nodes[&setup.drive].as_str()];
    let mut connected = Groups::new(ids.len());
    let mut bias = Groups::new(ids.len());
    let mut shorts = Groups::new(ids.len());
    let ac = matches!(setup.analysis, Analysis::Ac { .. } | Analysis::Noise { .. });
    bias.join(0, drive);
    shorts.join(0, drive);
    let mut unknowns = ids.len() + 1;
    if let Some(supply) = &setup.supply {
        let rail = ids[nodes[&supply.net].as_str()];
        bias.join(0, rail);
        shorts.join(0, rail);
        connected.join(0, rail);
        unknowns += 1;
    }
    let mut traces = unknowns;
    for c in components.iter().filter(|c| c.element != "jumper") {
        traces += 1;
        let pin = |i: usize| ids[nodes[&c.pins[i]].as_str()];
        let (a, b) = (pin(0), pin(1));
        if c.model.is_some() {
            // A macro's internal DC paths are known only after expansion.
            // Check external connectivity here; the MNA solve diagnoses any
            // floating terminals. The probe adds a node and a zero-volt source.
            for i in 1..c.pins.len() {
                connected.join(a, pin(i));
                bias.join(a, pin(i));
            }
            traces += 1;
            unknowns += 2;
            continue;
        }
        if a == b {
            return Err(format!("{} 的两端被短接", c.reference));
        }
        connected.join(a, b);
        if c.element != "C" || ac {
            bias.join(a, b);
        }
        if c.element == "L" && !ac && !shorts.join(a, b) {
            return Err(format!(
                "{} 在直流工作点形成理想电感或电源回路",
                c.reference
            ));
        }
        if c.element != "R" {
            unknowns += 1;
        }
    }
    if connected.root(drive) != 0 {
        return Err("激励到参考地没有完整支路，请核对所选器件".into());
    }
    for (name, node) in nodes {
        if bias.root(ids[node.as_str()]) != 0 {
            return Err(format!(
                "网络 {name} 浮空或缺少直流回路，请检查参考地与支路"
            ));
        }
    }
    super::engine::check_budget(&setup.analysis, traces)?;
    Ok(unknowns)
}

fn emit(
    setup: &Setup,
    components: &mut [Component],
    nodes: &BTreeMap<String, String>,
) -> Result<(String, bool)> {
    let mut lines = String::new();
    if let Some(supply) = &setup.supply {
        writeln!(
            lines,
            "VBIAS {} 0 DC {:e}",
            nodes[&supply.net], supply.voltage_v
        )
        .unwrap();
    }
    let mut definitions = BTreeMap::<String, &str>::new();
    // A reviewed model may recur many times. Bound the combined work before
    // creating the per-instance noise map, even when the deck is short.
    let mut expansion = [0usize; 3];
    for (i, c) in components.iter_mut().enumerate() {
        let k = i + 1;
        if let Some(m) = &c.model {
            for ((used, amount), limit) in expansion.iter_mut().zip(m.expansion).zip([
                32_768,
                2 * 1024 * 1024,
                4 * 1024 * 1024,
            ]) {
                *used += amount;
                if *used > limit {
                    return Err("所选器件子电路合计展开规模超限".into());
                }
            }
            let entry = &m.entry_point;
            let key = entry.to_ascii_lowercase();
            match definitions.get(&key) {
                None => {
                    for name in &m.definitions {
                        if definitions.insert(name.clone(), &m.definition).is_some() {
                            return Err(format!("SPICE 子电路入口重名 · {name}"));
                        }
                    }
                    writeln!(lines, "{}", m.definition).unwrap();
                }
                Some(&def) if def != m.definition => {
                    return Err(format!("SPICE 子电路入口重名 · {entry}"));
                }
                _ => {}
            }
            let sense = format!("VSENSE{k}");
            writeln!(lines, "{sense} {} S{k} 0", nodes[&c.pins[0]]).unwrap();
            write!(lines, "X{k} S{k}").unwrap();
            for pin in &c.pins[1..] {
                write!(lines, " {}", nodes[pin]).unwrap();
            }
            writeln!(lines, " {entry}").unwrap();
            c.branch = Some(sense);
        } else if let Some(si) = c.value_si.filter(|_| c.element != "jumper") {
            let id = format!("{}{k}", c.element);
            writeln!(
                lines,
                "{id} {} {} {si:e}",
                nodes[&c.pins[0]], nodes[&c.pins[1]]
            )
            .unwrap();
            c.branch = Some(id);
        }
    }
    Ok((lines, !definitions.is_empty()))
}

pub(super) fn compile(setup: &Setup, data: &Value, nl: &Value, audit: &Value) -> Result<Circuit> {
    let terminals = pin_map(nl)?;
    let items = rows(audit, "items")
        .map(|o| Ok((text(o, "reference")?, o)))
        .collect::<Result<BTreeMap<_, _>>>()?;
    let mut refs = setup
        .references
        .iter()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    if refs.len() != setup.references.len() {
        return Err("电路范围包含重复位号".into());
    }
    if refs.is_empty() {
        refs.extend(items.keys().copied());
    }
    if refs.is_empty() {
        return Err("原理图没有器件".into());
    }
    if let Some(r) = refs.iter().find(|r| !items.contains_key(**r)) {
        return Err(format!("找不到器件 · {r}"));
    }
    let mut components = Vec::new();
    let mut library = spice::Library::open(audit)?;
    for obj in rows(data, "objects").filter(|o| o["type"] == "component") {
        let r = text(obj, "name")?;
        if refs.contains(r) {
            components.push(component(
                obj,
                items[r],
                data,
                &terminals,
                library.as_mut(),
            )?);
        }
    }
    if components.len() != refs.len() {
        return Err("位号与器件清单不一致".into());
    }
    let nodes = node_names(setup, &components)?;
    let voltage = setup
        .probes
        .voltage
        .as_ref()
        .map(|n| {
            nodes
                .get(n)
                .cloned()
                .ok_or_else(|| format!("电压探针不在电路范围内 · {n}"))
        })
        .transpose()?;
    // Interpolate only the generated node identifier, never a schematic label.
    let (source, command) = setup.analysis.directives(voltage.as_deref())?;
    let unknowns = check_paths(setup, &components, &nodes)?;
    let (lines, has_spice) = emit(setup, &mut components, &nodes)?;
    let deck = format!(
        "PCBCraft schematic\nVDRIVE {} 0 {source}\n{lines}{command}\n.end\n",
        nodes[&setup.drive]
    );
    let current = setup
        .probes
        .current
        .as_ref()
        .map(|r| {
            components
                .iter()
                .find(|c| &c.reference == r)
                .and_then(|c| c.branch.clone())
                .ok_or_else(|| format!("电流探针不在电路范围内或为理想跳线 · {r}"))
        })
        .transpose()?;
    let mut boundary = Vec::new();
    for net in rows(nl, "nets") {
        let name = text(net, "name")?;
        let Some(node) = nodes.get(name) else {
            continue;
        };
        if node == "0"
            || node == &nodes[&setup.drive]
            || setup
                .supply
                .as_ref()
                .is_some_and(|s| node == &nodes[&s.net])
        {
            continue;
        }
        for pin in rows(net, "pins") {
            if !refs.contains(text(pin, "reference")?) {
                boundary.push(json!({"net":name,"reference":pin["reference"],"pin":pin["pin"],"name":pin["name"],"object_id":pin["object_id"]}));
            }
        }
    }
    Ok(Circuit {
        components,
        has_spice,
        unknowns,
        nodes,
        deck,
        voltage,
        current,
        boundary,
    })
}

/// Inspect every requested instance without invoking the solver. Keep the
/// binding and terminal rules identical to those used to compile a SPICE deck.
pub(super) fn coverage(
    data: &Value,
    netlist: &Value,
    audit: &Value,
    refs: &[String],
) -> Result<Value> {
    let pins = pin_map(netlist)?;
    let items = rows(audit, "items")
        .filter_map(|i| i["id"].as_str().map(|id| (id, i)))
        .collect::<BTreeMap<_, _>>();
    let mut filter = refs.iter().map(String::as_str).collect::<BTreeSet<_>>();
    if filter.len() != refs.len() {
        return Err("电路范围包含重复位号".into());
    }
    let mut library = spice::Library::open(audit)?;
    let mut seen = BTreeSet::new();
    let mut entries = Vec::new();
    let mut counts = json!({"spice":0,"nominal":0,"dnp":0,"review":0});
    for o in rows(data, "objects").filter(|o| o["type"] == "component") {
        let name = text(o, "name")?;
        if !seen.insert(name) {
            return Err(format!("请检查重复位号 · {name}"));
        }
        if !refs.is_empty() && !filter.remove(name) {
            continue;
        }
        let id = text(o, "id")?;
        let mut entry =
            json!({"id":id,"reference":name,"value":o["value"],"part_id":o["component_id"]});
        let status = if o["dnp"] == true {
            "dnp"
        } else {
            match component(
                o,
                items.get(id).copied().unwrap_or(&Value::Null),
                data,
                &pins,
                library.as_mut(),
            ) {
                Ok(c) => {
                    entry["element"] = json!(c.element);
                    entry["nets"] = json!(c.pins);
                    if let Some(model) = c.spice {
                        entry["model"] = model;
                        "spice"
                    } else {
                        "nominal"
                    }
                }
                Err(e) => {
                    entry["reason"] = json!(e);
                    "review"
                }
            }
        };
        entry["status"] = json!(status);
        counts[status] = json!(counts[status].as_u64().unwrap_or(0) + 1);
        entries.push(entry);
    }
    if let Some(missing) = filter.first() {
        return Err(format!("找不到器件 · {missing}"));
    }
    Ok(
        json!({"format":"pcbcraft.model-coverage/1","items":entries,"counts":counts,
        "library":audit["library"],"library_error":audit["library_error"],"configured":library.is_some()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn network(
        items: &[(&'static str, &str, &str)],
        analysis: Analysis,
    ) -> Result<BTreeMap<String, String>> {
        let setup = Setup {
            drive: "VDD".into(),
            ground: "GND".into(),
            analysis,
            _document_id: None,
            _expected_revision: None,
            references: vec![],
            supply: None,
            study: None,
            preview: true,
            expected_fingerprint: None,
            probes: super::super::Probes {
                voltage: Some("VDD".into()),
                current: None,
            },
        };
        let components = items
            .iter()
            .enumerate()
            .map(|(i, &(element, a, b))| Component {
                reference: format!("X{i}"),
                part_id: String::new(),
                model_key: String::new(),
                value: String::new(),
                element,
                value_si: Some(1.),
                spice: None,
                model: None,
                pins: vec![a.into(), b.into()],
                branch: None,
            })
            .collect::<Vec<_>>();
        let nodes = node_names(&setup, &components)?;
        check_paths(&setup, &components, &nodes)?;
        Ok(nodes)
    }

    #[test]
    fn collapse_jumpers_and_detect_short_or_inductor_loops() {
        let op = Analysis::Op { voltage_v: 1. };
        let nodes = network(
            &[
                ("R", "VDD", "A"),
                ("jumper", "A", "B"),
                ("jumper", "GND", "B"),
            ],
            op,
        )
        .unwrap();
        assert_eq!(nodes["A"], "0");
        assert_eq!(nodes["B"], "0");
        let path = [("jumper", "VDD", "A"), ("jumper", "A", "GND")];
        assert!(network(&path, op).unwrap_err().contains("短接"));
        let inductors = [("L", "VDD", "A"), ("L", "A", "GND")];
        assert!(network(&inductors, op).unwrap_err().contains("回路"));
    }

    #[test]
    fn capacitive_divider_needs_dc_bias_except_in_ac() {
        let divider = [("C", "VDD", "A"), ("C", "A", "GND")];
        assert!(
            network(&divider, Analysis::Op { voltage_v: 1. })
                .unwrap_err()
                .contains("浮空")
        );
        let ac = Analysis::Ac {
            bias_v: 0.,
            amplitude_v: 1.,
            start_hz: 10.,
            stop_hz: 1000.,
            points_per_decade: 10,
        };
        assert!(network(&divider, ac).is_ok());
    }

    #[test]
    fn preflight_counts_source_breakpoints_and_all_solver_traces() {
        let tran = Analysis::Tran {
            voltage_v: 1.,
            rise_s: 0.5,
            step_s: 1.,
            stop_s: 99_999.,
        };
        assert!(
            network(&[("R", "VDD", "GND")], tran)
                .unwrap_err()
                .contains("采样点")
        );
        let dc = Analysis::Dc {
            start_v: 0.,
            stop_v: 99_999.,
            step_v: 1.,
        };
        assert!(network(&[("R", "VDD", "GND"); 17], dc).is_ok());
        assert!(
            network(&[("R", "VDD", "GND"); 18], dc)
                .unwrap_err()
                .contains("采样点")
        );
    }
}
