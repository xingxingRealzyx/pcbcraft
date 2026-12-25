//! Native parts are data, with no runtime library path. Every placed instance
//! gets a sealed, document-local bundle compatible with the integrated library.
mod archive;
mod bodies;
mod builder;
mod catalog;
mod easyeda;
mod github;
mod import;
mod indexed;
mod land_review;
mod managed;
mod native;
#[cfg(test)]
mod open;
mod origin;
pub(super) mod precision;
mod provenance;
mod reference;
pub(super) use origin::{instance_matches, valid_lcsc, validate_placement};
#[cfg(test)]
mod tests;

use super::{DesignSession, exchange, text};
use crate::library::{Fallible, bundle_geometry, new_bundle, set_bundle_resource};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

struct Part {
    id: String,
    name: String,
    prefix: String,
    value: String,
    symbol: Value,
    land: Value,
    notes: Vec<String>,
    origin: Option<Value>,
}

fn rows<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}

fn pad_number(pad: &Value) -> &str {
    pad["number"]
        .as_str()
        .unwrap_or_else(|| pad["id"].as_str().unwrap_or(""))
}

// Mapping in the public API is per logical pin. The sealed representation
// expands it to individual physical pads, including repeated switch contacts.
fn mapping(part: &Part, custom: Option<&Value>) -> Fallible<Vec<Value>> {
    let mut targets = BTreeMap::new();
    let pins = rows(&part.symbol, "pins")
        .map(|pin| text(pin, "id"))
        .collect::<Fallible<BTreeSet<_>>>()?;
    let numbers: BTreeSet<_> = rows(&part.land, "pads")
        .map(pad_number)
        .filter(|n| !n.is_empty())
        .collect();
    let supplied = custom
        .map(|v| v.as_object().ok_or("mapping 应为引脚到焊盘的对象"))
        .transpose()?;
    if let Some(key) = supplied.and_then(|m| m.keys().find(|k| !pins.contains(k.as_str()))) {
        return Err(format!("找不到引脚 {key}"));
    }
    for pin in pins {
        let values = match supplied.and_then(|m| m.get(pin)) {
            Some(Value::Array(v)) if !v.is_empty() => v
                .iter()
                .map(|n| n.as_str().ok_or("焊盘编号需要字符串"))
                .collect::<Result<Vec<_>, _>>()?,
            Some(v) => vec![v.as_str().ok_or("焊盘编号需要字符串或非空数组")?],
            None => vec![pin],
        };
        for number in values {
            if !numbers.contains(number) {
                return Err(format!("引脚 {pin} 找不到对应焊盘 {number}"));
            }
            if targets.insert(number, pin).is_some() {
                return Err(format!("焊盘 {number} 重复映射"));
            }
        }
    }
    rows(&part.land, "pads")
        .filter(|pad| !pad_number(pad).is_empty())
        .map(|pad| {
            let number = pad_number(pad);
            let pin = targets
                .get(number)
                .ok_or_else(|| format!("焊盘 {number} 未映射"))?;
            Ok(json!({"symbol_pin":pin,"land_pad":pad["id"]}))
        })
        .collect()
}

const CATALOG_FIELDS: [&str; 4] = ["category", "manufacturer", "mpn", "lcsc"];

