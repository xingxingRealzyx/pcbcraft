//! Whole-board rule and geometry preflight on a private working copy.
//! A rule draft, width edits and bend compensation are one undoable change.
use super::super::{connectivity, drc, geometry, items, quality, traces, validate_rules};
use super::{
    Document, Point, Result, Value, dim, end, json, layer, positive, routing, rows, text, width, xy,
};
use std::collections::{BTreeMap, BTreeSet};

use crate::design::stackup;
fn face<'a>(data: &Value, raw: &'a str) -> Result<&'a str> {
    stackup::index(raw, &stackup::names(data))
        .map(|_| geometry::layer_name(raw))
        .ok_or_else(|| "请选择板上有效铜层".into())
}

fn bends(p: &Value, board: &Value, net: &str) -> Result<BTreeMap<(String, Point), Point>> {
    let mut moves = BTreeMap::new();
    let Some(raw) = p.get("moves") else {
        return Ok(moves);
    };
    for m in raw
        .as_array()
        .filter(|v| v.len() <= 128)
        .ok_or("moves 须为不超过 128 个折点的数组")?
    {
        let l = face(board, text(m, "layer")?)?;
        if let Some(layer) = p.get("layer")
            && l != face(board, layer.as_str().unwrap_or(""))?
        {
            return Err("折点不在选定的图层上".into());
        }
        let coord = |k: &str| dim(m, k, i64::MAX);
        let from = [coord("x")?, coord("y")?];
        let to = [coord("new_x")?, coord("new_y")?];
        if from == to || moves.insert((l.to_owned(), from), to).is_some() {
            return Err("折点重复或位移为零".into());
        }
        let mut count = 0;
        for obj in rows(board).filter(|o| o["net"] == net && routing::on_layer(o, l)) {
            if matches!(obj["type"].as_str(), Some("pad" | "via")) && geometry::covers(obj, from) {
                return Err("折点连接了固定焊盘或过孔".into());
            }
            if obj["type"] != "track" {
                continue;
            }
            if from == xy(obj) || from == end(obj) {
                if !quality::editable(obj) {
                    return Err("不能移动锁定或曲线端点".into());
                }
                count += 1;
            } else if geometry::covers(obj, from) {
                return Err("折点连到另一段铜线上，请先检查分支".into());
            }
        }
        if count != 2 {
            return Err("每个待移动折点必须连接两段同层走线".into());
        }
    }
    Ok(moves)
}

fn edit(data: &mut Value, net: &str, p: &Value) -> Result<(Vec<String>, Vec<String>)> {
    let mut selected = BTreeSet::new();
    if let Some(raw) = p.get("object_ids") {
        for id in raw
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or("必须选择走线")?
        {
            if !selected.insert(id.as_str().ok_or("走线 ID 必须是字符串")?) {
                return Err("走线 ID 重复".into());
            }
        }
    }
    let restrict = !selected.is_empty();
    let target = p
        .get("width_nm")
        .map(|_| positive(p, "width_nm", 0))
        .transpose()?;
    let widen = p
        .get("widen_only")
        .map_or(Some(true), Value::as_bool)
        .ok_or("widen_only 必须为布尔值")?;
    let filter = p
        .get("layer")
        .map(|_| face(data, text(p, "layer")?))
        .transpose()?;
    let moves = bends(p, data, net)?;
    let mut changed = vec![];
    let mut skipped = vec![];
    for o in items(data)?
        .iter_mut()
        .filter(|o| o["type"] == "track" && o["net"] == net && filter.is_none_or(|l| l == layer(o)))
    {
        let id = text(o, "id")?.to_owned();
        let chosen = !restrict || selected.remove(id.as_str());
        let mut modified = false;
        if chosen
            && let Some(v) = target
            && quality::editable(o)
            && v != width(o)
            && (!widen || v > width(o))
        {
            o["width"] = json!(v);
            modified = true;
        }
        if !moves.is_empty() {
            let l = layer(o).to_owned();
            for (point, x, y) in [(xy(o), "x", "y"), (end(o), "x2", "y2")] {
                if let Some([new_x, new_y]) = moves.get(&(l.clone(), point)) {
                    o[x] = json!(new_x);
                    o[y] = json!(new_y);
                    modified = true;
                }
            }
            if modified && xy(o) == end(o) {
                return Err("折点移动将产生零长度走线".into());
            }
        }
        if modified {
            changed.push(id);
        } else if chosen && target.is_some() {
            skipped.push(id);
        }
    }
    if !selected.is_empty() {
        return Err("所选走线已失效，或与选定网络、图层不符".into());
    }
    Ok((changed, skipped))
}

pub(in crate::design::engineering) fn run(d: &mut Document, p: &Value) -> Result<Value> {
    let preview = p["preview"]
        .as_bool()
        .ok_or("请显式传入 preview 预览或应用")?;
    if !preview {
        d.writable()?;
        if p.get("expected_revision").is_none() {
            return Err("应用试算需要预览时的修订号".into());
        }
    }
    if d.kicad_source.is_some() {
        return Err("线宽批量试算仅用于原生 PCB 文档".into());
    }
    let net = text(p, "net")?;
    traces::safe_coords(&d.file.data)?;
    let before = super::review(d, net)?;
    let mut candidate = d.preview_copy();
    if let Some(draft) = p.get("rules") {
        validate_rules(draft, &stackup::names(&d.file.data))?;
        candidate.file.data["rules"] = draft.clone();
    }
    let (changed, skipped) = edit(&mut candidate.file.data, net, p)?;
    let (prepared, source) = d.prepare_change(candidate.file.data)?;
    candidate.file.data = prepared;
    let mut check = drc(&candidate)?;
    let after = super::review(&candidate, net)?;
    if let Err(message) = connectivity::preserves_connections(&d.file.data, &candidate.file.data) {
        check["valid"] = json!(false);
        check["diagnostics"]
            .as_array_mut()
            .unwrap()
            .push(json!({"code":"WIDTH_DISCONNECT","severity":"error","message":message}));
    }
    let commit = !preview && check["valid"] == true && candidate.file.data != d.file.data;
    if commit {
        d.publish_change(candidate.file.data, source)?;
    }
    Ok(
        json!({"document_id":d.id,"revision":d.file.revision,"committed":commit,"valid":check["valid"],
        "net":net,"unconnected_count":check["unconnected_count"],"diagnostics":check["diagnostics"],"before":before,"after":after,
        "changed_ids":changed,"skipped_ids":skipped}),
    )
}
