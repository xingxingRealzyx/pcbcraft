//! Bounded board-wide SI and magnetic-near-field screening. Keep the assumed
//! source, excluded nets and failed endpoints alongside numerical results.
//! Each path uses the same geometry and transmission-line solver as mode=si.
use super::{Result, Value, end, json, layer, n, rows, si, simulation, text, xy};
use std::collections::{BTreeMap, BTreeSet};

const MM: f64 = 1e6;
const MAX_PATHS: usize = 192;
const MAX_PAIRS: usize = 2_000_000;
const MAX_FIELD_WORK: usize = 40_000_000;
const MAX_COUPLINGS: usize = 512;
type Lines = Vec<[f32; 7]>;
type Names = BTreeSet<String>;
type Cases = BTreeMap<String, Value>;

fn strings(p: &Value, key: &str) -> Result<Names> {
    let Some(v) = p.get(key) else {
        return Ok(Names::new());
    };
    v.as_array()
        .ok_or_else(|| format!("{key} 必须是网络名称数组"))?
        .iter()
        .map(|v| {
            v.as_str()
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{key} 包含无效网名"))
        })
        .collect()
}

fn supply(name: &str) -> bool {
    let key = name.to_ascii_uppercase();
    let s = key.trim_start_matches(['+', '-']);
    matches!(
        s,
        "VIN"
            | "VBUS"
            | "GND"
            | "VCC"
            | "VDD"
            | "VDDIO"
            | "VSS"
            | "AGND"
            | "DGND"
            | "PGND"
            | "AVDD"
            | "VDDA"
            | "VBAT"
            | "VREG"
    ) || s.starts_with("VCAP") && s[4..].bytes().all(|b| b.is_ascii_digit())
        || s.starts_with(|c: char| c.is_ascii_digit()) && s.contains('V')
}

