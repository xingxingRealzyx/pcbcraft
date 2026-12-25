//! Parameterized circuit blocks. Placement and checking use the same resolved
//! pins, values and library fingerprints as an individually placed part.
mod compile;
mod expr;
mod output_groups;
mod physical;
pub(super) use output_groups::redundant_outputs;
#[cfg(test)]
mod tests;
pub(super) use physical::diagnostics;

use super::{DesignSession, Document, exchange, geometry, parts, text};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;
pub(super) const FORMAT: &str = "pcbcraft.application/1";
pub(super) const INDEX_FORMAT: &str = "pcbcraft.applications/1";
type Vars = BTreeMap<String, f64>;
type Result<T> = std::result::Result<T, String>;
fn rows<'a>(o: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    o[k].as_array().into_iter().flatten()
}
fn optional<T: serde::de::DeserializeOwned + Default>(v: &Value, k: &str) -> Result<T> {
    v.get(k)
        .map(|x| serde_json::from_value(x.clone()).map_err(|e| format!("{k}: {e}")))
        .transpose()
        .map(Option::unwrap_or_default)
}
fn nm(x: f64) -> Result<i64> {
    if !x.is_finite() || x.abs() > 10_000. {
        return Err("几何尺寸超出范围".into());
    }
    Ok((x * 1e6).round() as i64)
}
fn level(s: &str) -> Result<()> {
    if matches!(s, "advisory" | "required" | "review") {
        Ok(())
    } else {
        Err(format!("未知约束等级 {s}"))
    }
}
fn fail(kind: &str, message: &str) -> Value {
    json!({"kind":kind,"ok":false,"level":"required","message":message})
}
fn extend(r: &mut Value, issues: Vec<Value>) {
    r["checks"]
        .as_array_mut()
        .expect("compiled report")
        .extend(issues);
    status(r);
}
fn status(r: &mut Value) {
    let held = rows(r, "checks").any(|c| c["level"] == "required" && c["ok"] != true);
    r["status"] = json!(if held { "HOLD" } else { "READY" });
    r["can_apply"] = json!(false);
}
fn instance(p: &Value, r: &Value) -> Value {
    let template = r.get("canonical_template").unwrap_or(&p["template"]);
    let mut entry = json!({"template":template,"inputs":r["inputs"],"prefix":r["prefix"],"nets":r["nets"],"x":r["x"],"y":r["y"],"rotation":r["rotation"]});
    let bill: Vec<_> = rows(r, "bom")
        .map(|b| json!([b["ref"], b["part_id"], b["model_key"], b["value"]]))
        .collect();
    let bom: Vec<_> = rows(r, "bom")
        .map(|b| json!({"ref":b["ref"],"model_key":b["model_key"],"value":b["value"]}))
        .collect();
    entry["resolved"] = json!({"rules":r["rules"],"terminals":r["terminals"],"bom":bom});
    if let Some(groups) = r.get("output_groups") {
        entry["resolved"]["output_groups"] = groups.clone();
    }
    entry["resolved_sha256"] = json!(parts::digest(&entry["resolved"]));
    entry["binding"] = json!(parts::digest(&json!([
        r["template_sha256"],
        r["inputs"],
        r["prefix"],
        r["nets"],
        bill,
        r["connections"]
    ])));
    entry
}
fn same(a: &Value, r: &Value) -> bool {
    a["template"]["id"] == r["id"] && a["prefix"] == r["prefix"]
}
fn check_instance(data: &Value, p: &Value, r: &Value) -> Result<()> {
    let a = rows(data, "applications")
        .find(|a| same(a, r))
        .ok_or("文档未绑定此应用，请从原理图更新 PCB")?;
    let expected = instance(p, r);
    if ["binding", "resolved", "resolved_sha256"]
        .iter()
        .any(|k| a[*k] != expected[*k])
    {
        return Err("模板、工况或选型指纹已变更，请先复核原理图和 ECO".into());
    }
    Ok(())
}
fn pin_name(o: &Value, p: &Value) -> Result<String> {
    Ok(format!("{}.{}", text(o, "name")?, text(p, "number")?))
}
fn check_objects(data: &Value, kind: &str, r: &Value) -> Result<()> {
    for b in rows(r, "bom") {
        let a = rows(data, "objects")
            .find(|o| o["type"] == kind && o["name"] == b["ref"])
            .ok_or_else(|| format!("缺少 {}", b["ref"]))?;
        if a["model_key"] != b["model_key"] || a["value"] != b["value"] || a["dnp"] == true {
            return Err(format!("{} 绑定、值或装配状态变化", b["ref"]));
        }
    }
    Ok(())
}
fn schematic_check(data: &Value, r: &Value) -> Result<()> {
    schematic_check_nets(data, r, &exchange::netlist(data)?)
}
fn schematic_check_nets(data: &Value, r: &Value, nl: &Value) -> Result<()> {
    check_objects(data, "component", r)?;
    if nl["valid"] != true {
        return Err(format!("应用网表冲突 {}", nl["diagnostics"]));
    }
    let marked: Vec<_> = rows(data, "objects")
        .filter(|o| o["type"] == "no_connect")
        .map(|o| json!([o["x"], o["y"]]))
        .collect();
    let mut seen = 0;
    for n in rows(nl, "nets") {
        for t in rows(n, "pins") {
            let id = format!("{}.{}", text(t, "reference")?, text(t, "pin")?);
            if let Some(expected) = r["terminals"].get(&id) {
                let nc = marked.contains(&t["xy_nm"]);
                if (expected.is_null() && (!nc || rows(n, "pins").count() != 1))
                    || (!expected.is_null()
                        && (nc || n["name"] != *expected || t["electrical_type"] == "no_connect"))
                {
                    return Err(format!("端点 {id} 的实连网络或 NC 不符，应为 {expected}"));
                }
                seen += 1;
            } else if rows(r, "internal_nets").any(|name| name == &n["name"]) {
                return Err(format!("内部网络 {} 接入外部端点 {id}", n["name"]));
            }
        }
    }
    if seen != r["terminals"].as_object().unwrap().len() {
        return Err("实际原理图端子缺失".into());
    }
    Ok(())
}
fn verify_existing(before: &Value, data: &Value) -> Result<()> {
    let after = exchange::netlist(data)?;
    let mut matched = BTreeMap::new();
    for net in rows(&after, "nets") {
        for pin in rows(net, "pins") {
            matched.insert((text(pin, "reference")?, text(pin, "pin")?), &net["name"]);
        }
    }
    for net in rows(before, "nets") {
        for pin in rows(net, "pins") {
            if matched.get(&(text(pin, "reference")?, text(pin, "pin")?)) != Some(&&net["name"]) {
                return Err("应用会改变已有端子的网络，请移动原理图区域或检查标签".into());
            }
        }
    }
    Ok(())
}
fn schematic(session: &DesignSession, idx: usize, params: &Value, report: &Value) -> Result<Value> {
    let doc = &session.docs[idx];
    if rows(&doc.file.data, "applications").any(|a| same(a, report)) {
        return Err("同名应用已存在，请换用不同的位号前缀".into());
    }
    let old = exchange::netlist(&doc.file.data)?;
    for (port, name) in report["net_names"].as_object().ok_or("缺少网络声明")? {
        if !rows(&params["template"], "ports").any(|net| net == port)
            && rows(&old, "nets").any(|net| net["name"] == *name)
        {
            return Err(format!("内部网络 {name} 已存在，请设置不同前缀"));
        }
    }
    let mut trial = DesignSession {
        docs: vec![doc.preview_copy()],
        active: Some(doc.id.clone()),
        library_home: session.library_home.clone(),
        ..DesignSession::default()
    };
    let lib = parts::library(&trial, false)?;
    let mut labels = vec![];
    for part in rows(report, "bom") {
        let xy = &part["sch_nm"];
        let args = json!({"reference":part["ref"],"part_id":part["part_id"],"expected_model_key":part["model_key"],"x":xy[0],"y":xy[1]});
        parts::place(&mut trial, 0, "parts.place", &args, &lib)?;
        let sheet = &mut trial.docs[0];
        sheet.undo.clear();
        let component = rows(&sheet.file.data, "objects")
            .find(|o| o["type"] == "component" && o["name"] == part["ref"])
            .ok_or("放置后缺少器件")?;
        for pin in rows(component, "pins") {
            let (x, y) = exchange::pin_position(component, pin)?;
            let net = &report["terminals"][pin_name(component, pin)?];
            let id = Uuid::now_v7().to_string();
            if net.is_null() {
                labels.push(json!({"id":id,"type":"no_connect","x":x,"y":y}));
            } else {
                let dx = (pin["x"].as_i64().unwrap_or_default()
                    - pin["x2"].as_i64().unwrap_or_default())
                .signum()
                    * 2_540_000;
                let dy = (pin["y"].as_i64().unwrap_or_default()
                    - pin["y2"].as_i64().unwrap_or_default())
                .signum()
                    * 2_540_000;
                if dx != 0 || dy != 0 {
                    labels.push(json!({"id":Uuid::now_v7().to_string(),"type":"wire","x":x,"y":y,"x2":x+dx,"y2":y+dy}));
                }
                labels.push(json!({"id":id,"type":"net_label","name":net,"x":x+dx,"y":y+dy}));
            }
        }
    }
    let mut data = trial.docs.remove(0).file.data;
    geometry::edit(
        "sch",
        &mut data,
        "object.add_many",
        &json!({"objects":labels}),
    )?;
    schematic_check(&data, report)?;
    verify_existing(&old, &data)?;
    data.as_object_mut()
        .ok_or("文档格式无效")?
        .entry("applications")
        .or_insert(json!([]))
        .as_array_mut()
        .ok_or("应用记录无效")?
        .push(instance(params, report));
    Ok(data)
}
fn audit(s: &DesignSession, idx: usize, p: &Value) -> Result<Value> {
    let d = &s.docs[idx];
    let data = &d.file.data;
    let mut r = compile::compile(s, p, Some(idx))?;
    let checks = check_instance(data, p, &r).and_then(|()| {
        if d.file.kind == "sch" {
            schematic_check(data, &r)?;
            Ok(vec![])
        } else {
            physical::audit(data, &r)
        }
    });
    extend(
        &mut r,
        checks.unwrap_or_else(|e| vec![fail("connectivity", &e)]),
    );
    Ok(r)
}
fn audit_all(s: &DesignSession, idx: usize) -> Result<Value> {
    let data = &s.docs[idx].file.data;
    let mut items = vec![];
    if let Some(raw) = data.get("applications") {
        let entries = raw.as_array().ok_or("应用清单错误")?;
        for a in entries {
            let mut r = audit(s, idx, a).unwrap_or_else(
                |e| json!({"id":a["template"]["id"],"status":"HOLD","checks":[fail("binding",&e)]}),
            );
            r["binding"] = a["binding"].clone();
            if s.docs[idx].file.kind == "pcb" && r["status"] == "READY" {
                match physical::candidate(data, a, &r) {
                    Ok(c) => r["candidate"] = c,
                    Err(e) => r["capture_error"] = json!(e),
                }
            }
            items.push(r);
        }
    }
    let ok = items.iter().all(|i| i["status"] == "READY");
    Ok(
        json!({"items":items,"passed":ok,"board_sha256":parts::digest(data),"status":if items.is_empty(){"NOT_CONFIGURED"}else if ok{"PASS"}else{"HOLD"}}),
    )
}
pub(super) fn request(session: &mut DesignSession, method: &str, params: &Value) -> Result<Value> {
    if method == "application.list" {
        let mut index = parts::applications(session)?;
        if let Some(id) = params.get("part_id") {
            text(params, "part_id")?;
            index["items"]
                .as_array_mut()
                .ok_or("缺少应用列表")?
                .retain(|entry| entry["part_id"] == *id);
        }
        return Ok(index);
    }
    let idx = if method == "application.preview"
        && session.active.is_none()
        && params.get("document_id").is_none()
    {
        None
    } else {
        Some(session.index(params, false)?)
    };
    if let Some(i) = idx {
        let doc = &session.docs[i];
        doc.revision_check(params)?;
        if !matches!(doc.file.kind.as_str(), "sch" | "pcb") || doc.kicad_source.is_some() {
            return Err("应用设计需要原生原理图或 PCB".into());
        }
        match method {
            "application.instances" => {
                return Ok(
                    json!({"items":rows(&doc.file.data,"applications").collect::<Vec<_>>()}),
                );
            }
            "application.audit" => {
                return if params.get("template").is_none() {
                    audit_all(session, i)
                } else {
                    audit(session, i, params)
                };
            }
            "application.capture" => return physical::capture(session, i, params),
            "application.route" => return physical::route(session, i, params),
            _ => {}
        }
    }
    let mut report = compile::compile(session, params, idx)?;
    let mut next = None;
    if let Some(i) = idx {
        let doc = &session.docs[i];
        let kind = doc.file.kind.as_str();
        if method != "application.preview"
            && !(method == "application.layout" && kind == "pcb"
                || method == "application.instantiate" && kind == "sch")
        {
            return Err("操作与当前文档类型不匹配".into());
        }
        if report["status"] == "READY" {
            let plan = doc.writable().and_then(|()| {
                if kind == "sch" {
                    schematic(session, i, params, &report)
                } else {
                    check_instance(&doc.file.data, params, &report)?;
                    physical::layout(&doc.file.data, &report)
                }
            });
            match plan {
                Ok(data) => next = Some(data),
                Err(e) => extend(&mut report, vec![fail("placement", &e)]),
            }
        }
    }
    let target = idx.map(|i| {
        let doc = &session.docs[i];
        json!([doc.id, doc.file.revision, parts::digest(&doc.file.data)])
    });
    let key = parts::digest(&json!([target, report]));
    report["preview_key"] = json!(key);
    report["can_apply"] = json!(next.is_some());
    if method == "application.preview" {
        return Ok(report);
    }
    let doc = &mut session.docs[idx.ok_or("无应用文档")?];
    if params["expected_revision"].as_u64() != Some(doc.file.revision)
        || params["preview_key"] != key
    {
        return Err("应用预览已过期，请核对修订和方案后重试".into());
    }
    doc.replace(next.ok_or_else(|| format!("HOLD · {}", report["checks"]))?)?;
    report["applied"] = json!(true);
    report["document_revision"] = json!(doc.file.revision);
    report["can_apply"] = json!(false);
    Ok(report)
}

pub(super) fn recommended_width(data: &Value, net: &str) -> i64 {
    rows(data, "applications")
        .flat_map(|a| rows(&a["resolved"], "rules"))
        .filter(|r| r["kind"] == "trace_width" && r["nets"][0] == net && r["level"] != "review")
        .filter_map(|r| nm(r["min_mm"].as_f64()?).ok())
        .filter(|w| *w > 0 && *w <= 100_000_000)
        .max()
        .unwrap_or(0)
}
