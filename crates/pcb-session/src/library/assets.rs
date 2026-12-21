//! The selected asset uses the ordinary editable document canvas. Other assets
//! retain their local geometry and models in the same versioned source file.
use super::{Fallible, LibraryResult, component, geometry, list, text};
use serde_json::{Value, json};
use std::{collections::BTreeSet, path::Path};
use uuid::Uuid;

const LOCAL_FIELDS: [&str; 4] = ["asset_id", "asset_name", "objects", "component"];

fn payload(kind: &str, record: &Value, path: Option<&Path>) -> Fallible<Value> {
    if !record["objects"].is_array() {
        return Err("library asset has no geometry table".into());
    }
    let mut out = json!({});
    for k in LOCAL_FIELDS {
        if let Some(v) = record.get(k) {
            out[k] = v.clone();
        }
    }
    let name = geometry::identity(kind, record, path);
    out["asset_name"] = json!(name);
    if out["asset_id"].as_str().is_none_or(str::is_empty) {
        out["asset_id"] = json!(
            Uuid::new_v5(&Uuid::NAMESPACE_OID, format!("{kind}:{name}").as_bytes()).to_string()
        );
    }
    if out.get("component").is_some_and(|bundle| {
        !bundle["manifest"]["facets"].is_object() || !bundle["resources"].is_object()
    }) {
        return Err(format!("invalid model bundle for {name}"));
    }
    Ok(out)
}

pub(super) fn all(kind: &str, data: &Value, path: Option<&Path>) -> Fallible<Vec<Value>> {
    let mut records = vec![];
    let editing_blank = list(data, "objects").next().is_none()
        && data.get("asset_name").is_none()
        && data.get("component").is_none();
    if !editing_blank {
        records.push(payload(kind, data, path)?);
    }
    if let Some(archived) = data.get("other_assets") {
        for entry in archived.as_array().ok_or("invalid library asset list")? {
            text(entry, "asset_name")?;
            records.push(payload(kind, entry, None)?);
        }
    }
    let mut names = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for record in &records {
        if !names.insert(text(record, "asset_name")?) || !ids.insert(text(record, "asset_id")?) {
            return Err("source library contains a duplicate asset ID or name".into());
        }
    }
    Ok(records)
}
fn index(records: &[Value], kind: &str) -> Value {
    let ty = if kind == "schlib" { "pin" } else { "pad" };
    json!({"active_id":records.first().map(|r|&r["asset_id"]),"assets":records.iter().enumerate().map(|(i,r)|json!({
        "id":r["asset_id"],"name":r["asset_name"],"current":i==0,"object_count":list(r,"objects").count(),"port_count":list(r,"objects").filter(|o|o["type"]==ty).count()
    })).collect::<Vec<_>>()})
}
fn unique(records: &[Value], name: &str, except: Option<usize>) -> Fallible<()> {
    if records
        .iter()
        .enumerate()
        .any(|(i, r)| Some(i) != except && r["asset_name"] == name)
    {
        return Err(format!("library already contains {name}"));
    }
    Ok(())
}
fn selected(p: &Value, records: &[Value]) -> Fallible<usize> {
    let id = p["asset_id"].as_str();
    let name = p["asset_name"].as_str().or_else(|| p["name"].as_str());
    if id.is_none() && name.is_none() {
        return if records.is_empty() {
            Err("source library is empty".into())
        } else {
            Ok(0)
        };
    }
    records
        .iter()
        .position(|r| {
            id.map_or_else(
                || r["asset_name"].as_str() == name,
                |id| r["asset_id"] == id,
            )
        })
        .ok_or_else(|| "selected asset does not exist".into())
}
pub(super) fn get(kind: &str, data: &Value, path: Option<&Path>, p: &Value) -> Fallible<Value> {
    let assets = all(kind, data, path)?;
    Ok(assets[selected(p, &assets)?].clone())
}
fn rename(record: &mut Value, name: &str, kind: &str) -> Fallible<()> {
    let old = text(record, "asset_name")?.to_string();
    let (facet, field) = if kind == "schlib" {
        ("symbol", "symbol_id")
    } else {
        ("land", "footprint_id")
    };
    if let Some(b) = record.get_mut("component") {
        if b["manifest"]["facets"][facet]["status"] == "ready" {
            let mut geo = component::object(b, facet)?;
            geo[field] = json!(name);
            let mut meta = b["manifest"]["facets"][facet].clone();
            meta[field] = json!(name);
            let path = text(&meta["source"], "path")?.to_owned();
            component::set_resource(
                b,
                facet,
                &path,
                &serde_json::to_string_pretty(&geo).map_err(|e| e.to_string())?,
                meta,
            )?;
        }
        if facet == "land" && b["manifest"]["facets"]["body"]["footprint_id"] == old {
            b["manifest"]["facets"]["body"]["footprint_id"] = json!(name);
        }
        if facet == "symbol" && b["manifest"]["name"] == old {
            b["manifest"]["name"] = json!(name);
        }
    }
    for obj in record["objects"]
        .as_array_mut()
        .ok_or("missing geometry table")?
    {
        if matches!(obj["type"].as_str(), Some("body" | "outline")) && obj["name"] == old {
            obj["name"] = json!(name);
        }
    }
    record["asset_name"] = json!(name);
    Ok(())
}
pub(super) fn handle(
    method: &str,
    p: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
) -> Fallible<LibraryResult> {
    let mut records = all(kind, data, path)?;
    match method {
        "library.assets" | "library.asset_list" | "library.assets/list" => {
            return Ok(LibraryResult::read(index(&records, kind)));
        }
        "library.asset_add" => {
            let name = text(p, "name")?.trim();
            unique(&records, name, None)?;
            records.insert(
                0,
                json!({"asset_name":name,"asset_id":Uuid::now_v7().to_string(),"objects":[]}),
            );
        }
        "library.asset_select" => {
            let pos = selected(p, &records)?;
            if pos == 0 {
                return Ok(LibraryResult::read(index(&records, kind)));
            }
            let r = records.remove(pos);
            records.insert(0, r);
        }
        "library.asset_rename" => {
            let pos = selected(p, &records)?;
            let name = text(p, "new_name")?.trim();
            unique(&records, name, Some(pos))?;
            rename(&mut records[pos], name, kind)?;
        }
        "library.asset_remove" => {
            let pos = selected(p, &records)?;
            records.remove(pos);
        }
        _ => return Err(format!("unsupported asset command {method}")),
    }
    let result = index(&records, kind);
    let mut updated = data.clone();
    let root = updated.as_object_mut().ok_or("invalid source document")?;
    for field in LOCAL_FIELDS {
        root.remove(field);
    }
    root.remove("asset_empty");
    if records.is_empty() {
        root.insert("objects".into(), json!([]));
        root.insert("asset_empty".into(), json!(true));
    } else {
        for (k, v) in records
            .remove(0)
            .as_object()
            .ok_or("invalid library asset")?
        {
            root.insert(k.clone(), v.clone());
        }
    }
    root.insert("other_assets".into(), json!(records));
    Ok(LibraryResult::edit(updated, result))
}
