//! All routing happens on a copy. Merge only a repeatable, complete result.
use super::{
    BTreeSet, DesignSession, Document, Result, Uuid, Value, affected, audit, check_instance,
    compile, engineering, extend, fail, find, geometry, json, nm, optional, pads, parts, rows,
    text, xy,
};
use crate::design::stackup;

fn replay(
    data: &mut Value,
    report: &Value,
    instance: &Value,
    allowed: &BTreeSet<&str>,
) -> Result<()> {
    let meta = &instance["template"]["metadata"];
    let src = meta.get("capture").unwrap_or(&meta["import"]);
    if !src["routes"].is_array() || rows(src, "routes").count() == 0 {
        return Err("模板没有参考走线".into());
    }
    if rows(src, "pours").next().is_some() || rows(src, "omitted_nets").next().is_some() {
        return Err("参考含覆铜或省略的共享网络，无法无损复用，请使用自动试布".into());
    }
    if let Some(inputs) = src.get("inputs")
        && *inputs != report["inputs"]
    {
        return Err("参考走线的工况不匹配".into());
    }
    for fp in rows(report, "placements") {
        let obj = rows(data, "objects")
            .find(|o| o["type"] == "footprint" && o["name"] == fp["ref"])
            .ok_or("封装缺失")?;
        if geometry::bottom(obj)
            || xy(obj)? != xy(fp)?
            || obj["rotation"].as_i64().unwrap_or(0).rem_euclid(360)
                != fp["rotation"].as_i64().unwrap_or(0)
        {
            return Err("请先应用完整参考布局，核对朝向和封装位置".into());
        }
    }
    let point = |v: &Value| {
        compile::coords(
            &serde_json::from_value::<[f64; 2]>(v.clone()).map_err(|_| "无效坐标")?,
            optional(instance, "rotation")?,
            xy(instance)?,
        )
    };
    let size = |v: &Value| {
        nm(v.as_f64()
            .filter(|name| *name > 0.)
            .ok_or("缺少有效铜尺寸")?)
    };
    let net = |o: &Value| -> Result<String> {
        let name = text(&report["net_names"], text(o, "net")?)?;
        if !allowed.contains(name)
            || rows(data, "objects")
                .any(|v| v["net"] == name && matches!(v["type"].as_str(), Some("track" | "via")))
        {
            return Err(format!("参考网络 {name} 有外部端点或已有布线"));
        }
        Ok(name.to_string())
    };
    let layers = stackup::names(data);
    let mut add = vec![];
    for segment in rows(src, "routes") {
        let layer = match segment["layer"].as_i64() {
            Some(1) => "F.Cu",
            Some(16) => "B.Cu",
            _ => return Err("参考内层尚未绑定".into()),
        };
        if !layers.iter().any(|l| l == layer) || segment["curve_deg"].as_f64() != Some(0.) {
            return Err("弧线或目标层不可复用".into());
        }
        let points = segment["points_mm"]
            .as_array()
            .filter(|p| p.len() >= 2)
            .ok_or("缺少参考走线端点")?;
        let name = net(segment)?;
        for pair in points.windows(2) {
            let [x, y] = point(&pair[0])?;
            let [u, v] = point(&pair[1])?;
            add.push(json!({"id":Uuid::now_v7().to_string(),"type":"track","layer":layer,"net":name,"width":size(&segment["width_mm"])?,"x":x,"y":y,"x2":u,"y2":v}));
        }
    }
    for via in rows(src, "vias") {
        if via["extent"] != "1-16" || layers.len() < 2 {
            return Err("仅支持已明确尺寸的通孔".into());
        }
        let [x, y] = point(&via["xy_mm"])?;
        add.push(json!({"id":Uuid::now_v7().to_string(),"type":"via","net":net(via)?,"x":x,"y":y,"layer":"F.Cu","end_layer":"B.Cu","layers":layers,"diameter":size(&via["diameter_mm"])?,"drill":size(&via["drill_mm"])?}));
    }
    let before = data.clone();
    geometry::edit("pcb", data, "object.add_many", &json!({"objects":add}))?;
    engineering::refill(data)?;
    engineering::check_changes(&before, data)
}
fn prepare(trial: &mut Document, p: &Value, a: &Value, r: &Value, mode: &str) -> Result<()> {
    let data = &trial.file.data;
    check_instance(data, a, r)?;
    let mapping = pads(data, r)?;
    let mut problems = Vec::new();
    geometry::board_bounds(
        data["objects"].as_array().ok_or("PCB 缺少对象")?,
        &mut problems,
    );
    if problems.iter().any(|v| {
        mapping
            .values()
            .flatten()
            .any(|o| o["id"] == v["object_id"])
    }) {
        return Err("应用焊盘在板框外，无法试布".into());
    }
    let allowed: BTreeSet<_> = affected(r)
        .into_iter()
        .filter(|n| {
            !rows(data, "objects").any(|o| {
                o["type"] == "pad"
                    && o["net"] == *n
                    && !mapping.values().flatten().any(|v| v["id"] == o["id"])
            })
        })
        .collect();
    if mode == "reference" {
        return replay(&mut trial.file.data, r, a, &allowed);
    }
    if allowed.is_empty() {
        return Err("没有独立的应用网络可供试布".into());
    }
    let grid = p.get("grid_nm").cloned().unwrap_or(json!(100_000));
    let mut orders = Vec::new();
    for priority in [["decoupling", "path_length"], ["path_length", "decoupling"]] {
        let mut nets = vec![];
        for kind in priority {
            for rule in rows(r, "rules").filter(|o| o["kind"] == kind) {
                for pin in rows(rule, "pins").filter_map(Value::as_str) {
                    if let Some(n) = r["terminals"][pin].as_str()
                        && allowed.contains(n)
                        && !nets.contains(&n)
                    {
                        nets.push(n);
                    }
                }
            }
        }
        for &n in &allowed {
            if !nets.contains(&n) {
                nets.push(n);
            }
        }
        if !orders.contains(&nets) {
            orders.push(nets);
        }
    }
    // If a return path blocks a critical pin escape, retry from the original
    // copy with the critical paths first. Never relax width or clearance.
    let mut best = None;
    for nets in orders {
        let mut attempt = trial.preview_copy();
        engineering::request(
            &mut attempt,
            "board.autoroute",
            &json!({"algorithm":"grid","grid_nm":grid,"nets":nets,"power_first":false,"preview":false}),
        )?;
        let physical = audit(&attempt.file.data, r)?;
        let score = physical
            .iter()
            .filter(|c| c["level"] == "required" && c["ok"] != true)
            .count();
        if best.as_ref().is_none_or(|(old, _)| score < *old) {
            best = Some((score, attempt));
        }
        if score == 0 {
            break;
        }
    }
    *trial = best.ok_or("没有可用试布方案")?.1;
    Ok(())
}

