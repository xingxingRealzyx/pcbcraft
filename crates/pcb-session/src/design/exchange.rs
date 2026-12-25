//! Electrical exchange between schematic instances, sealed component models and PCB land patterns.
#[cfg(test)]
mod dnp_tests;
mod eco;
pub(super) use eco::verify_links;
mod erc;
pub(super) use erc::check as check_erc;
mod schematic;
use super::{DesignSession, geometry, text};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::Path,
};
use uuid::Uuid;

type Point = (i64, i64);
fn uid() -> String {
    Uuid::now_v7().to_string()
}
fn rows<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}
pub(super) fn nm(v: &Value) -> Result<i64, String> {
    let n = v
        .as_f64()
        .filter(|v| v.is_finite() && v.abs() < 1e8)
        .ok_or("无效的毫米坐标")?;
    Ok((n * 1e6).round() as i64)
}
fn xy(o: &Value) -> Point {
    (o["x"].as_i64().unwrap_or(0), o["y"].as_i64().unwrap_or(0))
}
fn geometry_resource(bundle: &Value, key: &str) -> Result<Value, String> {
    let path = bundle["manifest"]["facets"][key]["source"]["path"]
        .as_str()
        .ok_or("器件资源路径缺失")?;
    let raw = bundle["resources"][path]
        .as_str()
        .ok_or("缺少器件资源内容")?;
    let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
    if bundle["manifest"]["facets"][key]["source"]["sha256"] != digest {
        return Err(format!("器件 {key} 资源校验失败"));
    }
    serde_json::from_str(raw).map_err(|e| e.to_string())
}
pub(super) fn place_bundle(
    s: &mut DesignSession,
    idx: usize,
    p: &Value,
    bundle: &Value,
    library: &str,
) -> Result<Value, String> {
    place_at(s, idx, p, bundle, library, None)
}

pub(super) fn bind_bundle(
    s: &mut DesignSession,
    idx: usize,
    p: &Value,
    bundle: &Value,
    source: &str,
) -> Result<Value, String> {
    let id = text(p, "id")?;
    let data = &s.docs[idx].file.data;
    let obj = rows(data, "objects")
        .find(|v| v["id"] == id && v["type"] == "component")
        .ok_or("找不到待绑定的器件")?;
    if obj["locked"] == true {
        return Err("器件已锁定".into());
    }
    let mut params = p.clone();
    params["reference"] = json!(text(obj, "name")?);
    params["x"] = obj["x"].clone();
    params["y"] = obj["y"].clone();
    place_at(s, idx, &params, bundle, source, Some(id))
}

pub(super) fn instance_pins(symbol: &Value) -> Result<Vec<Value>, String> {
    let bounds = &symbol["body"]["bounds_xy"];
    let (x0, y0, x1, y1) = (
        nm(&bounds[0])?,
        nm(&bounds[1])?,
        nm(&bounds[2])?,
        nm(&bounds[3])?,
    );
    let (cx, cy) = ((x1 + x0) / 2, (y1 + y0) / 2);
    rows(symbol,"pins").map(|pin|{
        let a=&pin["connection_xy"];let b=&pin["body_xy"];
        Ok::<_,String>(json!({"number":pin["id"],"name":pin["name"],"electrical_type":pin["electrical_type"],"x":nm(&a[0])?-cx,"y":nm(&a[1])?-cy,"x2":nm(&b[0])?-cx,"y2":nm(&b[1])?-cy}))
    }).collect()
}

