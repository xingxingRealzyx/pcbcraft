use super::{
    BTreeMap, DesignSession, Document, Result, Uuid, Value, check_instance, check_objects, compile,
    extend, fail, geometry, json, nm, optional, parts, rows, same, text,
};
use crate::design::{connectivity, engineering};
use std::collections::BTreeSet;
type Pads<'a> = BTreeMap<String, Vec<&'a Value>>;

fn pads<'a>(data: &'a Value, r: &Value) -> Result<Pads<'a>> {
    check_objects(data, "footprint", r)?;
    let mut pads = Pads::new();
    for part in rows(r, "bom") {
        let fp = rows(data, "objects")
            .find(|o| o["type"] == "footprint" && o["name"] == part["ref"])
            .ok_or("应用封装缺失")?;
        let key = text(fp, "model_key")?;
        let mut count = 0;
        let map = &data["models"][key]["manifest"]["facets"]["land"];
        for m in rows(map, "pin_pad_map") {
            let name = format!("{}.{}", text(fp, "name")?, text(m, "symbol_pin")?);
            let net = r["terminals"].get(&name).ok_or("未知引脚")?;
            let pad = rows(data, "objects")
                .find(|o| {
                    o["type"] == "pad" && o["parent"] == fp["id"] && o["land_id"] == m["land_pad"]
                })
                .ok_or_else(|| format!("缺少 {name} 焊盘"))?;
            if pad["net"].as_str() != Some(net.as_str().unwrap_or(""))
                || net.is_null() != (pad["intentional_nc"] == true)
            {
                return Err(format!("{name} 网络或 NC 标记已改变"));
            }
            pads.entry(name).or_default().push(pad);
            count += 1;
        }
        if count == 0 {
            return Err("封装缺少正式引脚映射".into());
        }
    }
    if pads.len() != r["terminals"].as_object().ok_or("缺少端点")?.len() {
        return Err("封装端子数量不符".into());
    }
    Ok(pads)
}
fn xy(v: &Value) -> Result<[i64; 2]> {
    Ok([
        v["x"].as_i64().ok_or("缺少横坐标")?,
        v["y"].as_i64().ok_or("缺少纵坐标")?,
    ])
}
fn measure(data: &Value, scene: &Value, pads: &Pads<'_>, rule: &Value) -> Result<(f64, String)> {
    let pin = |i: usize| -> Result<&Value> {
        let name = rule["pins"][i].as_str().ok_or("缺少规则端点")?;
        let items = pads.get(name).ok_or("规则端点不存在")?;
        if items.len() != 1 {
            return Err(format!("{name} 有多个物理焊盘，需指定实际端点"));
        }
        Ok(items[0])
    };
    let leg = |i, j| -> Result<_> {
        let (a, b) = (pin(i)?, pin(j)?);
        if a["net"] != b["net"] {
            return Err("测量端点不在同一网络".into());
        }
        engineering::bypass::length(data, scene, text(a, "net")?, a, b, 10_000_000_000)
    };
    let net = |i: usize| {
        rule["nets"][i]
            .as_str()
            .ok_or_else(|| "未声明网络".to_owned())
    };
    let (actual, method) = match rule["kind"].as_str() {
        Some("decoupling") => {
            let (a, b, c, d) = (pin(0)?, pin(1)?, pin(2)?, pin(3)?);
            if a["parent"] != d["parent"]
                || b["parent"] != c["parent"]
                || a["parent"] == b["parent"]
                || b["net"] == c["net"]
            {
                return Err("去耦端点不对应独立供电和回流".into());
            }
            let cap = rows(data, "objects")
                .find(|o| o["id"] == b["parent"])
                .ok_or("电容缺失")?;
            if data["models"][text(cap, "model_key")?]["manifest"]["part"]["prefix"] != "C" {
                return Err("去耦元件非电容".into());
            }
            let (feed, fm) = leg(0, 1)?;
            let (ret, rm) = leg(2, 3)?;
            ((feed + ret) as f64, format!("{fm} + {rm}"))
        }
        Some("path_length") => {
            let (len, how) = leg(0, 1)?;
            (len as f64, how.into())
        }
        Some("proximity") => {
            let [x, y] = xy(pin(0)?)?;
            let [u, v] = xy(pin(1)?)?;
            (((x - u) as f64).hypot((y - v) as f64), "pad_centers".into())
        }
        Some("trace_width") => {
            let n = net(0)?;
            let w = rows(data, "objects")
                .filter(|o| o["net"] == n && o["type"] == "track")
                .filter_map(|o| o["width"].as_i64())
                .min()
                .ok_or("没有可测走线，覆铜不能代替线宽测量")?;
            (w as f64, "minimum_track_width".into())
        }
        Some("separation") => {
            let d = geometry::net_gap(data, net(0)?, net(1)?).ok_or("没有可测的同层铜边距")?;
            (d as f64, "same_layer_copper".into())
        }
        _ => return Err("需人工评审".into()),
    };
    Ok((actual / 1e6, method))
}
fn measurements(data: &Value, r: &Value, pads: &Pads<'_>) -> Vec<Value> {
    let mut scene = json!({"layers":data["layers"],"rules":data["rules"],"board_thickness_nm":data["board_thickness_nm"],"objects":rows(data,"objects").filter(|o|o["type"]!="zone").collect::<Vec<_>>()});
    if let Some(stack) = data.get("stackup") {
        scene["stackup"] = stack.clone();
    }
    let mut result = vec![];
    for rule in rows(r, "rules") {
        if !rule.is_object() {
            result.push(fail("binding", "应用规则格式错误"));
            continue;
        }
        let mut c = rule.clone();
        c["ok"] = Value::Null;
        let min = matches!(rule["kind"].as_str(), Some("trace_width" | "separation"));
        let limit = rule[if min { "min_mm" } else { "max_mm" }].as_f64();
        if let Some(lim) = limit {
            c["limit"] = json!(lim);
        }
        match measure(data, &scene, pads, rule) {
            Ok((x, how)) => {
                c["actual"] = json!(x);
                c["unit"] = json!("mm");
                c["method"] = json!(how);
                if let Some(lim) = limit {
                    c["ok"] = json!(if min { x >= lim } else { x <= lim });
                }
            }
            Err(e) => c["reason"] = json!(e),
        }
        result.push(c);
    }
    result
}
fn affected(r: &Value) -> BTreeSet<&str> {
    rows(r, "connections")
        .filter_map(|n| n["net"].as_str())
        .collect()
}
pub(in crate::design) fn diagnostics(data: &Value, issues: &mut Vec<Value>) {
    for a in rows(data, "applications") {
        let r = &a["resolved"];
        // Fast DRC is offline. Full project verification independently recompiles
        // from the selected parts and checks this snapshot against the result.
        if r["bom"].as_array().is_none_or(Vec::is_empty)
            || rows(r, "rules").count() > 256
            || a["resolved_sha256"] != parts::digest(r)
        {
            issues.push(json!({"code":"APPLICATION_BINDING","severity":"error","message":"应用设计快照异常，请重新核对原理图和 ECO"}));
            continue;
        }
        let checks = match pads(data, r) {
            Ok(p) => measurements(data, r, &p),
            Err(e) => vec![fail("binding", &e)],
        };
        for c in checks {
            let enforced = c["level"] == "required";
            if c["ok"] == true || (!enforced && c["ok"] != false) {
                continue;
            }
            let message = c["message"].as_str().unwrap_or("应用约束");
            let detail = c["reason"].as_str().map_or_else(
                || format!("{} mm / {} mm", c["actual"], c["limit"]),
                str::to_string,
            );
            issues.push(json!({"code":"APPLICATION_RULE","severity":if enforced{"error"}else{"warning"},
           "application":a["template"]["id"],"prefix":a["prefix"],"check":c,
           "message":format!("{} · {} · {}",a["template"]["title"].as_str().unwrap_or("应用"),message,detail)}));
        }
    }
}
pub(super) fn audit(data: &Value, r: &Value) -> Result<Vec<Value>> {
    let pads = pads(data, r)?;
    let mut issues = measurements(data, r, &pads);
    let nets = affected(r);
    let conn = connectivity::inspect(data);
    if conn["complete"] != true {
        let mut local = data.clone();
        if let Some(items) = local["objects"].as_array_mut() {
            items.retain(|o| o["net"].as_str().is_some_and(|n| nets.contains(n)));
        }
        if connectivity::inspect(&local)["complete"] != true {
            issues.push(fail("connectivity", "应用包含未能完整分析的铜图元"));
        }
    }
    for gap in
        rows(&conn, "airwires").filter(|w| w["net"].as_str().is_some_and(|n| nets.contains(n)))
    {
        issues.push(fail("open", &format!("{} 存在未连接端点", gap["net"])));
    }
    Ok(issues)
}
pub(super) fn layout(data: &Value, r: &Value) -> Result<Value> {
    let mapping = pads(data, r)?;
    let before = data;
    let mut data = data.clone();
    let mut updates = vec![];
    let mut changed = BTreeSet::new();
    for p in rows(r, "placements") {
        let fp = rows(&data, "objects")
            .find(|o| o["type"] == "footprint" && o["name"] == p["ref"])
            .ok_or("未找到封装")?;
        if fp["locked"] == true || geometry::bottom(fp) {
            return Err(format!("{} 已锁定或在底面，未执行正面布局", fp["name"]));
        }
        let id = text(fp, "id")?;
        if rows(&data, "objects").any(|o| o["parent"] == id && o["locked"] == true) {
            return Err("应用包含锁定的焊盘".into());
        }
        if xy(fp)? != xy(p)?
            || fp["rotation"].as_i64().unwrap_or(0) != p["rotation"].as_i64().unwrap_or(0)
        {
            changed.insert(id.to_string());
            updates
                .push(json!({"id":id,"changes":{"x":p["x"],"y":p["y"],"rotation":p["rotation"]}}));
        }
    }
    for pad in mapping
        .values()
        .flatten()
        .filter(|o| changed.contains(o["parent"].as_str().unwrap_or("")))
    {
        if rows(&data, "objects").any(|o| {
            matches!(o["type"].as_str(), Some("track" | "via"))
                && o["net"] == pad["net"]
                && geometry::touches(o, pad)
        }) {
            return Err(format!("{} 连接已有走线或过孔，请先审核拆线", pad["name"]));
        }
    }
    geometry::edit(
        "pcb",
        &mut data,
        "object.update_many",
        &json!({"updates":updates}),
    )?;
    engineering::refill(&mut data)?;
    connectivity::preserves_connections(before, &data)?;
    let mut problems = vec![];
    let objects = data["objects"].as_array().ok_or("PCB 缺少对象")?;
    geometry::placement::check(objects, &mut problems);
    geometry::board_bounds(objects, &mut problems);
    let mut ids = changed
        .iter()
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>();
    for o in objects
        .iter()
        .filter(|o| changed.contains(o["parent"].as_str().unwrap_or("")))
    {
        ids.insert(text(o, "id")?);
    }
    geometry::check_board(&data, Some(&ids), &mut problems);
    if let Some(v) = problems.iter().find(|v| {
        (v["severity"] == "error" || v["code"] == "OUTSIDE_OUTLINE")
            && ["object_id", "related_id"]
                .iter()
                .any(|k| v[k].as_str().is_some_and(|id| ids.contains(id)))
    }) {
        return Err(format!("应用布局发生干涉：{}", v["message"]));
    }
    pads(&data, r)?;
    let a = data["applications"]
        .as_array_mut()
        .and_then(|items| items.iter_mut().find(|a| same(a, r)))
        .ok_or("缺少已绑定的应用")?;
    for k in ["x", "y", "rotation"] {
        a[k] = r[k].clone();
    }
    Ok(data)
}

