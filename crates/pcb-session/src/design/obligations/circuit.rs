//! Cross-reference native component properties, pins, board terminals and
//! intent. Use stable net names and references, never session IDs in reports.
use super::{BTreeMap, BTreeSet, Names, Value, antenna::printed, contains_any, rows, text};

#[derive(Default)]
pub(super) struct Circuit {
    pub nets: Names,
    pub power: Names,
    pub pairs: BTreeSet<(String, String)>,
    pub memory: Names,
    pub memory_clocks: Names,
    pub reviews: BTreeMap<&'static str, Names>,
    pub radio: Names,
    pub printed_parts: BTreeMap<String, Names>,
    pub antennas: Names,
    pub passives: Vec<[String; 2]>,
    pub passive_nets: BTreeMap<String, Names>,
    pub omitted: Names,
    pub outlets: Names,
}

fn is_supply(name: &str) -> bool {
    let name = name.trim_start_matches('+');
    if matches!(
        name,
        "VCC" | "VDD" | "VBUS" | "VIN" | "AVDD" | "DVDD" | "VDDA" | "VCCIO"
    ) {
        return true;
    }
    name.split_once('V').is_some_and(|(volts, tail)| {
        volts.parse::<f64>().is_ok_and(|v| v > 0. && v.is_finite())
            && tail.bytes().all(|b| b.is_ascii_digit())
    })
}

pub(super) fn ground(name: &str) -> bool {
    name.ends_with("GND")
        || matches!(name, "VSS" | "0" | "0V" | "EARTH")
        || name.starts_with("GND_")
        || name.starts_with("VSS_")
}

// Only USB data names imply a differential pair without a rule. XTAL_P/N,
// arbitrary +/- names, chip-selects and supply rails do not.
fn usb_mate(name: &str) -> Option<String> {
    match name {
        "D+" => return Some("D-".into()),
        "DPLUS" => return Some("DMINUS".into()),
        _ if !name.starts_with("USB") => return None,
        _ => {}
    }
    for (p, n) in [
        ("D+", "D-"),
        ("DPLUS", "DMINUS"),
        ("DP", "DM"),
        ("_P", "_N"),
    ] {
        if let Some((stem, tail)) = name.split_once(p) {
            if tail.starts_with('_') || tail.bytes().all(|b| b.is_ascii_digit()) {
                return Some(format!("{stem}{n}{tail}"));
            }
        }
    }
    None
}

#[derive(Default)]
struct Part {
    properties: String,
    passive_symbol: bool,
    omitted: bool,
    nets: Names,
    pins: BTreeMap<String, String>,
}

// Board footprints carry a model key, not the schematic symbol kind.
// Only infer a two-terminal passive from a matching, intact library symbol.
// Never infer a load from a reference prefix, a value or the board name.
fn passive_model(data: &Value, key: &str) -> bool {
    let bundle = &data["models"][key];
    let facet = &bundle["manifest"]["facets"]["symbol"];
    if facet["status"] != "ready" || facet["source"]["format"] != crate::library::SYMBOL_FORMAT {
        return false;
    }
    let Ok(symbol) = crate::library::bundle_geometry(bundle, "symbol") else {
        return false;
    };
    let pins = rows(&symbol["pins"]);
    symbol["format"] == crate::library::SYMBOL_FORMAT
        && matches!(
            symbol["kind"].as_str(),
            Some("resistor" | "inductor" | "capacitor")
        )
        && pins.len() == 2
        && pins.iter().all(|pin| pin["electrical_type"] == "passive")
        && crate::design::parts::digest(bundle) == key
}

impl Part {
    fn observe(&mut self, data: &Value, obj: &Value) {
        self.omitted |= obj["dnp"] == true;
        let origin = &data["models"][text(obj, "model_key")]["manifest"]["part"]["origin"];
        for item in [obj, origin] {
            for key in ["symbol_kind", "value", "category", "library", "mpn"] {
                if let Some(value) = item[key].as_str() {
                    self.properties.push_str(&value.to_ascii_uppercase());
                    self.properties.push(' ');
                }
            }
        }
    }
}

fn pair_pin(name: &str) -> Option<(&str, usize)> {
    match name {
        "D+" | "USB_DP" | "USB_D+" | "DP" => Some(("", 0)),
        "D-" | "USB_DM" | "USB_D-" | "DM" | "DN" => Some(("", 1)),
        "DP1" | "D1+" => Some(("1", 0)),
        "DN1" | "DM1" | "D1-" => Some(("1", 1)),
        "DP2" | "D2+" => Some(("2", 0)),
        "DN2" | "DM2" | "D2-" => Some(("2", 1)),
        _ => None,
    }
}