fn place_at(
    s: &mut DesignSession,
    idx: usize,
    p: &Value,
    bundle: &Value,
    library: &str,
    replace_id: Option<&str>,
) -> Result<Value, String> {
    let symbol = geometry_resource(bundle, "symbol")?;
    let bounds = &symbol["body"]["bounds_xy"];
    let (x0, y0, x1, y1) = (
        nm(&bounds[0])?,
        nm(&bounds[1])?,
        nm(&bounds[2])?,
        nm(&bounds[3])?,
    );
    let pins = instance_pins(&symbol)?;
    let model_key = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(bundle).map_err(|e| e.to_string())?)
    );
    let d = &s.docs[idx];
    let mut data = d.file.data.clone();
    let refdes = text(p, "reference")?;
    if rows(&data, "objects")
        .any(|o| o["type"] == "component" && o["name"] == refdes && o["id"].as_str() != replace_id)
    {
        return Err(format!("位号 {refdes} 已被使用"));
    }
    let value = p.get("value").unwrap_or(&bundle["manifest"]["name"]);
    if !value.is_string() {
        return Err("器件值须为字符串".into());
    }
    let obj = json!({"id":uid(),"type":"component","name":refdes,"value":value,"component_id":bundle["manifest"]["id"],
        "symbol_kind":symbol["kind"].as_str().unwrap_or("ic"),
        "model_key":model_key,"library":library,"pins":pins,"w":x1-x0,"h":y1-y0,
        "x":p["x"].as_i64().ok_or("x 需要纳米整数")?,"y":p["y"].as_i64().ok_or("y 需要纳米整数")?});
    if data["models"].is_null() {
        data["models"] = json!({});
    }
    data["models"]
        .as_object_mut()
        .ok_or("文档器件资源损坏")?
        .insert(model_key, bundle.clone());
    if let Some(id) = replace_id {
        let item = data["objects"]
            .as_array_mut()
            .and_then(|items| items.iter_mut().find(|o| o["id"] == id))
            .ok_or("原器件已移除")?;
        // Unbound legacy symbols can have connected pins. Compare the entire
        // multiset so stacked or repeated numbers cannot conceal lost anchors.
        if item.get("pins").is_some_and(|pins| !pins.is_array()) {
            return Err("原器件的引脚列表无效".into());
        }
        if item["model_key"].is_string() || rows(item, "pins").next().is_some() {
            let terminals = |v: &Value| {
                let mut pins: Vec<_> = rows(v, "pins")
                    .map(|pin| {
                        (
                            pin["number"].to_string(),
                            pin["x"].as_i64(),
                            pin["y"].as_i64(),
                        )
                    })
                    .collect();
                pins.sort_unstable();
                pins
            };
            if terminals(item) != terminals(&obj) {
                return Err("替代符号的引脚编号或位置不同，请先核对接线".into());
            }
        }
        for key in [
            "component_id",
            "model_key",
            "library",
            "pins",
            "symbol_kind",
            "w",
            "h",
            "value",
        ] {
            item[key] = obj[key].clone();
        }
        let candidate = item.clone();
        if p["preview"] == true {
            let report = netlist(&data)?;
            return Ok(
                json!({"component":candidate,"nets":report["nets"],"diagnostics":report["diagnostics"],"revision":d.file.revision}),
            );
        }
        if p["expected_revision"].as_u64() != Some(d.file.revision) || p["preview"] != false {
            return Err("绑定前需要核对原理图修订和引脚".into());
        }
    } else {
        geometry::edit("sch", &mut data, "object.add", &json!({"object":obj}))?;
    }
    s.docs[idx].replace(data)?;
    Ok(s.workspace())
}

