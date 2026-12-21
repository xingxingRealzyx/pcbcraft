use super::{
    Fallible, LibraryResult, component, diagnostic, geometry, input_path, list, relative, text,
    validation,
};
use crate::design::{read_design, write_design, write_new_document};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

struct Source {
    name: String,
    bundle: Value,
    ports: Vec<Value>,
}
pub(super) struct Resolved {
    pub index: Value,
    pub bundles: Vec<Value>,
    files: Vec<Value>,
}

fn source_path(value: &Value) -> Fallible<&str> {
    value.as_str().map_or_else(|| text(value, "path"), Ok)
}
fn from_project(source: &str, path: Option<&Path>) -> PathBuf {
    path.and_then(Path::parent)
        .unwrap_or(Path::new("."))
        .join(source)
}
fn local_ref(path: &Path, project: Option<&Path>) -> String {
    project
        .and_then(Path::parent)
        .and_then(|p| p.canonicalize().ok())
        .and_then(|parent| path.strip_prefix(parent).ok())
        .unwrap_or(path)
        .to_string_lossy()
        .into_owned()
}
struct SourceFile {
    kind: String,
    name: String,
    assets: Vec<Source>,
    stored: Value,
}
fn load_source(path: &Path, read_source: &super::SourceReader<'_>) -> Fallible<SourceFile> {
    let f = read_source(path)?;
    let (facet, group) = match f.kind.as_str() {
        "schlib" => ("symbol", "pins"),
        "pcblib" => ("land", "pads"),
        _ => {
            return Err(format!(
                "{} is not a symbol or footprint library",
                path.display()
            ));
        }
    };
    let mut assets = vec![];
    for asset in super::assets::all(&f.kind, &f.data, Some(path))? {
        let name = text(&asset, "asset_name")?.to_owned();
        let bundle = geometry::source_bundle(&f.kind, &asset, Some(path))?;
        let mut ports = vec![];
        if bundle["manifest"]["facets"][facet]["status"] == "ready" {
            let model = component::object(&bundle, facet)?;
            for p in list(&model, group) {
                ports.push(json!({"number":p["id"],"name":p.get("name").unwrap_or(&p["id"])}));
            }
        }
        assets.push(Source {
            name,
            bundle,
            ports,
        });
    }
    let base = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("invalid source file name")?;
    let stored = json!({"file_name":base,"document":f});
    Ok(SourceFile {
        kind: f.kind,
        name: f.name,
        assets,
        stored,
    })
}
fn overlay(dest: &mut Value, src: &Value, facet: &str) -> Fallible<()> {
    let f = &src["manifest"]["facets"][facet];
    // Preserve the original hash, even if a source has been corrupted. Validation
    // must diagnose that conflict instead of silently signing the changed bytes.
    dest["manifest"]["facets"][facet] = f.clone();
    if let Some(path) = f["source"]["path"].as_str() {
        relative(path)?;
        if let Some(raw) = src["resources"].get(path) {
            if dest["resources"].get(path).is_some_and(|old| old != raw) {
                let qualified = format!(
                    "resources/{facet}/{}",
                    relative(path)?
                        .file_name()
                        .and_then(|s| s.to_str())
                        .ok_or("invalid resource name")?
                );
                if dest["resources"]
                    .get(&qualified)
                    .is_some_and(|old| old != raw)
                {
                    return Err(format!("resource name collision: {qualified}"));
                }
                dest["manifest"]["facets"][facet]["source"]["path"] = json!(qualified);
                dest["resources"][qualified] = raw.clone();
            } else {
                dest["resources"][path] = raw.clone();
            }
        } else if let Some(r) = dest["resources"].as_object_mut() {
            r.remove(path);
        }
    }
    Ok(())
}
struct SourceTable {
    sources: Vec<Value>,
    files: Vec<Value>,
    symbols: BTreeMap<String, Source>,
    footprints: BTreeMap<String, Source>,
}
fn load_sources(
    data: &Value,
    path: Option<&Path>,
    errors: &mut Vec<Value>,
    read_source: &super::SourceReader<'_>,
) -> Fallible<SourceTable> {
    let mut files = vec![];
    let mut sources = vec![];
    let mut symbols = BTreeMap::new();
    let mut footprints = BTreeMap::new();
    let mut names = BTreeSet::new();
    for (i, row) in list(data, "sources").enumerate() {
        let key = format!("/sources/{i}");
        let src = match source_path(row) {
            Ok(s) => s,
            Err(e) => {
                errors.push(diagnostic("SOURCE_PATH", &key, e, "error"));
                continue;
            }
        };
        let result = load_source(&from_project(src, path), read_source);
        match result {
            Err(e) => {
                sources.push(json!({"path":src,"name":Path::new(src).file_name().and_then(|s|s.to_str()).unwrap_or(src),"kind":row["kind"]}));
                errors.push(diagnostic("SOURCE_UNAVAILABLE", &key, e, "error"));
            }
            Ok(file) => {
                let table = if file.kind == "schlib" {
                    &mut symbols
                } else {
                    &mut footprints
                };
                sources.push(json!({"path":src,"name":file.name,"kind":file.kind,"revision":file.stored["document"]["revision"],"asset_count":file.assets.len()}));
                for asset in file.assets {
                    if table.contains_key(&asset.name) {
                        errors.push(diagnostic(
                            "DUPLICATE_ASSET",
                            &key,
                            format!("duplicate {} asset {}", file.kind, asset.name),
                            "error",
                        ));
                    } else {
                        table.insert(asset.name.clone(), asset);
                    }
                }
                if !names.insert(text(&file.stored, "file_name")?.to_lowercase()) {
                    errors.push(diagnostic(
                        "DUPLICATE_FILENAME",
                        &key,
                        "source file names must be unique when extracted",
                        "error",
                    ));
                }
                files.push(file.stored);
            }
        }
    }
    for (table, field) in [(&symbols, "symbols"), (&footprints, "footprints")] {
        if table.is_empty() {
            errors.push(diagnostic(
                "NO_SOURCES",
                &format!("/{field}"),
                format!("add a source for {field}"),
                "error",
            ));
        }
    }
    Ok(SourceTable {
        sources,
        files,
        symbols,
        footprints,
    })
}
fn component_report(bundle: &Value, errors: &mut Vec<Value>) -> Value {
    let report = validation::report(bundle);
    for mut e in list(&report, "diagnostics").cloned() {
        if matches!(
            e["code"].as_str(),
            Some("FACET_MISSING" | "FACET_NEEDS_REVIEW")
        ) && matches!(e["facet"].as_str(), Some("time" | "freq" | "body"))
        {
            e["severity"] = json!("warning");
        }
        e["component"] = bundle["manifest"]["id"].clone();
        errors.push(e);
    }
    report
}

