//! Declarative timing groups and transactional, translated 45° bus patterns.
//! Reuse SI's physical layer order and pad-to-pad section model.
use super::{
    Document, Result, Value, end, json, layer, n, optimize, positive, routing, rows, si, text,
    traces, xy,
};
use serde::Deserialize;
use sha2::Digest;
use std::collections::{BTreeMap, BTreeSet};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    name: String,
    nets: Vec<String>,
    layer: Option<String>,
    min_gap: Option<i64>,
    max_skew_nm: Option<i64>,
    max_delay_ps: Option<f64>,
    corridor_nm: Option<[i64; 4]>,
    via_axis: Option<String>,
    #[serde(default)]
    synchronized: bool,
    #[serde(default)]
    endpoints: BTreeMap<String, [String; 2]>,
}
fn groups(r: &Value) -> Result<Vec<Group>> {
    r.get("routing_groups").map_or(Ok(vec![]), |v| {
        serde_json::from_value(v.clone()).map_err(|e| format!("布线组格式无效，{e}"))
    })
}
pub(super) fn validate(r: &Value, layers: &[String]) -> Result<()> {
    if let Some(c) = r.get("clock_nets") {
        let mut names = BTreeSet::new();
        for net in c.as_array().ok_or("clock_nets 需要数组")? {
            if !net
                .as_str()
                .is_some_and(|s| !s.trim().is_empty() && names.insert(s))
            {
                return Err("时钟网络为空或重复".into());
            }
        }
    }
    let mut names = BTreeSet::new();
    let list = groups(r)?;
    if list.len() > 64 {
        return Err("最多 64 个布线组".into());
    }
    for g in list {
        if g.name.trim().is_empty()
            || !names.insert(g.name.clone())
            || !(2..=64).contains(&g.nets.len())
            || g.nets.iter().any(|v| v.trim().is_empty())
            || g.nets.iter().collect::<BTreeSet<_>>().len() != g.nets.len()
            || g.layer.as_ref().is_some_and(|s| !layers.contains(s))
            || g.via_axis
                .as_deref()
                .is_some_and(|v| !matches!(v, "x" | "y"))
            || [g.min_gap, g.max_skew_nm]
                .into_iter()
                .flatten()
                .any(|x| !(0..=2_000_000_000).contains(&x))
            || g.max_delay_ps.is_some_and(|v| !(0.0..=1e9).contains(&v))
            || g.corridor_nm.is_some_and(|b| {
                b[0] >= b[2] || b[1] >= b[3] || b.iter().any(|v| v.unsigned_abs() > 2_000_000_000)
            })
            || g.endpoints.iter().any(|(n, p)| {
                !g.nets.contains(n) || p[0] == p[1] || p.iter().any(|s| s.trim().is_empty())
            })
        {
            return Err(format!(
                "布线组 {} 的名称、层、网络、端点或预算无效",
                g.name
            ));
        }
    }
    Ok(())
}
impl Group {
    fn pads<'a>(&self, data: &'a Value, net: &str) -> Result<[&'a Value; 2]> {
        let mut pads: Vec<_> = rows(data)
            .filter(|o| o["type"] == "pad" && o["net"] == net)
            .collect();
        if let Some(keys) = self.endpoints.get(net) {
            pads.retain(|o| keys.iter().any(|s| o["name"] == *s));
            pads.sort_by_key(|o| o["name"] != keys[0]);
        } else {
            pads.sort_by_key(|o| xy(o));
        }
        if pads.len() != 2
            || pads.iter().any(|p| text(p, "name").is_err())
            || pads[0]["name"] == pads[1]["name"]
        {
            return Err(format!(
                "{net} 需要两个唯一具名焊盘，多端网请声明 endpoints"
            ));
        }
        Ok([pads[0], pads[1]])
    }
    fn includes(&self, o: &Value) -> bool {
        if self
            .layer
            .as_ref()
            .is_some_and(|l| o["type"] == "track" && layer(o) != l)
        {
            return false;
        }
        let Some(b) = self.corridor_nm else {
            return true;
        };
        let margin = if o["type"] == "track" {
            n(o, "width", 250_000)
        } else {
            n(o, "diameter", 600_000)
        };
        let inside =
            |[x, y]: [i64; 2]| (x - b[0]).min(b[2] - x).min(y - b[1]).min(b[3] - y) * 2 >= margin;
        inside(xy(o)) && (o["type"] != "track" || inside(end(o)))
    }
    fn inspect(&self, data: &Value) -> Value {
        let mut errors = vec![];
        let mut members = vec![];
        let mut pattern = None;
        let mut alignment = None;
        let mut lengths = vec![];
        let mut delays = vec![];
        for net in &self.nets {
            let mut member = json!({"net":net});
            let mut vias = vec![];
            let mut offsets = vec![];
            let path = self.pads(data, net).and_then(|[a, b]| {
                member["from_pad"] = a["name"].clone();
                member["to_pad"] = b["name"].clone();
                member["object_id"] = a["id"].clone();
                let origin = xy(a);
                for o in rows(data).filter(|o| {
                    o["net"] == *net && matches!(o["type"].as_str(), Some("track" | "via"))
                }) {
                    if !self.includes(o) {
                        errors.push(format!("{net} 超出走廊或铜层限制"));
                        member["object_id"] = o["id"].clone();
                    }
                    if o["type"] == "via" {
                        if let Some(axis) = &self.via_axis {
                            vias.push((
                                n(o, if axis == "x" { "y" } else { "x" }, 0),
                                layer(o).to_owned(),
                                o["end_layer"].clone().to_string(),
                            ));
                        }
                    } else if self.synchronized {
                        let relative = |[x, y]: [i64; 2]| [x - origin[0], y - origin[1]];
                        let mut seg = [relative(xy(o)), relative(end(o))];
                        seg.sort_unstable();
                        offsets.push((layer(o).to_owned(), seg));
                    }
                }
                si::timing(data, net, text(a, "name")?, text(b, "name")?)
            });
            vias.sort();
            offsets.sort();
            if self.synchronized && pattern.get_or_insert_with(|| offsets.clone()) != &offsets {
                errors.push(format!("{net} 拐点或层序与组内首线不同"));
            }
            if self.via_axis.is_some() && alignment.get_or_insert_with(|| vias.clone()) != &vias {
                errors.push(format!("{net} 换层过孔数量、层对或轴线不一致"));
            }
            match path {
                Ok((len, delay)) => {
                    lengths.push(len);
                    delays.push(delay);
                    member["length_nm"] = json!(len.round() as i64);
                    member["delay_ps"] = json!(delay);
                }
                Err(e) => {
                    member["error"] = json!(e);
                    errors.push(e);
                }
            }
            members.push(member);
        }
        let spread = |values: &[f64]| {
            (values.len() == self.nets.len()).then(|| {
                values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    - values.iter().copied().fold(f64::INFINITY, f64::min)
            })
        };
        let skew = spread(&lengths);
        let delay = spread(&delays);
        if self
            .max_skew_nm
            .zip(skew)
            .is_some_and(|(max, x)| x > max as f64 + 0.5)
        {
            errors.push("长度差超限".into());
        }
        if self
            .max_delay_ps
            .zip(delay)
            .is_some_and(|(max, x)| x > max + 1e-9)
        {
            errors.push("时延差超限".into());
        }
        errors.sort();
        errors.dedup();
        json!({"name":self.name,"members":members,"status":if skew.is_none(){"unmeasured"}else if errors.is_empty(){"pass"}else{"fail"},"errors":errors,"skew_nm":skew.map(|v|v.round() as i64),"delay_spread_ps":delay,"max_skew_nm":self.max_skew_nm,"max_delay_ps":self.max_delay_ps})
    }
}
pub(super) fn audit(data: &Value, out: &mut Vec<Value>) -> Vec<Value> {
    let Ok(groups) = groups(&data["rules"]) else {
        out.push(json!({"code":"ROUTING_GROUP","severity":"error","message":"布线组格式错误"}));
        return vec![];
    };
    let mut reports = Vec::with_capacity(groups.len());
    for group in &groups {
        let row = group.inspect(data);
        if row["status"] != "pass" {
            out.push(json!({
                "code":"ROUTING_GROUP","severity":"error","group":group.name,"nets":group.nets,
                "message":format!("{} · {}",group.name,row["errors"]),"object_id":row["members"][0]["object_id"]
            }));
        }
        reports.push(row);
    }
    reports
}
/// Rectangular corridors are checked against copper extents, including dragged endpoints.
pub(super) fn violation(data: &Value, changed: &std::collections::HashSet<&str>) -> Option<Value> {
    data["rules"].get("routing_groups")?;
    for g in groups(&data["rules"]).ok()? {
        for o in rows(data).filter(|o| {
            changed.contains(o["id"].as_str().unwrap_or(""))
                && matches!(o["type"].as_str(), Some("track" | "via"))
                && g.nets.iter().any(|s| o["net"] == *s)
        }) {
            if !g.includes(o) {
                return Some(
                    json!({"severity":"error","code":"BUS_CORRIDOR","object_id":o["id"],"message":format!("{} 超出指定走廊或层",g.name)}),
                );
            }
        }
    }
    None
}
type Point = [i64; 2];
struct Pattern {
    spans: Vec<[Point; 2]>,
    axis: usize,
    translated: bool,
}
impl Pattern {
    fn new(pads: &[&Value], group: &Group) -> Result<Self> {
        let raw: Vec<_> = pads.chunks_exact(2).map(|p| [xy(p[0]), xy(p[1])]).collect();
        let Some([start, end]) = raw.first().copied() else {
            return Err("缺少总线端点".into());
        };
        let major = usize::from(start[1].abs_diff(end[1]) > start[0].abs_diff(end[0]));
        // Sort both pad rows along the travel direction, preserving named
        // endpoint orientation. Reversed pin order is not a routable fan-out.
        let mut spans = raw;
        for ([a, b], net) in spans.iter_mut().zip(&group.nets) {
            if !group.endpoints.contains_key(net) && a[major] > b[major] {
                std::mem::swap(a, b);
            }
        }
        let delta = |[a, b]: &[Point; 2]| [b[0] - a[0], b[1] - a[1]];
        let first = delta(&spans[0]);
        let translated = spans.iter().all(|pair| delta(pair) == first);
        if first == [0, 0] || group.synchronized && !translated {
            return Err("同步折弯需要相同端点位移，请复核端点或使用变间距扇出".into());
        }
        let transverse = 1 - major;
        for (index, span) in spans.iter().enumerate() {
            let step = delta(span);
            if step[major].signum() != first[major].signum()
                || step[major].abs() < step[transverse].abs()
            {
                return Err("端点没有共同的主走向或扇出空间不足".into());
            }
            for other in &spans[..index] {
                if !translated
                    && span[0][transverse].cmp(&other[0][transverse])
                        != span[1][transverse].cmp(&other[1][transverse])
                {
                    return Err("端点次序交叉，请调整布局或显式指定端点".into());
                }
            }
        }
        Ok(Self {
            spans,
            axis: major,
            translated,
        })
    }
    // Slide a shared break across the available straight run. Varying
    // diagonal lengths spread the two pitches without crossing lanes.
    fn paths(&self, eighths: i64) -> Vec<[Point; 4]> {
        let axis = self.axis;
        self.spans
            .iter()
            .map(|&[a, b]| {
                let travel = b[axis] - a[axis];
                let diagonal = (b[1 - axis] - a[1 - axis]).abs();
                if diagonal == 0 {
                    return [a, a, b, b];
                }
                let mut first = a;
                let mut second = b;
                first[axis] += (travel.abs() - diagonal) * eighths / 8 * travel.signum();
                second[axis] = first[axis] + diagonal * travel.signum();
                [a, first, second, b]
            })
            .collect()
    }
}
pub(super) fn route(data: &mut Value, p: &Value) -> Result<Value> {
    traces::safe_coords(data)?;
    let name = text(p, "group")?;
    let group = groups(&data["rules"])?
        .into_iter()
        .find(|group| group.name == name)
        .ok_or("未找到指定布线组")?;
    let mut pads = vec![];
    for net in &group.nets {
        if rows(data).any(|o| {
            o["net"] == *net && matches!(o["type"].as_str(), Some("track" | "via" | "zone"))
        }) {
            return Err(format!("{net} 已有铜，请先审查并拆线"));
        }
        pads.extend(group.pads(data, net)?);
    }
    let mut params = p.clone();
    if let Some(layer) = &group.layer {
        if p.get("layer").is_some() && p["layer"] != *layer {
            return Err("与组内指定层冲突".into());
        }
        params["layer"] = json!(layer);
    }
    let face = traces::pair_layer(data, &params, &pads)?;
    let raw = routing::actual_layer(data, &face);
    let width = positive(
        p,
        "width",
        group
            .nets
            .iter()
            .map(|net| routing::default_width(&data["rules"], net, &face, 200_000))
            .max()
            .unwrap(),
    )?;
    let pattern = Pattern::new(&pads, &group)?;
    let mut seen = BTreeSet::new();
    let mut last = String::new();
    for eighths in [4, 2, 6, 3, 5, 1, 7, 0, 8] {
        let paths = pattern.paths(eighths);
        if !seen.insert(paths.clone()) {
            continue;
        }
        let mut added = vec![];
        for (net, path) in group.nets.iter().zip(&paths) {
            for ab in path.windows(2).filter(|ab| ab[0] != ab[1]) {
                added.push(traces::track(ab[0], ab[1], net, &raw, width));
            }
        }
        let mut trial = data.clone();
        let check = traces::accept(&mut trial, &added, &std::collections::HashSet::new())
            .and_then(|()| super::guard_route(data, &trial));
        if let Err(e) = check {
            last = e;
            continue;
        }
        let metric = group.inspect(&trial);
        if metric["status"] != "pass" {
            last = metric["errors"].to_string();
            continue;
        }
        *data = trial;
        return Ok(
            json!({"group":name,"strategy":if pattern.translated{"translated"}else{"fanout"},"segments":added,"measurement":metric,"layer":face,"width":width}),
        );
    }
    Err(format!("整组没有可用路径，保留原布线。{last}"))
}
pub(super) fn plan(d: &Document) -> Result<Value> {
    let report = super::drc(d)?;
    let data = &d.file.data;
    let mut stages = vec![];
    let nets: BTreeSet<_> = rows(data)
        .filter(|o| o["type"] == "pad")
        .filter_map(|o| o["net"].as_str())
        .filter(|n| !n.is_empty())
        .collect();

    let priority: BTreeMap<_, _> = nets
        .iter()
        .map(|&net| (net, usize::from(optimize::route_priority(data, net))))
        .collect();
    let mut next = None;
    for (i, id) in [
        "power",
        "ground",
        "clocks",
        "differential",
        "bus",
        "signals",
    ]
    .iter()
    .enumerate()
    {
        let group: Vec<_> = nets
            .iter()
            .filter(|n| priority[**n] == i)
            .copied()
            .collect();
        let open: Vec<_> = report["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|x| {
                x["code"] == "UNROUTED" && x["net"].as_str().is_some_and(|n| group.contains(&n))
            })
            .collect();
        if i == 2
            && next.is_none()
            && report["decoupling"]
                .as_array()
                .is_some_and(|a| a.iter().any(|v| v["status"] != "pass"))
        {
            next = Some("decoupling");
        }
        if next.is_none() && !open.is_empty() {
            next = Some(*id);
        }
        stages.push(json!({"id":id,"nets":group,"open":open.len(),"status":if group.is_empty(){"not_applicable"}else if open.is_empty(){"pass"}else{"hold"}}));
    }
    let first = if super::board_outline(data).is_err() || nets.is_empty() {
        "placement"
    } else if let Some(id) = next {
        id
    } else if report["routing_quality"]["passed"] != true {
        "repair"
    } else if !rows(data)
        .any(|o| o["type"] == "zone" && o["generated"] != "teardrop" && o["filled"] == true)
    {
        "pour"
    } else {
        "verify"
    };
    Ok(
        json!({"next":first,"stages":stages,"groups":report.get("routing_groups").cloned().unwrap_or(json!([])),"decoupling":report.get("decoupling").cloned().unwrap_or(json!([])),"diagnostics":report["diagnostics"],"valid":report["routing_quality"]["passed"],"routing_quality":report["routing_quality"],"rules":data["rules"]}),
    )
}