#[derive(Default)]
struct Nodes {
    points: BTreeMap<Point, usize>,
    parent: Vec<usize>,
}
impl Nodes {
    fn add(&mut self, p: Point) -> usize {
        let n = self.parent.len();
        *self.points.entry(p).or_insert_with(|| {
            self.parent.push(n);
            n
        })
    }
    fn root(&mut self, mut n: usize) -> usize {
        while self.parent[n] != n {
            self.parent[n] = self.parent[self.parent[n]];
            n = self.parent[n];
        }
        n
    }
    fn join(&mut self, a: usize, b: usize) {
        let x = self.root(a);
        let y = self.root(b);
        self.parent[y] = x;
    }
}
fn on_wire(p: Point, a: Point, b: Point) -> bool {
    if p.0 < a.0.min(b.0) || p.0 > a.0.max(b.0) || p.1 < a.1.min(b.1) || p.1 > a.1.max(b.1) {
        return false;
    }
    let dx = i128::from(b.0) - i128::from(a.0);
    let dy = i128::from(b.1) - i128::from(a.1);
    (i128::from(p.0) - i128::from(a.0))
        .checked_mul(dy)
        .zip((i128::from(p.1) - i128::from(a.1)).checked_mul(dx))
        .is_some_and(|(x, y)| x == y)
}
pub(super) fn pin_position(c: &Value, p: &Value) -> Result<Point, String> {
    let (x, y) = xy(p);
    let (ox, oy) = xy(c);
    let negate = |v: i64| v.checked_neg().ok_or("引脚坐标溢出");
    let (x, y) = match c["rotation"].as_i64().unwrap_or(0).rem_euclid(360) {
        0 => (x, y),
        90 => (negate(y)?, x),
        180 => (negate(x)?, negate(y)?),
        270 => (y, negate(x)?),
        _ => return Err("电气符号旋转须为 90° 的整数倍".into()),
    };
    Ok((
        ox.checked_add(x).ok_or("引脚坐标溢出")?,
        oy.checked_add(y).ok_or("引脚坐标溢出")?,
    ))
}
/// Compute the same electrical connectivity used for ERC and board synchronization.
pub fn netlist(data: &Value) -> Result<Value, String> {
    let mut nodes = Nodes::default();
    let mut edges = vec![];
    let mut terminals = vec![];
    let mut labels = vec![];
    let mut probes = BTreeMap::new();
    let mut missing = vec![];
    let mut refs = BTreeSet::new();
    for o in rows(data, "objects") {
        let at = xy(o);
        match o["type"].as_str() {
            Some("wire") => {
                let end = (
                    o["x2"].as_i64().ok_or("导线缺少终点")?,
                    o["y2"].as_i64().ok_or("导线缺少终点")?,
                );
                let a = nodes.add(at);
                let b = nodes.add(end);
                nodes.join(a, b);
                edges.push((a, at, end));
            }
            Some("net_label" | "power" | "port") => {
                let name = text(o, "name")?;
                labels.push((nodes.add(at), name));
                if o.get("test_point").is_some() {
                    let probe = text(o, "test_point")?;
                    if probe.trim().is_empty()
                        || probes.insert(probe, (nodes.add(at), name)).is_some()
                    {
                        return Err("测试点必须具名且唯一".into());
                    }
                }
            }
            Some("junction") => {
                nodes.add(at);
            }
            Some("component") => {
                let name = text(o, "name")?;
                if !refs.insert(name) {
                    return Err(format!("位号重复：{name}"));
                }
                if o["pins"].as_array().is_none_or(Vec::is_empty) {
                    missing.push(json!({"code":"UNBOUND_COMPONENT","message":format!("{name} 未绑定器件模型"),"object_id":o["id"],"severity":"error"}));
                }
                for pin in rows(o, "pins") {
                    let pos = pin_position(o, pin)?;
                    terminals.push((nodes.add(pos),json!({"reference":name,"pin":pin["number"],"name":pin["name"],"object_id":o["id"],"electrical_type":pin["electrical_type"],"xy_nm":[pos.0,pos.1]})));
                }
            }
            _ => {}
        }
    }
    let points: Vec<_> = nodes.points.iter().map(|(p, i)| (*p, *i)).collect();
    for (node, a, b) in edges {
        for &(point, i) in &points {
            if on_wire(point, a, b) {
                nodes.join(node, i);
            }
        }
    }
    // Verify the local connection before equal labels merge disconnected islands.
    let mut test_points = BTreeMap::new();
    for (probe, (node, name)) in probes {
        let root = nodes.root(node);
        if terminals.iter().any(|(i, _)| nodes.root(*i) == root) {
            test_points.insert(probe, name);
        } else {
            missing.push(json!({"code":"FLOATING_TEST_POINT","severity":"error","message":format!("测试点 {probe} 未接到器件")}));
        }
    }
    let mut by_name = BTreeMap::new();
    for &(idx, name) in &labels {
        if let Some(prev) = by_name.insert(name, idx) {
            nodes.join(idx, prev);
        }
    }
    let mut names: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
    for (i, name) in labels {
        names.entry(nodes.root(i)).or_default().insert(name);
    }
    let nets = collect_nets(&mut nodes, terminals, &names, &mut missing);
    let mut result = json!({"nets":nets,"diagnostics":missing,"valid":missing.is_empty()});
    if !test_points.is_empty() {
        result["test_points"] = json!(test_points);
    }
    Ok(result)
}