fn excluded(data: &Value, p: &Value) -> Names {
    let mut names = Names::from([p["ground_net"].as_str().unwrap_or("GND").to_string()]);
    for entry in data["rules"]["net_classes"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if matches!(
            entry["name"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str(),
            "power" | "gnd" | "ground" | "supply" | "电源" | "地"
        ) {
            names.extend(
                entry["nets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
    }
    if let Some(net) = p["net"].as_str() {
        names.insert(net.into());
    }
    for c in p["rail_cases"].as_array().into_iter().flatten() {
        if let Some(net) = c["net"].as_str() {
            names.insert(net.into());
        }
    }
    names
}

#[derive(Default)]
struct Net<'a> {
    copper: Vec<&'a Value>,
    pads: Vec<&'a Value>,
    keys: Vec<String>,
    paired: Option<String>,
    risks: Vec<String>,
    case: Value,
    assumed: bool,
    negative: bool,
}

fn pin_rank(o: &Value) -> (u8, &str, &str) {
    let name = o["name"].as_str().unwrap_or_default();
    let rank = if name.starts_with('U') {
        0u8
    } else if name.starts_with('J') {
        1
    } else {
        2
    };
    (rank, name, o["id"].as_str().unwrap_or_default())
}

// Preserve explicit pad bindings when replacing an id with its unique display
// name. An unrelated model must never be silently rebound to a different pad.
fn set_endpoint(case: &mut Value, key: &str, pin: Value) {
    let model = if key == "to_pad" {
        "receiver_model"
    } else {
        "driver_model"
    };
    if case[key].is_string() && case[model][key] == case[key] {
        case[model][key] = pin.clone();
    }
    case[key] = pin;
}

impl Net<'_> {
    fn prepare(&mut self, net: &str, case: Option<&Value>) {
        self.pads.sort_by_key(|o| pin_rank(o));
        let mut count = BTreeMap::new();
        for o in &self.pads {
            let key = o["name"].as_str().unwrap_or("");
            *count.entry(key).or_insert(0usize) += 1;
        }
        self.keys = self
            .pads
            .iter()
            .map(|o| {
                let name = o["name"].as_str().unwrap_or("");
                if !name.is_empty() && count[name] == 1 {
                    name
                } else {
                    o["id"].as_str().unwrap_or("")
                }
                .to_owned()
            })
            .collect();
        self.case = case.cloned().unwrap_or_else(|| json!({"signal_net":net}));
        self.assumed = self.case.get("from_pad").is_none();
        if self.assumed {
            self.risks
                .push("自动选择激励端，需核实驱动方向与负载".into());
            self.case["from_pad"] = json!(self.keys.first());
        }
        if self.keys.len() > 2 {
            self.risks
                .push("多端网络逐端施加负载，其余焊盘按支路电容建模，请核对各端器件".into());
        }
        for key in ["from_pad", "to_pad"] {
            if let Some(pin) = self.case[key].as_str()
                && let Some(i) = self.pads.iter().position(|o| o["id"] == pin)
            {
                set_endpoint(&mut self.case, key, json!(self.keys[i]));
            }
        }
        if self.case.get("to_pad").is_none()
            && let Some(from) = self.case["from_pad"].as_str()
            && let Some(k) = self.keys.iter().position(|f| f == from)
        {
            let a = xy(self.pads[k]);
            if let Some((i, _)) = self
                .pads
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != k)
                .max_by_key(|(_, o)| {
                    let b = xy(o);
                    u128::from(a[0].abs_diff(b[0])).pow(2) + u128::from(a[1].abs_diff(b[1])).pow(2)
                })
            {
                self.case["to_pad"] = json!(self.keys[i]);
            }
        }
    }
}

fn cases(p: &Value) -> Result<Cases> {
    let mut result = Cases::new();
    if p.get("signal_net").is_some() {
        result.insert(text(p, "signal_net")?.into(), p.clone());
    }
    if let Some(explicit) = p.get("signal_cases") {
        let mut seen = Names::new();
        for entry in explicit.as_array().ok_or("signal_cases 必须是数组")? {
            let net = text(entry, "signal_net")?.to_owned();
            super::si_assessment::validate(entry)?;
            if !seen.insert(net.clone()) {
                return Err(format!("信号工况重复 {net}"));
            }
            result.insert(net, entry.clone());
        }
    }
    for c in result.values().cloned().collect::<Vec<_>>() {
        if c.get("negative_net").is_none() {
            continue;
        }
        let neg = text(&c, "negative_net")?.to_owned();
        if result.contains_key(&neg) {
            return Err(format!("重复指定差分网络 {neg}"));
        }
        let mut reverse = c.clone();
        for key in ["net", "from_pad", "to_pad"] {
            let main = if key == "net" { "signal_net" } else { key };
            let alt = format!("negative_{key}");
            if let Some(v) = c.get(&alt) {
                reverse[main] = v.clone();
            } else {
                reverse.as_object_mut().unwrap().remove(main);
            }
        }
        // The paired sweep also evaluates the opposite leg as the main path.
        // Keep both terminals of the symmetric source attached to their legs.
        reverse["negative_from_pad"] = c["from_pad"].clone();
        if let Some(model) = reverse
            .get_mut("driver_model")
            .and_then(Value::as_object_mut)
        {
            let pos = model.remove("from_pad");
            let neg = model.remove("negative_from_pad");
            if let Some(pos) = pos {
                model.insert("negative_from_pad".into(), pos);
            }
            if let Some(neg) = neg {
                model.insert("from_pad".into(), neg);
            }
        }
        reverse.as_object_mut().unwrap().remove("negative_net");
        result.insert(neg, reverse);
    }
    Ok(result)
}

fn pair(nets: &mut BTreeMap<String, Net<'_>>, a: &str, b: &str) {
    let (Some(pos), Some(neg)) = (nets.get(a), nets.get(b)) else {
        return;
    };
    if a == b || pos.paired.is_some() || neg.paired.is_some() {
        return;
    }
    let (p, m) = (pos.case.clone(), neg.case.clone());
    for (name, peer, negative, other) in [(a, b, false, m), (b, a, true, p)] {
        let net = nets.get_mut(name).unwrap();
        net.negative = negative;
        net.paired = Some(peer.into());
        net.case["negative_net"] = json!(peer);
        set_endpoint(
            &mut net.case,
            "negative_from_pad",
            other["from_pad"].clone(),
        );
        net.case["negative_to_pad"] = other["to_pad"].clone();
    }
}

fn inventory<'a>(data: &'a Value, p: &Value) -> Result<(BTreeMap<String, Net<'a>>, Vec<Value>)> {
    let mut nets = BTreeMap::<String, Net<'a>>::new();
    for o in rows(data) {
        let Some(name) = o["net"].as_str().filter(|n| !n.is_empty()) else {
            continue;
        };
        if !matches!(o["type"].as_str(), Some("pad" | "via" | "track" | "zone")) {
            continue;
        }
        let node = nets.entry(name.into()).or_default();
        node.copper.push(o);
        if o["type"] == "pad" {
            node.pads.push(o);
        }
    }
    let explicit = cases(p)?;
    let include = strings(p, "signal_include")?;
    let exclude = strings(p, "signal_exclude")?;
    let power = excluded(data, p);
    for name in include.iter().chain(explicit.keys()) {
        if !nets.contains_key(name) {
            return Err(format!("找不到指定的信号网络 {name}"));
        }
        if exclude.contains(name) {
            return Err(format!("网络 {name} 同时被选择和排除"));
        }
    }
    let mut skipped = vec![];
    nets.retain(|name, net| {
        let reason = if exclude.contains(name) {
            Some("工况排除")
        } else if include.contains(name) || explicit.contains_key(name) {
            None
        } else if power.contains(name) || supply(name) {
            Some("电源或参考网络")
        } else {
            None
        };
        if let Some(reason) = reason {
            skipped.push(json!({"net":name,"reason":reason}));
            return false;
        }
        net.prepare(name, explicit.get(name));
        true
    });
    for (a, c) in &explicit {
        if let Some(b) = c["negative_net"].as_str() {
            pair(&mut nets, a, b);
        }
    }
    for d in data["rules"]["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let (Some(a), Some(b)) = (d["positive"].as_str(), d["negative"].as_str()) {
            pair(&mut nets, a, b);
        }
    }
    Ok((nets, skipped))
}