pub(in crate::design::application) fn route(
    session: &mut DesignSession,
    idx: usize,
    params: &Value,
) -> Result<Value> {
    let doc = &session.docs[idx];
    doc.writable()?;
    let instance = find(doc, params)?;
    let mode = params.get("mode").map_or(Ok("auto"), |m| {
        m.as_str()
            .filter(|m| matches!(*m, "auto" | "reference"))
            .ok_or("未知试布模式")
    })?;
    let mut trial = doc.preview_copy();
    let mut report = compile::compile(session, instance, Some(idx))?;
    let mut checks = vec![];
    if report["status"] == "READY" {
        if let Err(e) = prepare(&mut trial, params, instance, &report, mode) {
            checks.push(fail("route", &e));
        } else {
            checks.extend(audit(&trial.file.data, &report)?);
            let before = engineering::drc(doc)?;
            let after = engineering::drc(&trial)?;
            for v in rows(&after, "diagnostics")
                .filter(|v| v["severity"] == "error" && v["code"] != "UNROUTED")
            {
                if !rows(&before, "diagnostics").any(|b| b == v) {
                    checks.push(fail(
                        "drc",
                        v["message"].as_str().unwrap_or("新增 DRC 错误"),
                    ));
                }
            }
        }
    }
    let old: BTreeSet<_> = rows(&doc.file.data, "objects")
        .filter_map(|o| o["id"].as_str())
        .collect();
    let mut added = vec![];
    for obj in rows(&trial.file.data, "objects").filter(|o| {
        matches!(o["type"].as_str(), Some("track" | "via"))
            && !old.contains(o["id"].as_str().unwrap_or(""))
    }) {
        let mut item = obj.clone();
        item.as_object_mut().unwrap().remove("id");
        added.push(item);
    }
    if added.is_empty() {
        checks.push(fail("route", "无可添加的铜线"));
    }
    extend(&mut report, checks);
    let key = parts::digest(&json!([
        doc.id,
        doc.file.revision,
        parts::digest(&doc.file.data),
        instance["binding"],
        mode,
        params["grid_nm"],
        added
    ]));
    let vias = added.iter().filter(|v| v["type"] == "via").count();
    report["mode"] = json!(mode);
    report["added"] = json!({"tracks":added.len()-vias,"vias":vias});
    report["preview_key"] = json!(key);
    report["can_apply"] = json!(report["status"] == "READY");
    if params["preview"] == false {
        if params["expected_revision"].as_u64() != Some(doc.file.revision)
            || params["preview_key"] != key
        {
            return Err("布线预览已过期，请重新核对".into());
        }
        if report["can_apply"] != true {
            return Err("试布未通过，原板保持不变".into());
        }
        session.docs[idx].replace(trial.file.data)?;
        report["document_revision"] = json!(session.docs[idx].file.revision);
        report["applied"] = json!(true);
        report["can_apply"] = json!(false);
    }
    Ok(report)
}