fn collect_nets(
    nodes: &mut Nodes,
    terminals: Vec<(usize, Value)>,
    names: &BTreeMap<usize, BTreeSet<&str>>,
    missing: &mut Vec<Value>,
) -> Vec<Value> {
    let mut groups: BTreeMap<usize, Vec<Value>> = BTreeMap::new();
    for (i, p) in terminals {
        groups.entry(nodes.root(i)).or_default().push(p);
    }
    for k in names.keys() {
        groups.entry(*k).or_default();
    }
    let mut nets = vec![];
    for (root, mut pins) in groups {
        pins.sort_by_cached_key(|p| {
            (
                p["reference"].as_str().unwrap_or("").to_owned(),
                p["pin"].as_str().unwrap_or("").to_owned(),
            )
        });
        let aliases = names.get(&root);
        let name = aliases.and_then(|a| a.first().copied()).map_or_else(
            || {
                format!(
                    "Net-{}-{}",
                    pins[0]["reference"].as_str().unwrap_or(""),
                    pins[0]["pin"].as_str().unwrap_or("")
                )
            },
            str::to_owned,
        );
        if let Some(group) = aliases.filter(|g| g.len() > 1) {
            missing.push(json!({"code":"CONFLICTING_NET_NAMES","severity":"error","message":format!("同一网络有多个名称：{}",group.iter().copied().collect::<Vec<_>>().join(", "))}));
        }
        nets.push(json!({"name":name,"pins":pins}));
    }
    nets.sort_by_cached_key(|n| n["name"].as_str().unwrap_or("").to_owned());
    nets
}

fn configure_transfer(data: &mut Value, sheet: &Value, p: &Value) -> Result<(), String> {
    let brief = p
        .get("brief")
        .or_else(|| sheet.get("design_brief"))
        .map(super::requirements::normalize)
        .transpose()?;
    super::requirements::configure_board(data, p, brief.as_ref())?;
    if let Some(b) = &brief {
        let size = &b["items"]["mechanical"];
        if size.get("width_mm").is_some() || size.get("height_mm").is_some() {
            data["objects"]
                .as_array_mut()
                .ok_or("缺少板图对象")?
                .push(super::requirements::outline(Some(b)));
        }
    }
    Ok(())
}