impl Part {
    fn seal(&self, pairs: &[Value]) -> Fallible<Value> {
        if let Some(origin) = &self.origin {
            origin::check_polarity(origin, &self.land)?;
        }
        let mut bundle = new_bundle(&self.id, &self.name);
        let provenance = |facet: &str| {
            self.origin
                .as_ref()
                .map_or("PCBCraft built-in library", |o| {
                    o["inputs"][facet]["provenance"]
                        .as_str()
                        .unwrap_or("Imported library geometry")
                })
        };
        bundle["manifest"]["part"] =
            json!({"prefix":self.prefix,"value":self.value,"notes":self.notes});
        if let Some(origin) = &self.origin {
            bundle["manifest"]["part"]["origin"] = origin.clone();
        }
        set_bundle_resource(
            &mut bundle,
            "symbol",
            "resources/symbol.json",
            &self.symbol.to_string(),
            json!({"symbol_id":self.symbol["symbol_id"],"source":{"provenance":provenance("symbol")}}),
        )?;
        set_bundle_resource(
            &mut bundle,
            "land",
            "resources/footprint.json",
            &self.land.to_string(),
            json!({"footprint_id":self.land["footprint_id"],"pin_pad_map":pairs,"source":{"provenance":provenance("land")}}),
        )?;
        Ok(bundle)
    }
    fn summary(&self) -> Value {
        let mut row = json!({"part_id":self.id,"name":self.name,"value":self.value,"prefix":self.prefix,
            "symbol_kind":self.symbol["kind"],"footprint":self.land["footprint_id"],
            "pin_count":rows(&self.symbol,"pins").count(),"pad_count":rows(&self.land,"pads").count(),
            "builtin":false});
        if let Some(origin) = &self.origin {
            if let Some(assembly) = origin.get("assembly") {
                row["assembly"] = assembly.clone();
            }
            for key in CATALOG_FIELDS {
                if let Some(value) = origin[key].as_str() {
                    row[key] = json!(value);
                }
            }
        }
        row
    }
    fn details(&self, data: &Value) -> Value {
        let mut out = self.summary();
        out["pins"] = self.symbol["pins"].clone();
        out["bounds_xy"] = self.symbol["body"]["bounds_xy"].clone();
        out["pads"] = self.land["pads"].clone();
        if let Some(regions) = self.land.get("paste_apertures") {
            out["paste_apertures"] = regions.clone();
        }
        out["outline_size_mm"] = self.land["outline_size_mm"].clone();
        out["notes"] = json!(self.notes);
        let mut refs = BTreeSet::new();
        let mut east = None;
        for obj in rows(data, "objects").filter(|o| o["type"] == "component") {
            if let Some(name) = obj["name"].as_str() {
                refs.insert(name);
            }
            let x = obj["x"]
                .as_i64()
                .unwrap_or(0)
                .saturating_add(obj["w"].as_i64().unwrap_or(0) / 2);
            east = Some(east.unwrap_or(i64::MIN).max(x));
        }
        let mut i = 1;
        while refs.contains(format!("{}{i}", self.prefix).as_str()) {
            i += 1;
        }
        out["reference"] = json!(format!("{}{i}", self.prefix));
        // Keep even the longest native pin clear of the previous component.
        let reach = rows(&self.symbol, "pins")
            .filter_map(|p| p["connection_xy"][0].as_f64())
            .map(f64::abs)
            .fold(0., f64::max);
        let grid = data["grid_nm"]
            .as_i64()
            .filter(|n| *n > 0)
            .unwrap_or(1_270_000);
        out["x"] = json!(east.map_or(0, |x| {
            let target = x
                .saturating_add((reach * 1e6).round() as i64)
                .saturating_add(7_620_000);
            target
                .saturating_add(grid - 1)
                .div_euclid(grid)
                .saturating_mul(grid)
        }));
        out["y"] = json!(0);
        out
    }
}

pub(super) fn digest(v: &Value) -> String {
    format!("{:x}", Sha256::digest(v.to_string()))
}
fn isolated(s: &DesignSession) -> Fallible<Option<std::path::PathBuf>> {
    let home = s.library_home.clone();
    #[cfg(feature = "library-sandbox")]
    let home = home.or_else(|| std::env::var_os("PCBCRAFT_LIBRARY_HOME").map(Into::into));
    if let Some(dir) = &home
        && (!dir.is_absolute() || managed::home().as_ref().ok() == Some(dir))
    {
        return Err("隔离测试库需要独立的绝对路径".into());
    }
    Ok(home)
}

pub(super) fn published_catalog(root: &std::path::Path) -> Fallible<Value> {
    github::catalog(&root.join("release"))
}

fn base_library(s: &DesignSession, sync: bool) -> Fallible<Value> {
    if let Some(home) = isolated(s)? {
        if sync {
            return Err("隔离测试库不连接正式发布仓库".into());
        }
        #[cfg(feature = "library-sandbox")]
        if managed::regular(&home.join("release/manifest.json"))?.is_some() {
            let mut lib = published_catalog(&home.canonicalize().map_err(managed::disk)?)?;
            lib["managed_by"] = json!("local");
            return Ok(lib);
        }
        let mut lib = managed::load_from(&home)?.unwrap_or_else(|| json!({"bundles":[]}));
        lib["managed_by"] = json!("local");
        return Ok(lib);
    }
    let mut lib = github::current(&managed::home()?, sync)?;
    lib["managed_by"] = json!("github");
    Ok(lib)
}

fn library_home(s: &DesignSession) -> Fallible<std::path::PathBuf> {
    isolated(s)?.map_or_else(managed::home, Ok)
}

pub(super) fn library(s: &DesignSession, sync: bool) -> Fallible<Value> {
    let mut lib = base_library(s, sync)?;
    bodies::load(&library_home(s)?, &mut lib)?;
    Ok(lib)
}