impl Circuit {
    fn rules(&mut self, rules: &Value) {
        for pair in rows(&rules["differential_pairs"]) {
            self.pairs
                .insert((text(pair, "positive").into(), text(pair, "negative").into()));
        }
        for class in rows(&rules["net_classes"]) {
            let name = text(class, "name").to_ascii_uppercase();
            if printed(&name) {
                self.printed_parts
                    .entry(format!("net_class:{name}"))
                    .or_default()
                    .extend(
                        rows(&class["nets"])
                            .iter()
                            .filter_map(Value::as_str)
                            .map(String::from),
                    );
            } else if matches!(name.as_str(), "RF" | "ANTENNA" | "射频" | "天线") {
                self.radio.extend(
                    rows(&class["nets"])
                        .iter()
                        .filter_map(Value::as_str)
                        .map(String::from),
                );
            }
        }
    }

    fn memory_pin(&mut self, pin: &str, net: &str) {
        let role = pin
            .split('/')
            .next()
            .unwrap_or_default()
            .trim_end_matches('#');
        if matches!(
            role,
            "CLK" | "CK" | "SCK" | "SCLK" | "CLOCK" | "CK_T" | "CK_C"
        ) {
            self.memory_clocks.insert(net.into());
        } else if !matches!(role, "DI" | "DO" | "SI" | "SO" | "CS" | "MISO" | "MOSI")
            && !role.starts_with("DQ")
            && role
                .strip_prefix("IO")
                .is_none_or(|i| i.parse::<u8>().is_err())
        {
            return;
        }
        self.memory.insert(net.into());
    }

    fn antenna(&mut self, reference: &str, part: &Part, connector: bool) {
        let props = &part.properties;
        let module = contains_any(props, &["MODULE", "WROOM", "模组", "模块"]);
        let chip = contains_any(
            props,
            &[
                "CHIP ANTENNA",
                "CHIP_ANT",
                "CERAMIC ANTENNA",
                "CERAMIC_ANT",
                "FPC ANTENNA",
                "FPC天线",
                "陶瓷天线",
                "芯片天线",
            ],
        ) || (props.contains("贴片天线") && !props.contains("PCB贴片天线"));
        let printed_part = printed(props);
        if printed_part
            || chip
            || contains_any(props, &["ANTENNA", "天线", "U.FL", "IPEX", "SMA-"])
            || module
                && contains_any(
                    props,
                    &[
                        "WIFI", "WI-FI", "ESP", "WIRELESS", "RF", "BLE", "蓝牙", "无线",
                    ],
                )
        {
            self.antennas.insert(reference.into());
        }
        if connector || chip || module {
            self.outlets.extend(part.nets.iter().cloned());
        } else if printed_part {
            self.printed_parts
                .insert(reference.into(), part.nets.clone());
        }
    }

    fn component(&mut self, reference: &str, part: &Part) {
        if part.omitted {
            self.omitted.insert(reference.into());
            return;
        }
        let props = &part.properties;
        let connector = contains_any(props, &["CONNECTOR", "连接器", "SMA-", "U.FL", "IPEX"]);
        let memory = contains_any(
            props,
            &[
                "NOR-FLASH",
                "NAND-FLASH",
                "SPI FLASH",
                "PSRAM",
                "SDRAM",
                "W25Q",
                "MX25L",
            ],
        ) || props
            .split(|c: char| !c.is_alphanumeric())
            .any(|p| p.starts_with("DDR") || p.starts_with("LPDDR"));
        for (domain, relevant) in [
            ("crystal", contains_any(props, &["CRYSTAL", "XTAL", "晶振"])),
            ("connector", connector),
            ("memory", memory),
            (
                "converter",
                contains_any(
                    props,
                    &["DC-DC", "DCDC", "BUCK", "BOOST", "降压转换", "升压转换"],
                ),
            ),
        ] {
            if relevant {
                self.reviews
                    .entry(domain)
                    .or_default()
                    .insert(reference.into());
            }
        }
        self.antenna(reference, part, connector);
        let passive = part.passive_symbol
            || contains_any(
                props,
                &[
                    "RESISTOR",
                    "CAPACITOR",
                    "INDUCTOR",
                    "电阻",
                    "电感",
                    "电容",
                    "磁珠",
                ],
            );
        if passive && part.nets.len() == 2 {
            self.passive_nets
                .insert(reference.into(), part.nets.clone());
            let mut nets = part.nets.iter().cloned();
            if let (Some(left), Some(right)) = (nets.next(), nets.next()) {
                self.passives.push([left, right]);
            }
        }
        let mut pairs: BTreeMap<&str, [Option<&String>; 2]> = BTreeMap::new();
        for (pin, net) in &part.pins {
            if matches!(
                pin.as_str(),
                "ANT" | "ANT1" | "ANT2" | "ANTENNA" | "RFIO" | "RF_OUT" | "RF_IN" | "RF_P" | "RF_N"
            ) {
                self.radio.insert(net.clone());
            }
            if contains_any(props, &["USB", "TYPE-C"]) || pin.starts_with("USB_") {
                if let Some((suffix, side)) = pair_pin(pin) {
                    pairs.entry(suffix).or_default()[side] = Some(net);
                }
            }
            if memory {
                self.memory_pin(pin, net);
            }
        }
        for [p, n] in pairs.into_values() {
            if let (Some(p), Some(n)) = (p, n) {
                if p != n {
                    self.pairs.insert((p.clone(), n.clone()));
                }
            }
        }
    }