pub(super) fn inspect_compiled(data: &Value) -> Fallible<Value> {
    if data["format"] != "pcbcraft.integrated-library/1" {
        return Err("unsupported integrated library version".into());
    }
    let mut index = data["index"].clone();
    if !index.is_object() {
        return Err("missing integrated library index".into());
    }
    let mut diagnostics = vec![];
    let mut summaries = vec![];
    for bundle in list(data, "bundles") {
        let report = component_report(bundle, &mut diagnostics);
        summaries.push(json!({"id":report["id"],"name":report["name"],"revision":report["revision"],"ready_count":report["ready_count"],"complete":report["complete"]}));
    }
    if summaries.is_empty() {
        diagnostics.push(diagnostic(
            "NO_COMPONENTS",
            "/bundles",
            "compiled component table is empty",
            "error",
        ));
    }
    index["components"] = json!(summaries);
    index["can_compile"] = json!(!diagnostics.iter().any(|d| d["severity"] == "error"));
    index["diagnostics"] = json!(diagnostics);
    Ok(index)
}
pub(super) fn resolve(
    data: &Value,
    path: Option<&Path>,
    read_source: &super::SourceReader<'_>,
) -> Fallible<Resolved> {
    let mut errors = vec![];
    let SourceTable {
        sources,
        files,
        symbols,
        footprints,
    } = load_sources(data, path, &mut errors, read_source)?;
    let mappings = data.get("mappings").cloned().unwrap_or_else(|| json!([]));
    let mut bundled = vec![];
    let mut seen = BTreeSet::new();
    let mut component_ids = BTreeSet::new();
    let mut summaries = vec![];
    for (i, m) in list(data, "mappings").enumerate() {
        let key = format!("/mappings/{i}");
        let sym = m["symbol"].as_str().unwrap_or("");
        let foot = m["footprint"].as_str().unwrap_or("");
        let (Some(symbol), Some(footprint)) = (symbols.get(sym), footprints.get(foot)) else {
            errors.push(diagnostic(
                "ASSET_NOT_FOUND",
                &key,
                format!("unknown symbol or footprint: {sym}, {foot}"),
                "error",
            ));
            continue;
        };
        if !seen.insert(sym) {
            errors.push(diagnostic(
                "DUPLICATE_MAPPING",
                &key,
                format!("multiple footprints selected for {sym}"),
                "error",
            ));
            continue;
        }
        let mut b = symbol.bundle.clone();
        overlay(&mut b, &footprint.bundle, "land")?;
        // Physical placement is owned by the selected footprint's source.
        overlay(&mut b, &footprint.bundle, "body")?;
        b["manifest"]["facets"]["land"]["pin_pad_map"] = m["mapping"].clone();
        component::prune(&mut b);
        let report = component_report(&b, &mut errors);
        let id = b["manifest"]["id"].as_str().unwrap_or("");
        if !component_ids.insert(id.to_string()) {
            errors.push(diagnostic(
                "DUPLICATE_COMPONENT",
                &key,
                format!("duplicate component ID {id}"),
                "error",
            ));
        }
        summaries.push(json!({"id":id,"name":b["manifest"]["name"],"revision":b["manifest"]["revision"],"ready_count":report["ready_count"],"complete":report["complete"]}));
        bundled.push(b);
    }
    for sym in symbols.keys() {
        if !seen.contains(sym.as_str()) {
            errors.push(diagnostic(
                "NO_MAPPING",
                "/mappings",
                format!("choose a footprint for {sym}"),
                "error",
            ));
        }
    }
    let index = json!({"sources":sources,"symbols":symbols.values().map(|s|json!({"name":s.name,"pins":s.ports})).collect::<Vec<_>>(),"footprints":footprints.values().map(|s|json!({"name":s.name,"pads":s.ports})).collect::<Vec<_>>(),"mappings":mappings,"components":summaries,"can_compile":!errors.iter().any(|e|e["severity"]=="error"),"diagnostics":errors});
    Ok(Resolved {
        index,
        bundles: bundled,
        files,
    })
}
fn editable_list<'a>(d: &'a mut Value, key: &str) -> Fallible<&'a mut Vec<Value>> {
    if d[key].is_null() {
        d[key] = json!([]);
    }
    d[key]
        .as_array_mut()
        .ok_or_else(|| format!("invalid {key} array"))
}
pub(super) fn handle(
    method: &str,
    p: &Value,
    data: &Value,
    path: Option<&Path>,
    read_source: &super::SourceReader<'_>,
) -> Fallible<LibraryResult> {
    let mut d = data.clone();
    match method {
        "library.inspect" | "library.validate" => {
            return Ok(LibraryResult::read(resolve(data, path, read_source)?.index));
        }
        "library.compile" => {
            return compile(data, path, &input_path(p, "path")?, read_source)
                .map(LibraryResult::read);
        }
        "library.add_source" => {
            let file = input_path(p, "path")?
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let source = load_source(&file, read_source)?;
            let rows = editable_list(&mut d, "sources")?;
            if rows
                .iter()
                .filter_map(|r| source_path(r).ok())
                .any(|s| from_project(s, path).canonicalize().ok().as_ref() == Some(&file))
            {
                return Err("source already registered".into());
            }
            rows.push(json!({"path":local_ref(&file,path),"kind":source.kind,"name":source.name}));
        }
        "library.remove_source" => {
            let key = text(p, "path")?;
            let rows = editable_list(&mut d, "sources")?;
            let before = rows.len();
            rows.retain(|r| {
                source_path(r).map_or(true, |s| {
                    s != key && from_project(s, path) != Path::new(key)
                })
            });
            if before == rows.len() {
                return Err("source not registered".into());
            }
        }
        "library.map" => {
            let sym = text(p, "symbol")?;
            let foot = text(p, "footprint")?;
            let model = resolve(data, path, read_source)?.index;
            let symbol = list(&model, "symbols")
                .find(|r| r["name"] == sym)
                .ok_or("symbol not found in the source libraries")?;
            let footprint = list(&model, "footprints")
                .find(|r| r["name"] == foot)
                .ok_or("footprint not found in the source libraries")?;
            let pairs = if let Some(a) = p.get("mapping") {
                a.as_array().ok_or("mapping must be an array")?.clone()
            } else {
                list(symbol, "pins")
                    .filter(|s| list(footprint, "pads").any(|f| f["number"] == s["number"]))
                    .map(|s| json!({"symbol_pin":s["number"],"land_pad":s["number"]}))
                    .collect()
            };
            for pair in &pairs {
                text(pair, "symbol_pin")?;
                text(pair, "land_pad")?;
            }
            let maps = editable_list(&mut d, "mappings")?;
            maps.retain(|m| m["symbol"] != sym);
            maps.push(json!({"symbol":sym,"footprint":foot,"mapping":pairs}));
        }
        _ => return Err(format!("unknown library request {method}")),
    }
    let index = resolve(&d, path, read_source)?.index;
    Ok(LibraryResult::edit(d, index))
}
fn compile(
    data: &Value,
    project: Option<&Path>,
    dest: &Path,
    read_source: &super::SourceReader<'_>,
) -> Fallible<Value> {
    let r = resolve(data, project, read_source)?;
    let mut result = r.index.clone();
    result["path"] = Value::Null;
    if result["can_compile"] != true {
        return Ok(result);
    }
    let name = project
        .and_then(Path::file_stem)
        .and_then(|s| s.to_str())
        .unwrap_or("IntegratedLibrary");
    let producer = project.map(|p| {
        component::hash(
            &p.canonicalize()
                .unwrap_or_else(|_| p.to_owned())
                .to_string_lossy(),
        )
    });
    let mut portable = data.clone();
    portable["sources"] = json!(
        r.files
            .iter()
            .map(|f| json!({"path":f["file_name"],"kind":f["document"]["kind"]}))
            .collect::<Vec<_>>()
    );
    let mut index = r.index;
    for (r, f) in editable_list(&mut index, "sources")?
        .iter_mut()
        .zip(&r.files)
    {
        r["path"] = f["file_name"].clone();
    }
    let assembled = json!({"objects":[],"format":"pcbcraft.integrated-library/1","producer":producer,"index":index,"bundles":r.bundles,"source_documents":r.files,"project":{"name":name,"data":portable}});
    let expected = match fs::read(dest) {
        Ok(raw) => {
            let old: Value = serde_json::from_slice(&raw)
                .map_err(|_| "output exists and is not a PCBCraft integrated library")?;
            if producer.is_none()
                || old["kind"] != "intlib"
                || old["data"]["producer"] != json!(producer)
                || old["data"]["format"] != "pcbcraft.integrated-library/1"
            {
                return Err("output exists and was not produced by this package".into());
            }
            Some(raw)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let output_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("invalid output filename")?;
    write_design(dest, "intlib", output_name, &assembled, expected.as_deref())?;
    result["path"] = json!(dest);
    Ok(result)
}
fn fresh_file(path: &Path, bytes: &[u8]) -> Fallible<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .and_then(|mut f| f.write_all(bytes))
        .map_err(|e| format!("{}: {e}", path.display()))
}
fn destination(path: &Path, folder: &str) -> Fallible<PathBuf> {
    let target = if path.is_dir() {
        path.join(folder)
    } else {
        path.to_owned()
    };
    let parent = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()
        .map_err(|e| e.to_string())?
        .join(target.file_name().ok_or("directory name required")?))
}
/// Stage adjacent to the requested path and publish atomically without replacing user files.
fn publish_dir(target: &Path, build: impl FnOnce(&Path) -> Fallible<()>) -> Fallible<()> {
    let parent = target.parent().ok_or("missing destination directory")?;
    if target.symlink_metadata().is_ok() {
        return Err(format!("destination exists: {}", target.display()));
    }
    let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    build(staging.path())?;
    crate::design::publish_directory(staging.path(), target)
}
fn export_model(bundle: &Value, dir: &Path) -> Fallible<()> {
    fresh_file(
        &dir.join("component.json"),
        &serde_json::to_vec_pretty(&bundle["manifest"]).map_err(|e| e.to_string())?,
    )?;
    let mut written = BTreeSet::new();
    for facet in super::FACETS {
        let f = &bundle["manifest"]["facets"][facet];
        if f["status"] == "ready" {
            let name = text(&f["source"], "path")?;
            let raw = component::contents(bundle, facet)?;
            if written.insert(name) {
                fresh_file(&dir.join(relative(name)?), raw.as_bytes())?;
            }
        }
    }
    Ok(())
}
pub(super) fn extract(data: &Value, path: &Path) -> Fallible<Value> {
    if data["format"] != "pcbcraft.integrated-library/1" {
        return Err("unsupported integrated library version".into());
    }
    let verified = inspect_compiled(data)?;
    if verified["can_compile"] != true {
        return Err(verified["diagnostics"].to_string());
    }
    let target = destination(path, "ExtractedLibrary")?;
    let project_name = text(&data["project"], "name")?;
    let project_file = format!("{project_name}.LibPkg");
    if relative(&project_file)?.components().count() != 1 {
        return Err("invalid project name in archive".into());
    }
    publish_dir(&target, |dir| {
        for file in list(data, "source_documents") {
            let name = relative(text(file, "file_name")?)?;
            if name.components().count() != 1 {
                return Err("invalid source file name in archive".into());
            }
            let doc = &file["document"];
            if !matches!(doc["kind"].as_str(), Some("schlib" | "pcblib")) {
                return Err("invalid source kind in archive".into());
            }
            fresh_file(
                &dir.join(name),
                &serde_json::to_vec_pretty(doc).map_err(|e| e.to_string())?,
            )?;
            read_design(&dir.join(name))?;
        }
        let bundles = data["bundles"]
            .as_array()
            .ok_or("compiled component table missing")?;
        if bundles.is_empty() {
            return Err("compiled component table is empty".into());
        }
        for (i, b) in bundles.iter().enumerate() {
            let root = if bundles.len() == 1 {
                dir.to_owned()
            } else {
                dir.join("models").join(format!("part-{}", i + 1))
            };
            export_model(b, &root)?;
        }
        let project = &data["project"]["data"];
        for entry in list(project, "sources") {
            if relative(source_path(entry)?)?.components().count() != 1 {
                return Err("invalid embedded project source path".into());
            }
        }
        write_new_document(&dir.join(&project_file), "libpkg", &project_file, project)?;
        let check = resolve(project, Some(&dir.join(&project_file)), &read_design)?;
        if check.index["can_compile"] != true {
            return Err(check.index["diagnostics"].to_string());
        }
        Ok(())
    })?;
    Ok(json!({"directory":target,"project_path":target.join(project_file)}))
}
macro_rules! example_resource {
    ($p:literal) => {
        include_str!(concat!("../../../../docs/ui-ux/NE555-器件模型/", $p))
    };
}
pub(super) fn example(path: &Path) -> Fallible<Value> {
    let target = destination(path, "NE555")?;
    let manifest: Value =
        serde_json::from_str(example_resource!("component.json")).map_err(|e| e.to_string())?;
    let bundle = json!({"manifest":manifest,"resources":{
        "resources/NE555.symbol.json":example_resource!("resources/NE555.symbol.json"),
        "resources/SOIC-8.land.json":example_resource!("resources/SOIC-8.land.json"),
        "resources/SOIC-8.step":example_resource!("resources/SOIC-8.step"),
        "resources/NE555-transient.csv":example_resource!("resources/NE555-transient.csv"),
        "resources/NE555-zout.csv":example_resource!("resources/NE555-zout.csv")
    }});
    let project_file = "TimingParts.LibPkg";
    let symbol_file = "Timers.SchLib";
    let footprint_file = "SOIC.PcbLib";
    publish_dir(&target, |dir| {
        export_model(&bundle, dir)?;
        let symbol = &manifest["facets"]["symbol"]["symbol_id"];
        let land = &manifest["facets"]["land"]["footprint_id"];
        for (name, file, kind, key) in [
            (symbol, symbol_file, "schlib", "symbol"),
            (land, footprint_file, "pcblib", "land"),
        ] {
            let data = json!({"objects":geometry::objects(key,&component::object(&bundle,key)?)?,"asset_name":name,"component":bundle});
            write_new_document(&dir.join(file), kind, file, &data)?;
        }
        let pkg = json!({"objects":[],"sources":[{"path":symbol_file,"kind":"schlib","name":symbol},{"path":footprint_file,"kind":"pcblib","name":land}],"mappings":[{"symbol":symbol,"footprint":land,"mapping":manifest["facets"]["land"]["pin_pad_map"]}]});
        write_new_document(&dir.join(project_file), "libpkg", project_file, &pkg)
    })?;
    Ok(
        json!({"directory":target,"project_path":target.join(project_file),"symbol_path":target.join(symbol_file),"footprint_path":target.join(footprint_file),"manifest_path":target.join("component.json")}),
    )
}