fn find<'a>(d: &'a Document, p: &Value) -> Result<&'a Value> {
    if d.file.kind != "pcb" {
        return Err("需要原生 PCB 文档".into());
    }
    let id = text(p, "id")?;
    let prefix: String = optional(p, "prefix")?;
    rows(&d.file.data, "applications")
        .find(|a| a["template"]["id"] == id && a["prefix"] == prefix)
        .ok_or_else(|| "未找到该应用和实例前缀".into())
}

/// Preserve only geometry belonging to this block. Never export the entire
/// board, shared external nets, private model bytes or inferred measurements.
pub(super) fn capture(session: &DesignSession, idx: usize, params: &Value) -> Result<Value> {
    let d = &session.docs[idx];
    let instance = find(d, params)?;
    let report = super::audit(session, idx, instance)?;
    candidate(&d.file.data, instance, &report)
}
pub(super) fn candidate(data: &Value, instance: &Value, report: &Value) -> Result<Value> {
    check_instance(data, instance, report)?;
    pads(data, report)?;
    let mut template = instance["template"].clone();
    let mut ids = BTreeSet::new();
    let mut origin = None;
    let mut omitted = vec![];
    for part in template["parts"].as_array_mut().ok_or("缺少器件")? {
        let name = format!(
            "{}{}",
            text_or_empty(instance, "prefix"),
            text(part, "ref")?
        );
        let fp = rows(data, "objects")
            .find(|o| o["type"] == "footprint" && o["name"] == name)
            .ok_or("缺少封装")?;
        if geometry::bottom(fp) {
            return Err("底面模板需独立审核朝向，不能隐式镜像".into());
        }
        let [x, y] = xy(fp)?;
        let [ox, oy] = *origin.get_or_insert([x, y]);
        ids.insert(text(fp, "id")?);
        let rot = fp["rotation"].as_i64().unwrap_or(0).rem_euclid(360);
        if rot % 90 != 0 {
            return Err("仅支持正交的参考封装".into());
        }
        part["pcb_mm"] = json!([(x - ox) as f64 / 1e6, (y - oy) as f64 / 1e6, rot]);
    }
    let [ox, oy] = origin.ok_or("应用为空")?;
    let coords = |x: i64, y: i64| [(x - ox) as f64 / 1e6, (y - oy) as f64 / 1e6];
    let mut routes = vec![];
    let mut vias = vec![];
    for (name, actual) in report["net_names"].as_object().ok_or("缺少网络")? {
        let all: Vec<_> = rows(data, "objects")
            .filter(|o| o["net"] == *actual)
            .collect();
        if all.iter().any(|o| {
            o["type"] == "zone"
                || o["type"] == "arc"
                || (o["type"] == "track"
                    && ["mid_x", "mid_y", "points", "pts", "curve", "arc"]
                        .iter()
                        .any(|k| o.get(k).is_some()))
                || (o["type"] == "pad" && !ids.contains(o["parent"].as_str().unwrap_or("")))
        }) {
            omitted.push(name);
            continue;
        }
        for o in all {
            if !matches!(o["type"].as_str(), Some("via" | "track")) {
                continue;
            }
            let [x, y] = xy(o)?;
            if o["type"] == "via" {
                if o["layer"].as_str().map(geometry::layer_name) != Some("F.Cu")
                    || o["end_layer"].as_str().map(geometry::layer_name) != Some("B.Cu")
                {
                    omitted.push(name);
                    continue;
                }
                vias.push(json!({"net":name,"xy_mm":coords(x,y),"drill_mm":o["drill"].as_f64().unwrap_or(0.)/1e6,"diameter_mm":o["diameter"].as_f64().unwrap_or(0.)/1e6,"extent":"1-16"}));
                continue;
            }
            let layer = match geometry::layer_name(text(o, "layer")?) {
                "F.Cu" => 1,
                "B.Cu" => 16,
                _ => {
                    omitted.push(name);
                    continue;
                }
            };
            let end = coords(
                o["x2"].as_i64().ok_or("走线终点无效")?,
                o["y2"].as_i64().ok_or("走线终点无效")?,
            );
            routes.push(json!({"net":name,"layer":layer,"width_mm":o["width"].as_f64().ok_or("线宽缺失")?/1e6,
        "points_mm":[coords(x,y),end],"curve_deg":0}));
        }
    }
    let rev = template["revision"]
        .as_u64()
        .and_then(|x| x.checked_add(1))
        .ok_or("版本已耗尽")?;
    let origin = text(report, "template_sha256")?;
    template["revision"] = json!(rev);
    template["state"] = json!("candidate");
    if !template["metadata"].is_object() {
        template["metadata"] = json!({});
    }
    let meta = template["metadata"].as_object_mut().unwrap();
    meta.remove("validation");
    meta.insert("capture".into(),json!({"board_sha256":parts::digest(data),"binding":instance["binding"],"inputs":report["inputs"],"status":report["status"],
 "source_template_sha256":origin,"source_revision":rev-1,"scope":"local","omitted_nets":omitted,"routes":routes,"vias":vias}));
    Ok(template)
}
fn text_or_empty<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}

mod route;
pub(super) use route::route;