    fn netlist(&mut self, data: &Value, parts: &mut BTreeMap<String, Part>) {
        for net in rows(&data["nets"]) {
            let name = text(net, "name");
            if name.is_empty() {
                continue;
            }
            let terminals = rows(&net["pins"]);
            if terminals.len() < 2 {
                continue;
            }
            self.nets.insert(name.into());
            for pin in terminals {
                let part = parts.entry(text(pin, "reference").into()).or_default();
                let label = text(pin, "name").to_ascii_uppercase();
                if !part.omitted
                    && pin["electrical_type"] == "power_in"
                    && !ground(&name.to_ascii_uppercase())
                    && !ground(&label)
                    && label != "EP"
                {
                    self.power.insert(name.into());
                }
                part.nets.insert(name.into());
                part.pins.insert(label, name.into());
            }
        }
    }

    pub(super) fn read(plan: &Value, sheet: Option<&Value>, board: Option<&Value>) -> Self {
        let mut circuit = Self::default();
        let pcb = board.unwrap_or(&Value::Null);
        let sch = sheet.unwrap_or(&Value::Null);
        let mut parts = BTreeMap::<String, Part>::new();
        let mut owners = BTreeMap::new();
        let mut passive_models = BTreeMap::new();
        circuit.nets.extend(
            rows(&plan["required_nets"])
                .iter()
                .filter_map(Value::as_str)
                .map(String::from),
        );
        for rules in [&plan["policy"], &plan["routing_rules"], &pcb["rules"]] {
            circuit.rules(rules);
        }
        for data in [pcb, sch] {
            for o in rows(&data["objects"]) {
                let name = text(o, "name");
                match text(o, "type") {
                    "component" | "footprint" => {
                        owners.insert(text(o, "id"), name);
                        let part = parts.entry(name.into()).or_default();
                        part.observe(data, o);
                        if o["type"] == "footprint" && o.get("symbol_kind").is_none() {
                            let key = text(o, "model_key");
                            if !key.is_empty() {
                                part.passive_symbol = *passive_models
                                    .entry(key)
                                    .or_insert_with(|| passive_model(data, key));
                            }
                        }
                    }
                    "track" if o.get("antenna_keepout_nm").is_some() => {
                        circuit
                            .printed_parts
                            .entry(format!("track:{}", text(o, "id")))
                            .or_default()
                            .extend(
                                o["net"]
                                    .as_str()
                                    .filter(|n| !n.trim().is_empty())
                                    .map(String::from),
                            );
                    }
                    _ => {}
                }
                if let Some(net) = o["net"]
                    .as_str()
                    .filter(|s| !s.is_empty() && o["intentional_nc"] != true)
                {
                    circuit.nets.insert(net.into());
                }
            }
        }
        for o in rows(&pcb["objects"]) {
            if o["type"] == "pad" && !text(o, "net").is_empty() && o["intentional_nc"] != true {
                if let Some(owner) = owners.get(text(o, "parent")) {
                    parts
                        .entry((*owner).into())
                        .or_default()
                        .nets
                        .insert(text(o, "net").into());
                }
            }
        }
        circuit.netlist(pcb, &mut parts);
        if let Ok(logical) = crate::design::sheet_netlist(sch) {
            circuit.netlist(&logical, &mut parts);
        }
        for (name, part) in parts {
            circuit.component(&name, &part);
        }
        let upper: BTreeMap<_, _> = circuit
            .nets
            .iter()
            .map(|s| (s.to_ascii_uppercase(), s))
            .collect();
        for (name, net) in &upper {
            if is_supply(name) {
                circuit.power.insert((*net).clone());
            }
            if let Some(n) = usb_mate(name).and_then(|mate| upper.get(&mate)) {
                circuit.pairs.insert(((*net).clone(), (*n).clone()));
            }
        }
        // In some interface modes unused IO/CS pins are strapped to a rail.
        // These connections are checked by PI, not as toggling data lines.
        circuit
            .memory
            .retain(|net| !ground(&net.to_ascii_uppercase()) && !circuit.power.contains(net));
        circuit
    }
}