pub(super) fn signal_names(data: &Value, p: &Value) -> Result<BTreeSet<String>> {
    Ok(inventory(data, p)?.0.into_keys().collect())
}

// Merge overlaps before accumulating length. A routed neighbor split into
// several collinear pieces must trigger the same risk as an unsplit trace.
fn parallel_section(o: &Value, layers: &[String], depths: &[i64]) -> Result<si::Section> {
    let [x0, y0] = xy(o).map(|k| k as f64 / MM);
    let [x1, y1] = end(o).map(|k| k as f64 / MM);
    let i = crate::design::stackup::index(layer(o), layers).ok_or("串扰走线铜层无效")?;
    let z = -(depths[i] as f64) / MM;
    Ok(si::Section {
        xyz: [x0, y0, z, x1, y1, z],
        width: n(o, "width", 250_000) as f64 / MM,
        via: false,
    })
}

fn coupling(
    data: &Value,
    nets: &BTreeMap<String, Net<'_>>,
    settings: &Value,
) -> Result<(Vec<Value>, bool)> {
    let layers = crate::design::stackup::names(data);
    let depths = crate::design::stackup::positions_nm(data, &layers);
    let gap = simulation::number(settings, "coupling_gap_mm", 0.5, 0., 100.)?;
    let limit = simulation::number(settings, "coupling_length_mm", 1., 0., 10000.)?;
    let mut tracks = vec![];
    let mut widths = BTreeMap::new();
    let mut complete = true;
    for (net, node) in nets {
        for o in &node.copper {
            if o["type"] != "track" || xy(o) == end(o) {
                continue;
            }
            if o.get("mid_x").is_some() || o.get("pts").is_some() {
                complete = false;
                continue;
            }
            widths.insert(
                o["id"].as_str().unwrap_or(""),
                (net, n(o, "width", 250_000)),
            );
            tracks.push((net, *o, parallel_section(o, &layers, &depths)?));
        }
    }
    let mut groups = BTreeMap::new();
    let mut budget = MAX_PAIRS;
    'outer: for (i, &(a, t, segment)) in tracks.iter().enumerate() {
        let mut hits = BTreeMap::<&str, Vec<(f64, f64, f64, &str)>>::new();
        for &(b, o, other) in &tracks[i + 1..] {
            if budget == 0 {
                complete = false;
                break 'outer;
            }
            budget -= 1;
            if a == b || nets[a].paired.as_ref() == Some(b) {
                continue;
            }
            if let Some((lo, hi, d)) = segment.parallel(other)
                && d <= gap + 1e-9
            {
                hits.entry(b)
                    .or_default()
                    .push((lo, hi, d, o["id"].as_str().unwrap_or("")));
            }
        }
        for (b, mut spans) in hits {
            if groups.len() >= MAX_COUPLINGS * 4 {
                complete = false;
                break 'outer;
            }
            let (len, nearest, ids) =
                groups
                    .entry((a, b, layer(t)))
                    .or_insert((0f64, f64::INFINITY, BTreeSet::new()));
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut last = 0f64;
            for (lo, hi, d, id) in spans {
                *len += (hi - lo.max(last)).max(0.);
                last = last.max(hi);
                *nearest = nearest.min(d);
                ids.insert(t["id"].as_str().unwrap_or(""));
                ids.insert(id);
            }
        }
    }
    let mut out = vec![];
    for ((a, b, layer), (length, gap, ids)) in groups {
        if length + 1e-9 >= limit {
            let per_net = [a, b].map(|net| {
                ids.iter()
                    .filter_map(|id| widths.get(id))
                    .filter_map(|&(key, w)| (net == key).then_some(w))
                    .collect::<BTreeSet<_>>()
            });

            out.push(
                json!({"a":a,"b":b,"length_mm":length,"gap_mm":gap,"layer":layer,"object_ids":ids,
                "widths_nm":per_net[0].union(&per_net[1]).collect::<Vec<_>>(),"net_widths_nm":per_net }),
            );
        }
    }
    out.sort_by(|a, b| {
        b["length_mm"]
            .as_f64()
            .partial_cmp(&a["length_mm"].as_f64())
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    if out.len() > MAX_COUPLINGS {
        complete = false;
        out.truncate(MAX_COUPLINGS);
    }
    Ok((out, complete))
}

// Select the nearest filled reference on each horizontal segment. Only
// a change of reference needs a barrel, which must reach both planes.
// This estimates a geometric loop; there is no assertion that sheet current
// flows on this trajectory. Never invent a barrel for missing reference copper.
pub(super) fn contour(data: &Value, c: &Value, amp: f64) -> Result<(Lines, &'static str, f64)> {
    let path = si::path(
        data,
        text(c, "signal_net")?,
        text(c, "from_pad")?,
        text(c, "to_pad")?,
    )?;
    let explicit = c.get("negative_net").is_some();
    if explicit || !path.iter().any(|s| (s[2] - s[5]).abs() > 1e-9) {
        let kind = if explicit {
            "differential_path"
        } else {
            "ideal_mirrored_path"
        };
        return Ok((simulation::loop_lines(data, c, amp, path)?, kind, 0.));
    }
    let reference = c["ground_net"].as_str().unwrap_or("GND");
    let refs = super::signal::References::new(data, reference);
    let plane = |z: f64| -> Result<usize> {
        let i = refs.at_mm(z).ok_or("信号走线高度无对应铜层")?;
        refs.plane[i].filter(|&j| refs.filled[j]).ok_or_else(|| {
            format!(
                "跨层回路缺少 {} 邻近的 {reference} 覆铜，不能估算回流",
                refs.layers[i]
            )
        })
    };
    let vias: Vec<_> = rows(data)
        .filter(|o| {
            o["net"] == reference
                && matches!(o["type"].as_str(), Some("via" | "pad"))
                && n(o, "drill", 0) > 0
                && o["plated"] != false
                && o["mount"] != "np_thru_hole"
        })
        .filter_map(|o| {
            Some((
                super::power::mask_for(o, &refs.layers).ok()?,
                xy(o).map(|p| p as f64 / MM),
            ))
        })
        .collect();
    let z = |i: usize| -(refs.depths[i] as f64) / MM;
    let mut lines = vec![];
    let mut worst = 0f64;
    let mut add = |s: [f64; 6]| {
        if (0..3).any(|i| (s[i] - s[i + 3]).abs() > 1e-12) {
            lines.push([s[0], s[1], s[2], s[3], s[4], s[5], amp].map(|f| f as f32));
        }
    };
    for &s in &path {
        add(s);
    }
    let tip = path.last().ok_or("信号路径为空")?;
    let pin = path[0];
    let mut prev = plane(tip[5])?;
    let mut kind = "shared_reference_plane";
    add([tip[3], tip[4], tip[5], tip[3], tip[4], z(prev)]);
    // A signal barrel may traverse many layers. Its intermediate via
    // annuli are not signal launches and do not require separate stitches.
    let horizontal = path.iter().rev().filter(|s| (s[2] - s[5]).abs() < 1e-9);
    let close = [pin[0], pin[1], pin[2], pin[0], pin[1], pin[2]];
    for seg in horizontal.chain(std::iter::once(&close)) {
        let next = plane(seg[2])?;
        let (start, end) = (z(prev), z(next));
        if prev != next {
            let dist = |point: &[f64; 2]| (point[0] - seg[3]).hypot(point[1] - seg[4]);
            let nearest = vias
                .iter()
                .filter(|(mask, _)| {
                    *mask & super::power::bit(prev) != 0 && *mask & super::power::bit(next) != 0
                })
                .map(|(_, p)| p)
                .min_by(|a, b| dist(a).total_cmp(&dist(b)))
                .ok_or("信号换层附近未找到跨越两个参考层的参考网络过孔")?;
            worst = worst.max(dist(nearest));
            let [vx, vy] = *nearest;
            add([seg[3], seg[4], start, vx, vy, start]);
            add([vx, vy, start, vx, vy, end]);
            add([vx, vy, end, seg[3], seg[4], end]);
            kind = "nearest_reference_via";
        }
        add([seg[3], seg[4], end, seg[0], seg[1], end]);
        prev = next;
    }
    add([pin[0], pin[1], z(prev), pin[0], pin[1], pin[2]]);
    Ok((lines, kind, worst))
}

fn conditions(p: &Value, case: &Value, to: &str, primary: bool) -> Value {
    let mut c = json!({"branch_load_pf":0.0});
    for k in [
        "er",
        "dielectric_mm",
        "copper_um",
        "source_ohm",
        "load_ohm",
        "load_pf",
        "step_v",
        "rise_ns",
        "max_overshoot_pct",
        "max_skew_ps",
        "branch_load_pf",
        "signal_current_ma",
        "max_field_ut",
        "ground_net",
    ] {
        if case.get("driver_model").is_some()
            && matches!(k, "source_ohm" | "step_v" | "rise_ns")
            && case.get(k).is_none()
        {
            continue;
        }
        if let Some(v) = case.get(k).or_else(|| p.get(k)) {
            c[k] = v.clone();
        }
    }
    for k in ["backend", "probe_mm", "probe_samples"] {
        if let Some(v) = p.get(k) {
            c[k] = v.clone();
        }
    }
    for k in [
        "signal_net",
        "from_pad",
        "negative_net",
        "negative_from_pad",
        "negative_to_pad",
    ] {
        if (primary || !k.starts_with("negative"))
            && let Some(v) = case.get(k)
        {
            c[k] = v.clone();
        }
    }
    // A driver belongs to one source. Never copy it from a board-wide default.
    if let Some(model) = case.get("driver_model") {
        c["driver_model"] = model.clone();
        if !primary
            && case["negative_net"].is_string()
            && let Some(fields) = c["driver_model"].as_object_mut()
        {
            fields.remove("negative_from_pad");
        }
    }
    // The receiver and its sampling budget belong only to the selected pad.
    // Sweeping other branches must not apply that receiver to the entire net.
    if primary && let Some(model) = case.get("receiver_model") {
        c["receiver_model"] = model.clone();
    }
    if let Some(required) = case.get("require_overshoot") {
        c["require_overshoot"] = required.clone();
    }
    c["to_pad"] = json!(to);
    c
}

#[derive(Default)]
struct Budget {
    jobs: Vec<Job>,
    field: usize,
    notice: Names,
}
struct Field {
    lines: Lines,
    kind: &'static str,
    distance: f64,
    amp: f64,
}
struct Job {
    params: Value,
    field: Result<Field>,
    combine: bool,
    result: Value,
}
impl Budget {
    fn plan(&mut self, data: &Value, c: &Value) -> Result<Field> {
        let amp = simulation::number(c, "signal_current_ma", 10., 0.001, 10000.)?;
        let (lines, kind, distance) = contour(data, c, amp * 0.001)?;
        let count = c
            .get("probe_samples")
            .map_or(Some(129), Value::as_u64)
            .filter(|v| (9..=257).contains(v))
            .ok_or("近场采样边长需为 9 到 257 的整数")? as usize;
        let work = lines.len() * count * count;
        if work > self.field {
            self.notice
                .insert("近场超出计算预算，请缩小采样网格或分组扫描".into());
            return Err("近场采样预算已用完".into());
        }
        self.field -= work;
        Ok(Field {
            lines,
            kind,
            distance,
            amp,
        })
    }
    // Allocate budgets deterministically, then run independent jobs. The
    // Metal helper is isolated in its own process and temp directory per call.
    fn run(&mut self, data: &Value) -> Result<()> {
        if self.jobs.is_empty() {
            return Ok(());
        }
        let workers = std::thread::available_parallelism().map_or(1, |n| n.get().clamp(1, 3));
        let size = self.jobs.len().div_ceil(workers);
        std::thread::scope(|scope| {
            let mut handles = vec![];
            for chunk in self.jobs.chunks_mut(size) {
                handles.push(
                    std::thread::Builder::new()
                        .spawn_scoped(scope, move || {
                            for job in chunk {
                                job.result = probe(data, &job.params, &job.field);
                            }
                        })
                        .map_err(|e| e.to_string())?,
                );
            }
            for worker in handles {
                worker.join().map_err(|_| "逐端扫描工作线程异常")?;
            }
            Ok(())
        })
    }
}
impl Field {
    fn run(&self, data: &Value, c: &Value) -> Result<Value> {
        let sample = simulation::field_lines(data, c, &self.lines)?;
        Ok(
            json!({"peak_ut":sample["peak_ut"],"loop_area_mm2":sample["loop_area_mm2"],"peak_xyz_mm":sample["peak_xyz_mm"],
            "signal_current_ma":self.amp,"field_passed":sample["passed"],"return":self.kind,
            "stitch_distance_mm":self.distance,"backend":sample["backend"],"fallback":sample["fallback"]}),
        )
    }
}
fn numeric_max(paths: &[Value], key: &str) -> Option<f64> {
    paths
        .iter()
        .filter_map(|r| r[key].as_f64())
        .reduce(f64::max)
}
fn probe(data: &Value, c: &Value, field: &Result<Field>) -> Value {
    let mut result = json!({"to_pad":c["to_pad"],"negative_net":c["negative_net"],"negative_to_pad":c["negative_to_pad"]});
    match super::si_assessment::solve(data, c) {
        Err(err) => result["si_error"] = json!(err),
        Ok(si) => {
            for key in [
                "verdict",
                "reference_analysis",
                "driver",
                "overshoot_pct",
                "undershoot_pct",
                "skew_ps",
                "delay_ps",
                "steady_v",
                "peak_v",
                "stackup",
            ] {
                result[key] = si[key].clone();
            }
            for key in [
                "branch_length_mm",
                "branch_sections",
                "length_mm",
                "max_z_ohm",
                "min_z_ohm",
                "via_count",
            ] {
                result[key] = si["positive"][key].clone();
            }
            result["si_passed"] = si["passed"].clone();
            result["branch_load_pf"] = c["branch_load_pf"].clone();
        }
    }
    match field
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|f| f.run(data, c))
    {
        Err(err) => result["emc_error"] = json!(err),
        Ok(field) => result
            .as_object_mut()
            .unwrap()
            .extend(field.as_object().unwrap().clone()),
    }
    result
}