/// Feed the same all-or-nothing bus operation to task.auto. Task replay
/// independently checks edit scope, protected rails, DRC and simulations.
pub(in crate::design) fn proposals(data: &Value, allowed: Option<&BTreeSet<String>>) -> Vec<Value> {
    let mut proposals = vec![];
    for g in groups(&data["rules"])
        .unwrap_or_default()
        .into_iter()
        .take(8)
    {
        if g.nets.iter().any(|net| {
            super::is_power_or_ground(data, net) || allowed.is_some_and(|a| !a.contains(net))
        }) {
            continue;
        }
        let mut copy = data.clone();
        if let Ok(mut trial) = route(&mut copy, &json!({"group":g.name})) {
            let mut parts = trial["segments"].take();
            for (i, line) in parts.as_array_mut().unwrap().iter_mut().enumerate() {
                // Stable IDs keep a checkpoint replay from generating identical proposals.
                let hash = super::Sha256::digest(format!("{}:{i}", g.name));
                line["id"] = json!(format!("bundle-{hash:x}"));
            }
            proposals.push(json!({"name":format!("总线协同布线 · {}",g.name),"add":parts}));
        }
    }
    proposals
}

/// Opt-in for generative workflows. A batch never starts a lower priority
/// stage while an earlier one is still open. Explicit single-net edits and
/// manual recovery use the ordinary operations.
pub(super) fn staged(d: &Document, working: &mut Value, p: &Value) -> Result<Value> {
    super::layer_detour::transition_limit(p)?;
    if p.get("nets").is_some() || p.get("power_first").is_some() {
        return Err("分阶段自动布线由工序选择网络，不可同时指定 nets 或 power_first".into());
    }
    let current = plan(d)?;
    let step = text(&current, "next")?;
    let data = &d.file.data;
    let stage = current["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == step)
        .ok_or_else(|| format!("请先处理工序 {step}"))?;

    let open: BTreeSet<_> = current["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["code"] == "UNROUTED")
        .filter_map(|w| w["net"].as_str())
        .collect();
    let names: Vec<_> = stage["nets"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .filter(|n| open.contains(n))
        .collect();
    if names.is_empty() {
        return Err("本工序无可布网络".into());
    }
    let mut q = p.clone();
    q["nets"] = json!(names);
    let mut result = if step == "bus" {
        let g = groups(&data["rules"])?
            .into_iter()
            .find(|g| g.nets.iter().any(|v| names.contains(&v.as_str())))
            .ok_or("缺少总线约束")?;
        if g.nets.iter().any(|v| !names.contains(&v.as_str())) {
            return Err("总线已部分连接，请先复核原有铜路".into());
        }
        q["group"] = json!(g.name);
        route(working, &q)?
    } else if step == "differential" {
        route_pair(working, q, &names)?
    } else if p["algorithm"] == "grid" {
        super::grid::route(working, &q)?
    } else {
        traces::automatic(d, working, &q)?
    };
    if result["failed"].as_array().is_some_and(|a| !a.is_empty())
        || result["budget_exhausted"] == true
    {
        return Err(format!(
            "工序 {step} 试布未完整通过，保留原板。请调整布局或拆线重布 {}",
            result["failed"]
        ));
    }
    let mut candidate = d.preview_copy();
    super::refill(working)?;
    candidate.file.data = working.clone();
    super::check_changes(data, &candidate.file.data)?;
    let next = plan(&candidate)?;
    if !matches!(step, "bus" | "differential") && next["next"] == step {
        return Err(format!(
            "工序 {step} 尚有未完成的网络，请增加试布上限或手动布线，保留原板"
        ));
    }
    let checks = |v: &Value| {
        v["diagnostics"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|q| q["severity"] == "error" && q["code"] != "UNROUTED")
            .cloned()
            .collect::<Vec<_>>()
    };
    let old = checks(&current);
    if let Some(issue) = checks(&next).iter().find(|d| !old.contains(d)) {
        return Err(format!("本次试布新增违规，保留原板。{}", issue["message"]));
    }
    result["stage"] = json!(step);
    result["next"] = next["next"].clone();

    Ok(result)
}

fn route_pair(data: &mut Value, mut q: Value, names: &[&str]) -> Result<Value> {
    let pair = data["rules"]["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|g| {
            names
                .iter()
                .any(|n| g["positive"] == *n || g["negative"] == *n)
        })
        .ok_or("缺少差分对约束")?;
    let terminals = |key: &str| -> Result<[&Value; 2]> {
        let net = text(pair, key)?;
        let mut pads: Vec<_> = rows(data)
            .filter(|o| o["net"] == net && o["type"] == "pad")
            .collect();
        if pads.len() != 2 || rows(data).any(|o| o["net"] == net && o["type"] == "track") {
            return Err("复杂差分对需要显式指定端点或先拆线".into());
        }
        pads.sort_by_key(|o| xy(o));
        Ok([pads[0], pads[1]])
    };
    let pins = super::detours::auto_order([terminals("positive")?, terminals("negative")?]);
    q["ids"] = Value::Array(
        pins.into_iter()
            .flatten()
            .map(|o| o["id"].clone())
            .collect(),
    );
    if q.get("target_ohm").is_some() {
        return super::impedance::pair(data, &q);
    }
    super::layer_detour::paired(data, &q)
}