fn info(lib: &Value) -> Value {
    if lib["sha256"].is_null() {
        return Value::Null;
    }
    json!({"library_id":lib["library_id"],"revision":lib["revision"],"sha256":lib["sha256"]})
}

fn read_part(bundle: &Value) -> Fallible<Part> {
    let m = &bundle["manifest"];
    let meta = &m["part"];
    let name = text(m, "name")?;
    Ok(Part {
        id: text(m, "id")?.to_owned(),
        name: name.to_owned(),
        prefix: meta["prefix"].as_str().unwrap_or("U").to_owned(),
        value: meta["value"].as_str().unwrap_or(name).to_owned(),
        notes: rows(meta, "notes")
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect(),
        origin: meta.get("origin").cloned(),
        symbol: bundle_geometry(bundle, "symbol")?,
        land: bundle_geometry(bundle, "land")?,
    })
}

fn bound(lib: &Value, raw: &Value) -> Value {
    let mut bundle = raw.clone();
    bundle["manifest"]["integrated_source"] = json!({"library_id":lib["library_id"],
        "revision":lib["revision"],"source_sha256":lib["sha256"],"component_sha256":digest(raw)});
    bundle
}

fn raw_part<'a>(lib: &'a Value, id: &str) -> Fallible<&'a Value> {
    rows(lib, "bundles")
        .find(|b| b["manifest"]["id"] == id)
        .ok_or_else(|| format!("当前自有器件库没有 {id}，请先审核并发布此器件"))
}

struct Selection<'a> {
    detail: Value,
    bundle: Value,
    raw: std::borrow::Cow<'a, Value>,
}

fn lookup<'a>(lib: &'a Value, data: &Value, p: &Value) -> Fallible<Selection<'a>> {
    let (raw, supplement) = indexed::resolve(lib, text(p, "part_id")?)?;
    let bundle = indexed::attach(lib, &raw, supplement)?;
    let part = read_part(&raw)?;
    let mut detail = part.details(data);
    detail["land_review"] =
        land_review::compare(&part, &raw["manifest"]["part"]["land_reference"])?;
    detail["pin_pad_map"] = bundle["manifest"]["facets"]["land"]["pin_pad_map"].clone();
    origin::describe(&mut detail, &bundle, lib);
    if detail["origin"]["baseline"] != true {
        return Err("自有库器件资源不完整或校验失败".into());
    }
    if p.get("expected_model_key")
        .is_some_and(|v| v != &detail["model_key"])
    {
        return Err("器件库内容已变化，请重新预览".into());
    }
    Ok(Selection {
        detail,
        bundle,
        raw,
    })
}

pub(super) fn application_part(lib: &Value, id: &str) -> Fallible<Value> {
    Ok(lookup(lib, &Value::Null, &json!({"part_id":id}))?.detail)
}
pub(super) fn applications(s: &DesignSession) -> Fallible<Value> {
    let lib = base_library(s, false)?;
    let mut entry = github::applications(&lib)?;
    if entry.get("format").is_some() {
        entry["origin"] = json!("release");
        return Ok(entry);
    }
    if let Some(hash) = lib["sha256"].as_str().filter(|h| github::valid_hash(h, 64)) {
        let dir = library_home(s)?.join("applications");
        let path = dir.join(format!("{hash}.json"));
        if managed::directory(&dir)?
            && let Some(info) = managed::regular(&path)?
        {
            if info.len() > 16 * 1024 * 1024 {
                return Err("本地应用目录超过 16 MiB".into());
            }
            entry = github::application_index(&lib, &std::fs::read(&path).map_err(managed::disk)?)?;
            entry["origin"] = json!("local");
        }
    }
    Ok(entry)
}
pub(super) fn list(lib: &Value, p: &Value) -> Fallible<Value> {
    let q = p["query"].as_str().unwrap_or("").to_lowercase();
    let terms: Vec<_> = q.split_whitespace().collect();
    let category = p
        .get("category")
        .map(origin::category)
        .transpose()?
        .map(str::to_lowercase);
    let mut items = Vec::new();
    let native = rows(lib, "bundles").map(|b| read_part(b).map(|part| part.summary()));
    let indexed = rows(&lib["catalog"], "parts").map(|entry| Ok(entry["summary"].clone()));
    for row in native.chain(indexed) {
        let row = row?;
        if let Some(folder) = &category {
            let path = row["category"].as_str().unwrap_or("").to_lowercase();
            if !path
                .strip_prefix(folder)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
            {
                continue;
            }
        }
        if !terms.is_empty() {
            let fields: Vec<_> = ["part_id", "name", "value", "footprint", "symbol_kind"]
                .into_iter()
                .chain(CATALOG_FIELDS)
                .filter_map(|key| row[key].as_str().map(str::to_lowercase))
                .collect();
            if !terms
                .iter()
                .all(|term| fields.iter().any(|field| field.contains(*term)))
            {
                continue;
            }
        }
        items.push(row);
    }
    Ok(
        json!({"total":items.len(),"items":items,"library":info(lib),"managed_by":lib["managed_by"],
        "repository":lib["repository"],"commit":lib["commit"],"release_revision":lib["release_revision"],"local_bodies":bodies::summary(lib)}),
    )
}