fn board_data(sheet: &Value) -> Result<Value, String> {
    let nl = netlist(sheet)?;
    if nl["valid"] != true {
        return Err(nl["diagnostics"].to_string());
    }
    let marked: BTreeSet<_> = rows(sheet, "objects")
        .filter(|o| o["type"] == "no_connect")
        .map(xy)
        .collect();
    if erc::check(None, sheet, &nl)?["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|i| i["code"] == "NC_CONNECTED")
    {
        return Err("标记为未连接的引脚已接线，无法转板".into());
    }
    let mut intentional_nc = BTreeSet::new();
    let mut nets = BTreeMap::new();
    for n in rows(&nl, "nets") {
        for p in rows(n, "pins") {
            let terminal = (text(p, "reference")?, text(p, "pin")?);
            if p["electrical_type"] == "no_connect"
                || marked.contains(&(
                    p["xy_nm"][0].as_i64().unwrap_or_default(),
                    p["xy_nm"][1].as_i64().unwrap_or_default(),
                ))
            {
                intentional_nc.insert(terminal);
            } else {
                nets.insert(terminal, text(n, "name")?);
            }
        }
    }
    let mut objs = vec![];
    for (i, c) in rows(sheet, "objects")
        .filter(|o| o["type"] == "component")
        .enumerate()
    {
        let key = text(c, "model_key")?;
        let bundle = &sheet["models"][key];
        let land = geometry_resource(bundle, "land")?;
        let refdes = text(c, "name")?;
        let x = i64::try_from(i % 6).unwrap_or(0) * 15_000_000;
        let y = -(i64::try_from(i / 6).map_err(|_| "器件过多")?) * 15_000_000;
        let footprint = uid();
        let mut instance = json!({"type":"footprint","id":footprint,"name":refdes,"x":x,"y":y,"w":nm(&land["outline_size_mm"][0])?,"h":nm(&land["outline_size_mm"][1])?,
            "layer":"Top Layer","value":c["value"],"library":land["footprint_id"],"model_key":key,"source_instance":c["id"]});
        if let Some(dnp) = c.get("dnp") {
            instance["dnp"] = json!(dnp.as_bool().ok_or("原理图不装配标记须为布尔值")?);
        }
        super::paste::project(&land, &mut instance)?;
        objs.push(instance);
        let map: BTreeMap<_, _> = rows(&bundle["manifest"]["facets"]["land"], "pin_pad_map")
            .map(|m| Ok::<_, String>((text(m, "land_pad")?, text(m, "symbol_pin")?)))
            .collect::<Result<_, _>>()?;
        for pad in rows(&land, "pads") {
            let number = text(pad, "id")?;
            let net = map
                .get(number)
                .and_then(|pin| nets.get(&(refdes, *pin)))
                .copied()
                .unwrap_or("");
            let layer = match pad["layer"].as_str() {
                Some("bottom_copper" | "Bottom Layer" | "B.Cu") => "Bottom Layer",
                _ => "Top Layer",
            };
            let mut physical = json!({"type":"pad","id":uid(),"parent":footprint,"name":format!("{refdes}-{number}"),"number":pad["number"].as_str().unwrap_or(number),"land_id":number,"net":net,
                "x":x.checked_add(nm(&pad["xy_mm"][0])?).ok_or("焊盘 X 超出范围")?,"y":y.checked_add(nm(&pad["xy_mm"][1])?).ok_or("焊盘 Y 超出范围")?,"w":nm(&pad["size_mm"][0])?,"h":nm(&pad["size_mm"][1])?,
                "layer":layer,"shape":pad["shape"],"mount":pad["mount"]});
            if map
                .get(number)
                .is_some_and(|pin| intentional_nc.contains(&(refdes, *pin)))
            {
                physical["intentional_nc"] = json!(true);
            }
            crate::library::copy_pad_attributes(pad, &mut physical);
            for key in ["drill", "drill_x", "drill_y"] {
                if let Some(v) = pad.get(format!("{key}_mm")) {
                    physical[key] = json!(nm(v)?);
                }
            }
            if physical["drill"].as_i64().is_some_and(|d| d > 0) {
                physical["plated"] = json!(pad["mount"] != "np_thru_hole");
            }
            objs.push(physical);
        }
    }
    if objs.is_empty() {
        return Err("原理图中没有可传递的器件".into());
    }
    let mut board =
        json!({"objects":objs,"models":sheet["models"],"nets":nl["nets"],"grid_nm":250_000});
    if let Some(apps) = sheet.get("applications") {
        board["applications"] = apps.clone();
    }
    Ok(board)
}
fn bom(data: &Value) -> Result<Value, String> {
    let mut omitted = Vec::new();
    let mut groups: BTreeMap<(String, String, bool), Vec<String>> = BTreeMap::new();
    for o in rows(data, "objects").filter(|o| o["type"] == "component") {
        let dnp = match o.get("dnp") {
            Some(v) => v.as_bool().ok_or("原理图不装配标记须为布尔值")?,
            None => false,
        };
        if dnp {
            omitted.push(text(o, "name")?);
        }
        groups
            .entry((
                o["value"].as_str().unwrap_or("").into(),
                o["component_id"].as_str().unwrap_or("").into(),
                dnp,
            ))
            .or_default()
            .push(o["name"].as_str().unwrap_or("").into());
    }
    let mut items = Vec::new();
    let mut dnp_items = Vec::new();
    for ((value, id, dnp), mut refs) in groups {
        refs.sort();
        let dest = if dnp { &mut dnp_items } else { &mut items };
        dest.push(json!({"value":value,"component_id":id,"quantity":refs.len(),"references":refs}));
    }
    omitted.sort_unstable();
    Ok(
        json!({"items":items,"dnp_items":dnp_items,"dnp":omitted,"variant":data["assembly_variants"]["active"]}),
    )
}
fn preview(doc: &super::Document, p: &Value) -> Result<Value, String> {
    doc.writable()?;
    let method = text(p, "method")?;
    let mut next = doc.file.data.clone();
    geometry::edit(&doc.file.kind, &mut next, method, &p["params"])?;
    let (next, _) = doc.prepare_change(next)?;
    let before: BTreeMap<_, _> = rows(&doc.file.data, "objects")
        .map(|o| (o["id"].as_str().unwrap_or(""), o))
        .collect();
    let after: BTreeMap<_, _> = rows(&next, "objects")
        .map(|o| (o["id"].as_str().unwrap_or(""), o))
        .collect();
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|id| before.get(id) != after.get(id))
        .map(|id| json!({"id":id,"before":before.get(id),"after":after.get(id)}))
        .collect();
    Ok(json!({"revision":doc.file.revision,"changes":changed,"changed":doc.file.data!=next}))
}
fn summary(doc: &super::Document) -> Value {
    let mut counts = BTreeMap::new();
    for o in rows(&doc.file.data, "objects") {
        *counts
            .entry(o["type"].as_str().unwrap_or("unknown"))
            .or_insert(0_u64) += 1;
    }

    json!({"id":doc.id,"name":doc.file.name,"kind":doc.file.kind,"revision":doc.file.revision,"dirty":doc.dirty(),"read_only":doc.read_only,"counts":counts,"layer_count":(doc.file.kind=="pcb").then(||super::stackup::names(&doc.file.data).len()),"layers":doc.file.data["layers"],"bounds":doc.file.data["bounds"],"board_bounds_nm":doc.file.data["board_bounds_nm"]})
}
pub(super) fn request(s: &mut DesignSession, m: &str, p: &Value) -> Result<Value, String> {
    let idx = s.index(p, false)?;
    let doc = &s.docs[idx];
    doc.revision_check(p)?;
    if m == "edit.preview" {
        return preview(doc, p);
    }
    if m == "document.summary" {
        return Ok(summary(doc));
    }
    if m == "query.find" {
        let copper = super::stackup::names(&doc.file.data);
        let limit_layer = |o: &Value| {
            let Some(layer) = p["layer"].as_str() else {
                return true;
            };
            if doc.file.kind == "pcb"
                && super::stackup::is_copper(layer)
                && matches!(
                    o["type"].as_str(),
                    Some("pad" | "via" | "track" | "zone" | "keepout")
                )
            {
                return super::stackup::index(layer, &copper).is_some()
                    && super::routing::on_layer(o, layer);
            }
            o["layer"] == layer
        };
        let term = p["text"].as_str().unwrap_or("").to_lowercase();
        let matches: Vec<_> = rows(&doc.file.data, "objects")
            .filter(|o| {
                limit_layer(o)
                    && ["type", "net", "parent"]
                        .iter()
                        .all(|k| p.get(*k).is_none_or(|v| v == &o[*k]))
                    && (term.is_empty()
                        || ["id", "name", "value", "number", "net", "library"]
                            .iter()
                            .any(|k| {
                                o[*k]
                                    .as_str()
                                    .is_some_and(|v| v.to_lowercase().contains(&term))
                            }))
            })
            .collect();
        let offset = usize::try_from(p["offset"].as_u64().unwrap_or(0)).unwrap_or(usize::MAX);
        let limit = usize::try_from(p["limit"].as_u64().unwrap_or(50).clamp(1, 500)).unwrap_or(50);
        return Ok(
            json!({"document_id":doc.id,"revision":doc.file.revision,"total":matches.len(),"objects":matches.iter().skip(offset).take(limit).collect::<Vec<_>>()}),
        );
    }
    if doc.file.kind != "sch" {
        return Err("此操作需要原理图文档".into());
    }
    if matches!(m, "sheet.to_pcb" | "sheet.apply_eco")
        || (matches!(m, "sheet.export" | "sheet.bom" | "sheet.netlist") && p.get("path").is_some())
    {
        super::parts::require(s, "sch", &doc.file.data)?;
    }
    match m {
        "sheet.eco" | "sheet.apply_eco" => eco::update(s, idx, m, p),
        "sheet.export" => schematic::export(s, &doc.file.data, p),
        "sheet.place_component" => super::parts::from_open_library(s, idx, p),
        "sheet.to_pcb" => {
            let mut data = board_data(&doc.file.data)?;
            configure_transfer(&mut data, &doc.file.data, p)?;
            data["source_sheet"] = json!(eco::source(doc));
            geometry::check_storage("pcb", &data)?;
            s.new_document(&json!({"kind":"pcb","name":format!("{}.PcbDoc",doc.file.name.trim_end_matches(".SchDoc"))}))?;
            let new = s.index(&Value::Null, false)?;
            data["design_id"] = s.docs[new].file.data["design_id"].clone();
            s.docs[new].replace(data)?;
            Ok(s.workspace())
        }
        "sheet.erc" => erc::report(s, &doc.file.data),
        "sheet.simulate" => super::circuit::simulate(s, doc, p),
        "sheet.bom" | "sheet.netlist" => {
            let result = if m == "sheet.bom" {
                bom(&doc.file.data)?
            } else {
                netlist(&doc.file.data)?
            };
            if let Some(path) = p["path"].as_str() {
                let target = Path::new(path);
                let dir = target
                    .parent()
                    .filter(|d| !d.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));
                let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
                serde_json::to_writer_pretty(file.as_file_mut(), &result)
                    .map_err(|e| e.to_string())?;
                file.flush().map_err(|e| e.to_string())?;
                file.persist_noclobber(target).map_err(|e| e.to_string())?;
            }
            Ok(result)
        }
        _ => Err("未知原理图交换命令".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn crossing(objects: Vec<Value>) -> Value {
        let mut wires = vec![
            json!({"type":"wire","x":-10,"y":0,"x2":10,"y2":0}),
            json!({"type":"wire","x":0,"y":-10,"x2":0,"y2":10}),
            json!({"type":"net_label","x":-10,"y":0,"name":"CLOCK"}),
            json!({"type":"net_label","x":0,"y":10,"name":"DATA"}),
        ];
        wires.extend(objects);
        netlist(&json!({"objects":wires})).unwrap()
    }
    #[test]
    fn crossings_only_connect_at_a_terminal_or_junction() {
        let separate = crossing(vec![]);
        assert_eq!(separate["valid"], true);
        assert_eq!(separate["nets"].as_array().unwrap().len(), 2);
        let joined = crossing(vec![json!({"type":"junction","x":0,"y":0})]);
        assert_eq!(joined["valid"], false);
        assert_eq!(joined["diagnostics"][0]["code"], "CONFLICTING_NET_NAMES");
    }
}