fn schedule(
    data: &Value,
    p: &Value,
    net: &mut Net<'_>,
    budget: &mut Budget,
) -> std::ops::Range<usize> {
    let from = net.case["from_pad"].as_str().unwrap_or_default();
    let selected = net.case["to_pad"].as_str().unwrap_or_default();
    let mut targets = net.keys.iter().filter(|s| *s != from).collect::<Vec<_>>();
    targets.sort_by_key(|s| *s != selected);
    let first = budget.jobs.len();
    if targets.is_empty()
        || !net.keys.iter().any(|s| s == from)
        || !targets.iter().any(|s| **s == selected)
    {
        net.risks
            .push("收发焊盘无效或不足两个，需指定不同的同网端点".into());
    } else if net.copper.len() > 512
        || net
            .paired
            .as_ref()
            .is_some_and(|b| rows(data).filter(|o| o["net"] == *b).take(513).count() > 512)
    {
        net.risks.push("单网铜图元过多，请分段计算".into());
    } else {
        for &target in &targets {
            if budget.jobs.len() >= MAX_PATHS {
                budget.notice.insert("逐端计算达到上限，请分组扫描".into());
                net.risks.push("达到计算上限，剩余端点待复核".into());
                break;
            }
            let primary = target == selected;
            let c = conditions(p, &net.case, target, primary);
            let field = budget.plan(data, &c);
            budget.jobs.push(Job {
                params: c,
                field,
                combine: primary && !net.negative,
                result: Value::Null,
            });
        }
    }
    first..budget.jobs.len()
}
fn inspect(name: &str, net: &mut Net<'_>, jobs: &mut [Job]) -> Value {
    let from = net.case["from_pad"].as_str().unwrap_or_default();
    let selected = net.case["to_pad"].as_str().unwrap_or_default();
    let total = net.keys.iter().filter(|s| *s != from).count();
    let paths = jobs.iter_mut().map(|j| j.result.take()).collect::<Vec<_>>();
    // A solved nominal waveform does not cover a missing receiver time window
    // or an unevaluable mandatory limit. Keep the waveform metrics for review.
    let covered = |v: &Value| {
        v["si_passed"].is_boolean()
            && v["verdict"]["level"] != "UNKNOWN"
            && v["verdict"]["receiver"]["status"] != "UNKNOWN"
    };
    let si = paths.iter().filter(|v| covered(v)).count();
    let emc = paths
        .iter()
        .filter(|v| v.get("field_passed").is_some())
        .count();
    let tested = paths
        .iter()
        .filter(|v| v.get("field_passed").is_some() && covered(v))
        .count();
    if let Some(v) = numeric_max(&paths, "stitch_distance_mm").filter(|d| *d > 0.) {
        net.risks.push(format!(
            "换层回流按最近参考过孔估算，最远 {v:.2} mm，请复核铺铜连续性及缝合位置"
        ));
    }
    if paths.iter().any(|p| p["verdict"]["action"] == "block") {
        net.risks
            .push("信号完整性出现阻断项，请核对接收端、时序和明确约束".into());
    }
    if paths.iter().any(|p| p["verdict"]["action"] == "optimize") {
        net.risks
            .push("有依据的过冲超限，建议优化端接或走线".into());
    }
    if paths.iter().any(|p| p["verdict"]["action"] == "review") {
        net.risks
            .push("信号完整性有待复核的假设，请核对驱动、负载和参考面".into());
    }
    if paths.iter().any(|p| p["field_passed"] == false) {
        net.risks
            .push("回路近场超限，复核回流面积和信号电流".into());
    }
    for key in ["si_error", "emc_error"] {
        if let Some(row) = paths.iter().find(|v| v[key].is_string()) {
            net.risks.push(format!(
                "{} 至 {}，{}",
                from,
                row["to_pad"].as_str().unwrap_or(""),
                row[key].as_str().unwrap_or("")
            ));
        }
    }
    let complete = !paths.is_empty() && tested == total;
    let failed = paths
        .iter()
        .any(|p| p["verdict"]["action"] == "block" || p["field_passed"] == false);
    let status = if failed {
        "failed"
    } else if si + emc == 0 {
        "untested"
    } else if !complete {
        "partial"
    } else if !net.risks.is_empty() {
        "review"
    } else {
        "passed"
    };
    json!({"net":name,"pad_count":net.pads.len(),"from_pad":from,"to_pad":selected,"source_assumed":net.assumed,
        "negative_net":net.paired,"status":status,"complete":complete,"passed":!failed&&complete,
        "total_paths":total,"tested_paths":tested,"si_paths":si,"emc_paths":emc,
        "peak_ut":numeric_max(&paths,"peak_ut"),"worst_overshoot_pct":numeric_max(&paths,"overshoot_pct"),
        "worst_delay_ps":numeric_max(&paths,"delay_ps"),"risks":net.risks,"paths":paths})
}