pub(super) type LcscSources = BTreeMap<String, Value>;

pub(super) fn require(s: &DesignSession, kind: &str, data: &Value) -> Fallible<LcscSources> {
    if !matches!(kind, "sch" | "pcb")
        || !rows(data, "objects")
            .any(|o| matches!(o["type"].as_str(), Some("component" | "footprint")))
    {
        return Ok(LcscSources::new());
    }
    let report = origin::audit(kind, 0, data, &library(s, false)?)?;
    if report["part_lock"].is_null() {
        let refs = rows(&report, "items")
            .filter(|i| i["origin"]["baseline"] != true)
            .filter_map(|i| i["reference"].as_str())
            .take(8)
            .collect::<Vec<_>>();
        return Err(format!(
            "器件不在自有库、位号重复或模型已更改，请先核对器件来源并重新绑定。{}",
            refs.join("、")
        ));
    }
    Ok(if kind == "pcb" {
        provenance::lcsc_sources(data, &report)
    } else {
        LcscSources::new()
    })
}

pub(super) fn from_open_library(s: &mut DesignSession, idx: usize, p: &Value) -> Fallible<Value> {
    let opened = s
        .docs
        .iter()
        .find(|d| Some(d.id.as_str()) == p["library_id"].as_str() && d.file.kind == "intlib")
        .ok_or("请先打开已发布的自有 IntLib")?;
    let lib = library(s, false)?;
    if digest(&opened.file.data) != lib["data_sha256"] {
        return Err("打开的 IntLib 与当前自有器件库不一致".into());
    }
    let mut args = p.clone();
    args["part_id"] = p["component_id"].clone();
    place(s, idx, "parts.place", &args, &lib)
}

pub(super) fn place(
    s: &mut DesignSession,
    idx: usize,
    m: &str,
    p: &Value,
    lib: &Value,
) -> Fallible<Value> {
    let doc = &s.docs[idx];
    if doc.file.kind != "sch" {
        return Err("仅支持在原理图中放置或绑定器件".into());
    }
    doc.writable()?;
    let Selection {
        detail: details,
        bundle,
        ..
    } = lookup(lib, &doc.file.data, p)?;
    let name = text(lib, "library_id")?;
    if m == "parts.bind" {
        return exchange::bind_bundle(s, idx, p, &bundle, name);
    }
    let mut args = p.clone();
    for key in ["reference", "value", "x", "y"] {
        if args.get(key).is_none() {
            args[key] = details[key].clone();
        }
    }
    exchange::place_bundle(s, idx, &args, &bundle, name)
}

pub(super) fn audit(s: &DesignSession, doc: &super::Document) -> Fallible<Value> {
    let lib = library(s, false).unwrap_or_else(|error| json!({"error":error,"bundles":[]}));
    origin::audit(&doc.file.kind, doc.file.revision, &doc.file.data, &lib)
}

pub(super) fn request(s: &mut DesignSession, m: &str, p: &Value) -> Fallible<Value> {
    match m {
        "parts.build" => return builder::build(p),
        "parts.import" => return builder::preview(p),
        "parts.install" => {
            return managed::install_into(
                &isolated(s)?.ok_or("正式版仅允许同步自有 GitHub 发布库，不能直接启用本地文件")?,
                p,
            );
        }
        "parts.bodies" => return bodies::request(&library_home(s)?, &base_library(s, false)?, p),
        "parts.sync" => return list(&library(s, true)?, p),
        "parts.export" => {
            let lib = library(s, false)?;
            let selection = lookup(&lib, &Value::Null, p)?;
            return native::export(p, &selection.raw);
        }
        "parts.list" | "parts.inspect" | "parts.audit" | "parts.place" | "parts.bind" => (),
        _ => return Err(format!("未知器件命令 {m}")),
    }
    let idx = if matches!(m, "parts.list" | "parts.inspect")
        && s.active.is_none()
        && p.get("document_id").is_none()
    {
        None
    } else {
        Some(s.index(p, false)?)
    };
    if let Some(i) = idx {
        s.docs[i].revision_check(p)?;
    }
    let data = idx.map_or(&Value::Null, |i| &s.docs[i].file.data);
    if m == "parts.audit" {
        let doc = &s.docs[idx.ok_or("请打开原理图或 PCB")?];
        return audit(s, doc);
    }
    let lib = library(s, false)?;
    match m {
        "parts.list" => list(&lib, p),
        "parts.inspect" => lookup(&lib, data, p).map(|v| v.detail),
        _ => place(s, idx.ok_or("请打开原理图")?, m, p, &lib),
    }
}

