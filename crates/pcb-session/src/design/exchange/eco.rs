//! Preview and atomically apply schematic changes to an existing board.
use super::{DesignSession, board_data, geometry, rows, text};
use crate::design::paste;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) fn source(doc: &super::super::Document) -> String {
    doc.file.data["design_id"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| doc.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
        .unwrap_or_else(|| doc.id.clone())
}
fn movable(v: &Value) -> Result<(), String> {
    if v["locked"] == true {
        return Err(format!("{} 已锁定", v["name"]));
    }
    Ok(())
}
fn project_pad(pad: &mut Value, from: &Value, into: &Value) -> Result<(), String> {
    geometry::project_child(pad, from, into)?;
    pad["parent"] = into["id"].clone();
    Ok(())
}
fn merge_model(
    existing: &Value,
    desired: &Value,
    board: &Value,
    new: &Value,
    delta: &mut Vec<Value>,
) -> Result<Vec<Value>, String> {
    let mut fp = existing.clone();
    for k in ["name", "value", "library", "model_key", "w", "h"] {
        fp[k] = desired[k].clone();
    }
    // A missing schematic flag leaves the board-local choice intact.
    // Explicit false also matters when restoring the base assembly variant.
    if let Some(state) = desired.get("dnp") {
        fp["dnp"] = state.clone();
    }
    let dnp = fp["dnp"] == true;
    let population_changed = (existing["dnp"] == true) != dnp;
    if existing["model_key"] != desired["model_key"] {
        paste::project(desired, &mut fp)?;
    }
    let old_children: Vec<_> = rows(board, "objects")
        .filter(|o| o["parent"] == fp["id"])
        .collect();
    let mut result = vec![fp.clone()];
    for wanted in rows(new, "objects").filter(|o| o["parent"] == desired["id"]) {
        let prior = old_children.iter().copied().find(|p| {
            if p["land_id"].is_string() {
                p["land_id"] == wanted["land_id"]
            } else {
                p["number"] == wanted["number"]
            }
        });
        let mut pad =
            if let Some(p) = prior.filter(|_| existing["model_key"] == desired["model_key"]) {
                p.clone()
            } else {
                let mut p = wanted.clone();
                project_pad(&mut p, desired, &fp)?;
                if let Some(o) = prior {
                    p["id"] = o["id"].clone();
                }
                p
            };
        // Reused pads must gain and lose NC intent with the source pin.
        if wanted["intentional_nc"] == true {
            pad["intentional_nc"] = json!(true);
        } else if let Some(fields) = pad.as_object_mut() {
            fields.remove("intentional_nc");
        }
        pad["net"] = wanted["net"].clone();
        pad["name"] = wanted["name"].clone();
        result.push(pad);
    }
    let mut change = fp != *existing || old_children.len() + 1 != result.len();
    for old in old_children {
        if !result.iter().any(|r| r == old) {
            movable(old)?;
            change = true;
        }
    }
    if change {
        movable(existing)?;
        let mut update = json!({"action":"update","reference":fp["name"]});
        if population_changed {
            update["dnp"] = json!(dnp);
        }
        delta.push(update);
    }
    Ok(result)
}

fn copper_nets(board: &Value, objects: &mut [Value], warnings: &mut Vec<String>) {
    let after: BTreeMap<_, _> = objects
        .iter()
        .filter(|v| v["type"] == "pad")
        .filter_map(|v| {
            Some((
                v["id"].as_str()?.to_owned(),
                v["net"].as_str().unwrap_or("").to_owned(),
            ))
        })
        .collect();
    let mut changes: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for pad in rows(board, "objects").filter(|v| v["type"] == "pad") {
        if let Some(old) = pad["net"].as_str().filter(|s| !s.is_empty()) {
            let new = pad["id"]
                .as_str()
                .and_then(|k| after.get(k))
                .map_or("", String::as_str);
            changes.entry(old).or_default().insert(new);
        }
    }
    let mut ambiguous = BTreeSet::new();
    for o in objects
        .iter_mut()
        .filter(|o| matches!(o["type"].as_str(), Some("track" | "via" | "zone")))
    {
        let name = o["net"].as_str().unwrap_or("");
        let Some(new) = changes.get(name) else {
            continue;
        };
        if new.len() == 1 && !new.contains("") && o["locked"] != true {
            o["net"] = json!(new.first());
        } else if !new.contains(name) || new.len() > 1 {
            ambiguous.insert(name.to_owned());
        }
    }
    for name in ambiguous {
        warnings.push(format!("请复核 {name} 的铜连接及走线"));
    }
}
// A source instance can own at most one footprint. Removing all linked
// children and rebuilding only the first match would silently drop duplicates.
fn instances(board: &Value, require_bound: bool) -> Result<BTreeMap<&str, &Value>, String> {
    let mut found = BTreeMap::new();
    for fp in rows(board, "objects").filter(|o| o["type"] == "footprint") {
        if !require_bound && fp.get("source_instance").is_none() {
            continue; // A manually placed, independent board footprint.
        }
        let id = text(fp, "source_instance")
            .map_err(|_| format!("{} 缺少原理图实例标识", fp["name"]))?;
        if found.insert(id, fp).is_some() {
            return Err(format!("多个封装指向同一原理图实例 {id}，请检查重复封装"));
        }
    }
    Ok(found)
}

// Explicit relinking and migration of legacy boards require a full match.
// Once linked, ECO can intentionally rename, replace or remove instances.
pub(in crate::design) fn verify_links(sheet: &Value, board: &Value) -> Result<usize, String> {
    let footprints = instances(board, true)?;
    let components: BTreeMap<_, _> = rows(sheet, "objects")
        .filter(|o| o["type"] == "component")
        .filter_map(|c| Some((c["id"].as_str()?, c)))
        .collect();
    for (id, fp) in &footprints {
        let valid = components.get(id).is_some_and(|c| {
            text(fp, "model_key").is_ok()
                && text(fp, "name").is_ok()
                && c["model_key"] == fp["model_key"]
                && c["name"] == fp["name"]
        });
        if !valid {
            return Err(format!(
                "{} 无法核对原实例、位号和模型，关联已取消",
                fp["name"]
            ));
        }
    }
    Ok(footprints.len())
}
fn changes(board: &Value, new: &Value) -> Result<(Value, Vec<Value>, Vec<String>), String> {
    let old = instances(board, false)?;
    let child_ids: BTreeSet<_> = old.values().filter_map(|o| o["id"].as_str()).collect();
    let mut objects: Vec<_> = rows(board, "objects")
        .filter(|o| {
            !o["id"].as_str().is_some_and(|s| child_ids.contains(s))
                && !o["parent"].as_str().is_some_and(|s| child_ids.contains(s))
        })
        .cloned()
        .collect();
    let mut delta = vec![];
    let mut warnings = vec![];
    let mut right = rows(board, "objects")
        .filter_map(|o| o["x"].as_i64())
        .max()
        .unwrap_or(0);
    let desired: Vec<_> = rows(new, "objects")
        .filter(|o| o["type"] == "footprint")
        .collect();
    for &fp in &desired {
        if let Some(existing) = old.get(text(fp, "source_instance")?) {
            objects.extend(merge_model(existing, fp, board, new, &mut delta)?);
        } else {
            right = right.checked_add(15_000_000).ok_or("PCB 坐标越界")?;
            let mut added = fp.clone();
            added["x"] = json!(right);
            objects.push(added.clone());
            for p in rows(new, "objects").filter(|p| p["parent"] == fp["id"]) {
                let mut pad = p.clone();
                project_pad(&mut pad, fp, &added)?;
                objects.push(pad);
            }
            let mut add = json!({"action":"add","reference":fp["name"]});
            if fp["dnp"] == true {
                add["dnp"] = json!(true);
            }
            delta.push(add);
        }
    }
    for fp in old.values().filter(|o| {
        !desired
            .iter()
            .any(|v| v["source_instance"] == o["source_instance"])
    }) {
        movable(fp)?;
        for pad in rows(board, "objects").filter(|o| o["parent"] == fp["id"]) {
            movable(pad)?;
        }
        delta.push(json!({"action":"remove","reference":fp["name"]}));
    }
    copper_nets(board, &mut objects, &mut warnings);
    // Preserve ordering and IDs of surviving objects so a no-change ECO is a true no-op.
    let order: BTreeMap<_, _> = rows(board, "objects")
        .enumerate()
        .map(|(i, o)| (o["id"].as_str().unwrap_or(""), i))
        .collect();
    objects.sort_by_key(|o| {
        order
            .get(o["id"].as_str().unwrap_or(""))
            .copied()
            .unwrap_or(usize::MAX)
    });
    let mut merged = board.clone();
    merged["objects"] = json!(objects);
    merged["nets"] = new["nets"].clone();
    let mut applications = new.get("applications").cloned().unwrap_or(json!([]));
    for a in applications.as_array_mut().ok_or("应用记录异常")? {
        if let Some(old) = board["applications"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|old| old["binding"].is_string() && old["binding"] == a["binding"])
        {
            for k in ["x", "y", "rotation"] {
                if let Some(v) = old.get(k) {
                    a[k] = v.clone();
                }
            }
        }
    }
    if board.get("applications").cloned().unwrap_or(json!([])) != applications {
        delta.push(
            json!({"action":"applications","count":applications.as_array().map_or(0,Vec::len)}),
        );
        merged["applications"] = applications;
    }
    if let Some(models) = new["models"].as_object() {
        if merged["models"].is_null() {
            merged["models"] = json!({});
        }
        merged["models"]
            .as_object_mut()
            .ok_or("文档器件资源损坏")?
            .extend(models.clone());
    }
    Ok((merged, delta, warnings))
}
pub(super) fn update(
    s: &mut DesignSession,
    idx: usize,
    m: &str,
    p: &Value,
) -> Result<Value, String> {
    let target = text(p, "board_id")?;
    let other = s.index(&json!({"document_id":target}), false)?;
    let board = &s.docs[other];
    if board.file.kind != "pcb" || board.read_only || board.kicad_source.is_some() {
        return Err("需要可编辑的目标 PCB".into());
    }
    let sheet = &s.docs[idx];
    let key = source(sheet);
    let applying = m == "sheet.apply_eco";
    if applying && p["expected_revision"].as_u64() != Some(sheet.file.revision) {
        return Err("应用变更前请核对原理图修订".into());
    }
    if (applying || p.get("board_revision").is_some())
        && p["board_revision"].as_u64() != Some(board.file.revision)
    {
        return Err("目标 PCB 已更改，请重新预览".into());
    }
    if board.file.data["detached"] == true
        || (board.file.data["source_sheet"] != key
            && (sheet.file.data["detached"] == true
                || !board.file.data["source_sheet"].is_null()
                || verify_links(&sheet.file.data, &board.file.data)? == 0))
    {
        return Err("目标 PCB 与此原理图没有关联".into());
    }
    let new = if rows(&sheet.file.data, "objects").any(|o| o["type"] == "component") {
        board_data(&sheet.file.data)?
    } else {
        json!({"objects":[],"nets":[],"models":{}})
    };
    let (mut merged, delta, warnings) = changes(&board.file.data, &new)?;
    if m == "sheet.eco" {
        return Ok(
            json!({"board_id":target,"board_revision":board.file.revision,"sheet_revision":sheet.file.revision,"changes":delta,"warnings":warnings}),
        );
    }
    merged["source_sheet"] = json!(key);
    s.docs[other].replace(merged)?;
    s.active = Some(target.to_owned());
    Ok(s.workspace())
}