fn combine(data: &Value, p: &Value, budget: &mut Budget) -> Value {
    let mut contour = vec![];
    let mut labels = vec![];
    for job in &mut budget.jobs {
        if job.combine
            && job.result.get("field_passed").is_some()
            && let Ok(field) = &mut job.field
        {
            let c = &job.params;
            labels.push(json!({"net":c["signal_net"],"from_pad":c["from_pad"],"to_pad":c["to_pad"],"negative_net":c["negative_net"],"signal_current_ma":field.amp,"return":field.kind}));
            contour.append(&mut field.lines);
        }
    }
    if contour.is_empty() {
        return Value::Null;
    }
    match simulation::field_lines(data, p, &contour) {
        Ok(mut em) => {
            em["model"] = json!("quasistatic_coherent_loops");
            em["return"] = json!("per_loop");
            em["loop_count"] = json!(labels.len());
            em["loops"] = json!(labels);
            em.as_object_mut().unwrap().remove("signal_current_ma");
            em["assumptions"] = json!(
                "逐网取指定主端点，未指定则用最远焊盘。所有主回路以设定电流同时同相激励，差分对正反向各一次。先合成磁场矢量再取模，各分支不重复计入。该工况无法推断不同相位或完整 EMC 性能。"
            );
            em
        }
        Err(err) => {
            budget.notice.insert(format!("合成近场失败，{err}"));
            Value::Null
        }
    }
}

