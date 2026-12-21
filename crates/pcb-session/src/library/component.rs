use super::{
    FACETS, FORMATS, Fallible, LibraryResult, diagnostic, geometry, input_path, list, package,
    pick_facet, relative, text, validation,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub(super) fn hash(raw: &str) -> String {
    format!("{:x}", Sha256::digest(raw.as_bytes()))
}
pub(crate) fn empty(id: &str, name: &str) -> Value {
    let mut facets = json!({});
    for f in FACETS {
        facets[f] = json!({"status":"missing"});
    }
    json!({"manifest":{"schema_version":"1.0","id":id,"name":name,"revision":"r1","facets":facets},"resources":{}})
}
pub(super) fn load(file: &Path) -> Fallible<Value> {
    let file = fs::canonicalize(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let root = file.parent().ok_or("manifest has no parent directory")?;
    let manifest: Value = serde_json::from_slice(&fs::read(&file).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut resources = json!({});
    let mut errors = json!({});
    for facet in FACETS {
        let record = &manifest["facets"][facet];
        if let Some(s) = record["source"]["path"].as_str() {
            let rel = relative(s)?;
            match fs::canonicalize(root.join(rel)) {
                Ok(actual) if !actual.starts_with(root) => {
                    return Err(format!("resource outside component directory: {s}"));
                }
                Ok(actual) => match fs::read_to_string(actual) {
                    Ok(raw) => resources[s] = Value::String(raw),
                    Err(e) => errors[s] = json!(e.to_string()),
                },
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => errors[s] = json!(e.to_string()),
            }
        }
    }
    let mut bundle = json!({"manifest":manifest,"resources":resources});
    if errors.as_object().is_some_and(|m| !m.is_empty()) {
        bundle["resource_errors"] = errors;
    }
    Ok(bundle)
}
pub(super) fn contents<'a>(bundle: &'a Value, key: &str) -> Fallible<&'a str> {
    let src = &bundle["manifest"]["facets"][key]["source"];
    let path = text(src, "path")?;
    relative(path)?;
    if let Some(e) = bundle["resource_errors"][path].as_str() {
        return Err(format!("cannot read {path}: {e}"));
    }
    let raw = bundle["resources"][path]
        .as_str()
        .ok_or_else(|| format!("missing {path}"))?;
    if src["sha256"].as_str() != Some(&hash(raw)) {
        return Err(format!("SHA-256 mismatch for {path}"));
    }
    Ok(raw)
}
pub(crate) fn object(bundle: &Value, key: &str) -> Fallible<Value> {
    serde_json::from_str(contents(bundle, key)?).map_err(|e| e.to_string())
}
pub(crate) fn set_resource(
    bundle: &mut Value,
    key: &str,
    path: &str,
    raw: &str,
    meta: Value,
) -> Fallible<()> {
    let index = pick_facet(key)?;
    relative(path)?;
    if !bundle["manifest"]["facets"].is_object() || !bundle["resources"].is_object() {
        return Err("invalid component bundle".into());
    }
    if !meta.is_object() || !(meta["source"].is_object() || meta["source"].is_null()) {
        return Err("facet metadata must be an object".to_string());
    }
    // A shared relative path cannot silently change another facet's bytes.
    if FACETS
        .iter()
        .any(|&f| f != key && bundle["manifest"]["facets"][f]["source"]["path"] == path)
        && bundle["resources"][path] != raw
    {
        return Err(format!("resource is shared by another facet: {path}"));
    }
    let mut meta = meta;
    meta["status"] = json!("ready");
    meta["source"]["path"] = json!(path);
    meta["source"]["sha256"] = json!(hash(raw));
    meta["source"]["format"] = json!(FORMATS[index]);
    if meta["source"]["provenance"].is_null() {
        meta["source"]["provenance"] = json!("Native PCBCraft source document");
    }
    if let Some(e) = bundle["resource_errors"].as_object_mut() {
        e.remove(path);
    }
    bundle["resources"][path] = json!(raw);
    bundle["manifest"]["facets"][key] = meta;
    Ok(())
}
pub(super) fn prune(bundle: &mut Value) {
    let paths: std::collections::BTreeSet<String> = FACETS
        .iter()
        .filter_map(|f| {
            bundle["manifest"]["facets"][f]["source"]["path"]
                .as_str()
                .map(ToOwned::to_owned)
        })
        .collect();
    if let Some(resources) = bundle["resources"].as_object_mut() {
        resources.retain(|k, _| paths.contains(k));
    }
}
fn selected(bundles: &[Value], params: &Value) -> Fallible<Value> {
    let sel = params["component_id"]
        .as_str()
        .or_else(|| params["component"].as_str());
    match sel {
        Some(id) => bundles
            .iter()
            .find(|b| b["manifest"]["id"] == id || b["manifest"]["name"] == id),
        None => bundles.first(),
    }
    .cloned()
    .ok_or_else(|| "component not found".into())
}
fn resolve(
    params: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
    read_source: &super::SourceReader<'_>,
) -> Fallible<Value> {
    if let Some(file) = params["manifest_path"].as_str() {
        return load(Path::new(file));
    }
    if kind.is_empty() {
        return load(&input_path(params, "path")?);
    }
    match kind {
        "intlib" => selected(
            data["bundles"]
                .as_array()
                .ok_or("invalid compiled component table")?,
            params,
        ),
        "libpkg" => selected(&package::resolve(data, path, read_source)?.bundles, params),
        "schlib" | "pcblib"
            if params["asset_id"].is_string() || params["asset_name"].is_string() =>
        {
            geometry::source_bundle(kind, &super::assets::get(kind, data, path, params)?, path)
        }
        "schlib" | "pcblib" => geometry::source_bundle(kind, data, path),
        "sch" | "pcb" if params.get("instance_id").is_some() => {
            let id = text(params, "instance_id")?;
            let instance = list(data, "objects")
                .find(|o| o["id"] == id)
                .ok_or_else(|| format!("unknown component instance {id}"))?;
            let model = text(instance, "model_key")?;
            data["models"]
                .get(model)
                .cloned()
                .ok_or_else(|| format!("instance {id} references missing model {model}"))
        }
        _ => data
            .get("component")
            .cloned()
            .ok_or_else(|| "document does not bind a component model".to_string()),
    }
}
fn update(
    method: &str,
    params: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
) -> Fallible<LibraryResult> {
    if !matches!(kind, "schlib" | "pcblib") {
        return Err("edit component bindings in a source library".into());
    }
    let mut new = data.clone();
    let mut b = if let Some(raw) = data.get("component") {
        raw.clone()
    } else {
        geometry::source_bundle(kind, data, path)?
    };
    if method == "component.bind" && params["manifest_path"].is_string() {
        b = load(&input_path(params, "manifest_path")?)?;
        let report = validation::report(&b);
        if report["diagnostics"].as_array().is_some_and(|a| {
            a.iter().any(|i| {
                i["code"] != "FACET_MISSING"
                    && i["code"] != "DEPENDENCY_UNVERIFIED"
                    && i["code"] != "FACET_NEEDS_REVIEW"
            })
        }) {
            return Err(report.to_string());
        }
        let own = if kind == "schlib" { "symbol" } else { "land" };
        if b["manifest"]["facets"][own]["status"] == "ready" {
            let geo = object(&b, own)?;
            new["objects"] = geometry::objects(own, &geo)?;
            new["asset_name"] = geo[if kind == "schlib" {
                "symbol_id"
            } else {
                "footprint_id"
            }]
            .clone();
        }
    } else {
        if !b["manifest"]["facets"].is_object() || !b["resources"].is_object() {
            return Err(
                "invalid component bundle; import a component manifest to repair it".into(),
            );
        }
        let key = text(params, "facet")?;
        pick_facet(key)?;
        if method == "component.unbind" {
            b["manifest"]["facets"][key] = json!({"status":"missing"});
        } else {
            let file = input_path(params, "path")?;
            let file_name = file
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("invalid resource name")?;
            let raw = fs::read_to_string(&file).map_err(|e| e.to_string())?;
            let mut meta = params
                .get("properties")
                .cloned()
                .unwrap_or_else(|| b["manifest"]["facets"][key].clone());
            if !meta.is_object() {
                return Err("facet properties must be an object".into());
            }
            if (meta["source"].is_null() || meta["source"].is_object())
                && meta["source"]["provenance"].is_null()
            {
                meta["source"]["provenance"] = json!(format!("Imported from {file_name}"));
            }
            // The asset itself is authoritative for the symbol/footprint name.
            if matches!(key, "symbol" | "land") {
                let geometry: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
                let field = if key == "symbol" {
                    "symbol_id"
                } else {
                    "footprint_id"
                };
                meta[field] = json!(text(&geometry, field)?);
            }
            set_resource(&mut b, key, &format!("resources/{file_name}"), &raw, meta)?;
            if matches!((kind, key), ("schlib", "symbol") | ("pcblib", "land")) {
                let geo = object(&b, key)?;
                new["objects"] = geometry::objects(key, &geo)?;
                new["asset_name"] = geo[if key == "symbol" {
                    "symbol_id"
                } else {
                    "footprint_id"
                }]
                .clone();
            }
        }
    }
    prune(&mut b);
    new["component"] = b;
    // A manifest may change the asset name to match the selected symbol/land.
    // Reject collisions with other entries before applying the document transaction.
    super::assets::all(kind, &new, path)?;
    let result = validation::report(&geometry::source_bundle(kind, &new, path)?);
    Ok(LibraryResult::edit(new, result))
}
pub(super) fn handle(
    method: &str,
    params: &Value,
    kind: &str,
    data: &Value,
    path: Option<&Path>,
    read_source: &super::SourceReader<'_>,
) -> Fallible<LibraryResult> {
    if matches!(method, "component.bind" | "component.unbind") {
        return update(method, params, kind, data, path);
    }
    if !matches!(
        method,
        "component.get" | "component.sample" | "component.validate"
    ) {
        return Err(format!("unknown component request {method}"));
    }
    let b = match resolve(params, kind, data, path, read_source) {
        Ok(bundle) => bundle,
        Err(message) if params["manifest_path"].is_string() || kind.is_empty() => {
            let field = if params["manifest_path"].is_string() {
                "manifest_path"
            } else {
                "path"
            };
            let error = diagnostic(
                "INPUT_UNREADABLE",
                params[field].as_str().unwrap_or("/"),
                message,
                "error",
            );
            return Ok(LibraryResult::read(
                json!({"ok":false,"complete":false,"ready_count":0,"total":5,"diagnostics":[error],"error":error}),
            ));
        }
        Err(e) => return Err(e),
    };
    let mut result = validation::report(&b);
    if method == "component.validate" {
        return Ok(LibraryResult::read(result));
    }
    let m = &b["manifest"];
    for f in ["id", "name", "revision", "facets", "schema_version"] {
        result[f] = m[f].clone();
    }
    if let Some(key) = params["facet"].as_str() {
        pick_facet(key)?;
        let facet_errors: Vec<_> = list(&result, "diagnostics")
            .filter(|d| d["facet"] == key || d.get("facet").is_none())
            .cloned()
            .collect();
        result["properties"] = m["facets"][key].clone();
        result["facet"] = json!(key);
        if !facet_errors.is_empty() {
            result["ok"] = json!(false);
            result["error"] = facet_errors[0].clone();
            return Ok(LibraryResult::read(result));
        }
        match key {
            "symbol" | "land" => result["geometry"] = object(&b, key)?,
            "body" => {
                result["geometry"] = json!({"contact_anchors":m["facets"][key]["contact_anchors"],"translation_xyz":m["facets"][key]["translation_xyz"],"rotation_xyz":m["facets"][key]["rotation_xyz"]});
                result["step"] = json!(contents(&b, key)?);
            }
            _ => {
                let tbl = validation::Table::new(contents(&b, key)?, &m["facets"][key])?;
                if method == "component.sample" || params["at"].is_number() {
                    let at = params["at"]
                        .as_f64()
                        .ok_or("sample needs a numeric coordinate")?;
                    match tbl.sample(&m["facets"][key], at) {
                        Ok(sample) => result["sample"] = sample,
                        Err(reason) => {
                            result["ok"] = json!(false);
                            result["error"] = diagnostic("OUT_OF_RANGE", "/at", reason, "error");
                            return Ok(LibraryResult::read(result));
                        }
                    }
                } else {
                    result["rows"] = tbl.json_rows();
                }
            }
        }
    } else if method == "component.sample" {
        return Err("sample requires a time or freq facet".to_string());
    }
    if method == "component.sample" && !matches!(params["facet"].as_str(), Some("time" | "freq")) {
        return Err("sample requires time or freq".into());
    }
    result["ok"] = if params.get("facet").is_none() {
        result["complete"].clone()
    } else {
        json!(true)
    };
    Ok(LibraryResult::read(result))
}