// Public primitive edits cannot introduce another model or rewrite the
// identity of an existing one. Library editors own their own geometry.
pub(super) fn check_edit(kind: &str, data: &Value, m: &str, p: &Value) -> Fallible<()> {
    if !matches!(kind, "sch" | "pcb") {
        return Ok(());
    }
    let add = |o: &Value| -> Fallible<()> {
        if matches!(o["type"].as_str(), Some("component" | "footprint")) {
            return Err("器件必须通过自有器件库放置，请使用 parts.place".into());
        }
        if o["type"] == "pad"
            && o["parent"].is_string()
            && rows(data, "objects")
                .any(|fp| fp["id"] == o["parent"] && fp["model_key"].is_string())
        {
            return Err("不能给已绑定封装添加焊盘，请先修改源库".into());
        }
        Ok(())
    };
    let update = |q: &Value| -> Fallible<()> {
        if let Some(o) = rows(data, "objects").find(|o| o["id"] == q["id"]) {
            let changes = &q["changes"];
            if [
                "model_key",
                "component_id",
                "pins",
                "library",
                "symbol_kind",
                "land_id",
            ]
            .iter()
            .any(|k| changes.get(*k).is_some_and(|v| v != &o[*k]))
            {
                return Err("不能直接修改器件绑定，请使用 parts.bind".into());
            }
            if o["type"] == "pad"
                && changes["parent"].is_string()
                && o["parent"] != changes["parent"]
                && rows(data, "objects")
                    .any(|fp| fp["id"] == changes["parent"] && fp["model_key"].is_string())
            {
                return Err("不能改变已绑定封装的焊盘归属".into());
            }
            if o["type"] == "pad"
                && o["land_id"].is_string()
                && changes.as_object().is_some_and(|obj| {
                    obj.iter().any(|(k, v)| {
                        !matches!(k.as_str(), "net" | "locked" | "intentional_nc" | "name")
                            && v != &o[k]
                    })
                })
            {
                return Err("不能单独改变已绑定封装的焊盘几何".into());
            }
        }
        Ok(())
    };
    match m {
        "object.add" => add(&p["object"]),
        "object.add_many" => rows(p, "objects").try_for_each(add),
        "object.update" => update(p),
        "object.update_many" => rows(p, "updates").try_for_each(update),
        "object.remove" | "object.remove_many" if kind == "pcb" => {
            let ids: BTreeSet<&str> = if m == "object.remove" {
                BTreeSet::from([text(p, "id")?])
            } else {
                rows(p, "ids").filter_map(Value::as_str).collect()
            };
            if rows(data, "objects").any(|o| {
                o["type"] == "pad"
                    && o["land_id"].is_string()
                    && o["id"].as_str().is_some_and(|id| ids.contains(id))
                    && o["parent"].as_str().is_some_and(|id| !ids.contains(id))
            }) {
                return Err("不能单独删除已绑定封装的焊盘，请先修改源库".into());
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
pub(super) fn fixture() -> (tempfile::TempDir, DesignSession) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(dir.path().to_owned());
    let items = catalog::all()
        .iter()
        .map(|part| json!({"part_id":part.id,"template_id":part.id}))
        .collect::<Vec<_>>();
    let path = dir.path().join("Templates.IntLib");
    let candidate = s
        .request(
            "parts.build",
            json!({"library_id":"Fixtures","items":items,"path":path}),
        )
        .unwrap();
    assert_eq!(
        candidate["total"],
        origin::baseline()["items"].as_array().unwrap().len()
    );
    s.request("parts.install",json!({"path":path,"expected_current":"none","expected_sha256":candidate["sha256"],"preview":false})).unwrap();
    (dir, s)
}