pub(super) fn analyze(data: &Value, p: &Value) -> Result<Value> {
    let (mut nets, excluded) = inventory(data, p)?;
    let mut budget = Budget {
        field: MAX_FIELD_WORK,
        ..Default::default()
    };
    let (mut couplings, checked) = coupling(data, &nets, p)?;
    if !checked {
        budget
            .notice
            .insert("邻线检查遇到曲线或超出预算，仅显示部分平行段".into());
    }
    for (i, pair) in couplings.iter_mut().enumerate() {
        let widths = pair["net_widths_nm"].as_array().unwrap();
        let xt = if i >= 64 {
            Err("串扰求解仅覆盖累计平行长度最长的 64 组".into())
        } else if widths
            .iter()
            .any(|item| item.as_array().is_none_or(|ws| ws.len() != 1))
        {
            Err("平行段内同一网络含多种线宽，请分段复核".into())
        } else {
            si::crosstalk(
                data,
                p,
                pair["layer"].as_str().ok_or("串扰走线铜层无效")?,
                [0, 1].map(|k| widths[k][0].as_f64().unwrap() / MM),
                pair["gap_mm"].as_f64().unwrap(),
                pair["length_mm"].as_f64().unwrap(),
            )
        };
        let hint = match &xt {
            Ok(v) => format!(
                "估算近端 {:.2} mV、远端 {:.2} mV",
                v["next_mv"].as_f64().unwrap(),
                v["fext_mv"].as_f64().unwrap()
            ),
            Err(e) => e.clone(),
        };
        pair["crosstalk"] = xt.unwrap_or_else(|e| json!({"error":e}));
        for (a, b) in [("a", "b"), ("b", "a")] {
            if let Some(net) = nets.get_mut(pair[a].as_str().unwrap_or_default()) {
                net.risks.push(format!(
                    "与 {} 平行 {:.2} mm，最小间距 {:.3} mm，{hint}",
                    pair[b].as_str().unwrap_or(""),
                    pair["length_mm"].as_f64().unwrap_or(0.),
                    pair["gap_mm"].as_f64().unwrap_or(0.)
                ));
            }
        }
    }
    let ranges = nets
        .values_mut()
        .map(|net| schedule(data, p, net, &mut budget))
        .collect::<Vec<_>>();
    budget.run(data)?;
    let combined = combine(data, p, &mut budget);
    let reports = nets
        .iter_mut()
        .zip(ranges)
        .map(|((key, net), range)| inspect(key, net, &mut budget.jobs[range]))
        .collect::<Vec<_>>();
    let count = |k: &str| {
        reports
            .iter()
            .filter(|r| r[k].as_u64().unwrap_or(0) > 0)
            .count()
    };
    let sum = |k: &str| reports.iter().filter_map(|r| r[k].as_u64()).sum::<u64>();
    let xt_count = couplings
        .iter()
        .filter(|v| v["crosstalk"]["next_mv"].is_number())
        .count();
    if xt_count < couplings.len() {
        budget
            .notice
            .insert("部分邻线只检查几何间距，串扰模型未覆盖".into());
    }
    let complete = checked
        && xt_count == couplings.len()
        && !reports.is_empty()
        && reports.iter().all(|r| r["complete"] == true)
        && !combined.is_null();
    let passed =
        complete && combined["passed"] == true && reports.iter().all(|r| r["passed"] == true);
    Ok(
        json!({"signal_nets":reports.len(),"si_nets":count("si_paths"),"emc_nets":count("emc_paths"),
        "total_paths":sum("total_paths"),"tested_paths":sum("tested_paths"),"si_paths":sum("si_paths"),"emc_paths":sum("emc_paths"),
        "complete":complete,"passed":passed,"nets":reports,"excluded":excluded,"couplings":couplings,
        "coupling_complete":checked,"crosstalk_pairs":xt_count,"combined":combined,"notice":budget.notice,
        "assumptions":"候选信号逐端点计算，源端优先选芯片焊盘。只指定端点对按差分处理，多余支路以开路或设定电容端接。同层邻线按累计重叠长度和最小间距等效为单段。等宽用偶奇模，非等宽用二维截面电容和电感矩阵，两线按全局源阻和负载端接，串扰取分别激励的较大值，忽略铜厚、过孔、其余布线及多线同时切换。内层使用单参考面等效微带，忽略跨层耦合。单端回流为理想镜像，更换参考层时使用跨接两层的最近参考过孔近似。激励、负载和实际回流需另行核对。"}),
    )
}
