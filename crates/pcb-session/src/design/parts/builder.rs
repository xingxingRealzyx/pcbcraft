//! Candidate compilation is independent of library activation. It cannot
//! change a document or the GitHub-backed catalog.
use super::{
    Fallible, Value, catalog, digest, import, json, managed, mapping, native, origin, reference,
    rows, text,
};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};

pub(super) fn candidate(item: &Value) -> Fallible<Value> {
    let id = text(item, "part_id")?;
    if id != id.trim() || id.chars().any(char::is_control) {
        return Err("器件 ID 无效".into());
    }
    if item.get("template_id").is_some() {
        if item.as_object().is_none_or(|o| o.len() != 2) {
            return Err("模板不能与其他来源或声明混用".into());
        }
        let template = text(item, "template_id")?;
        let part = catalog::find(template).ok_or("未找到器件模板")?;
        let mut b = part.seal(&mapping(part, None)?)?;
        let base = origin::baseline();
        let mut record = rows(base, "items")
            .find(|r| r["part_id"] == template)
            .ok_or("模板缺少来源记录")?
            .clone();
        if record["model_key"] != digest(&b) || record["status"] != "unreviewed" {
            return Err(format!("模板 {template} 已改变，需重新核对指纹"));
        }
        record["kind"] = json!("builtin");
        record["format"] = json!("pcbcraft");
        record["library_id"] = base["library_id"].clone();
        b["manifest"]["part"]["origin"] = record;
        b["manifest"]["id"] = json!(id);
        return Ok(b);
    }
    if item["format"] == "pcbcraft" {
        if item.as_object().is_none_or(|o| {
            o.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "format" | "part_id" | "path" | "land_reference_path"
                )
            })
        }) {
            return Err("原生器件只需要 format、part_id、path 和可选的 land_reference_path".into());
        }
        return native::load(item);
    }
    if item.get("path").is_some() {
        return Err("原生器件需指定 format=pcbcraft".into());
    }
    let import::Loaded::Part(mut part) = import::load(item)? else {
        return Err("库内有多个符号，请指定 symbol_name".into());
    };
    id.clone_into(&mut part.id);
    part.seal(&mapping(&part, item.get("mapping"))?)
}

pub(super) fn build(p: &Value) -> Fallible<Value> {
    let path = Path::new(text(p, "path")?);
    let single = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PcbPart"));
    if !single
        && !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("IntLib"))
    {
        return Err("请选择 .IntLib 候选库或 .PcbPart 单件文件".into());
    }
    if single && rows(p, "items").count() != 1 {
        return Err("PcbPart 文件只能保存一个器件".into());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("文件名无效")?;
    let library_id = text(p, "library_id")?;
    if library_id.chars().any(char::is_control) {
        return Err("库名无效".into());
    }
    let mut ids = BTreeSet::new();
    let mut bundles = Vec::new();
    let mut reviews = serde_json::Map::new();
    for item in rows(p, "items") {
        let id = text(item, "part_id")?;
        if !ids.insert(id) {
            return Err(format!("重复器件 ID {id}"));
        }
        let mut input = item.clone();
        let expected = input
            .as_object_mut()
            .and_then(|o| o.remove("expected_model_key"));
        let mut bundle = candidate(&input).map_err(|e| format!("{id} · {e}"))?;
        reference::attach(&mut bundle, &input).map_err(|e| format!("{id} · {e}"))?;
        reviews.insert(
            id.to_owned(),
            reference::report(&bundle).map_err(|e| format!("{id} · {e}"))?,
        );
        if expected.is_some_and(|v| v != digest(&bundle)) {
            return Err(format!(
                "{id} 与预览不一致，请重新核对源文件、映射及原厂尺寸表"
            ));
        }
        bundles.push(bundle);
    }
    if bundles.is_empty() {
        return Err("请在 items 指定待审核的器件".into());
    }
    let data = json!({"objects":[],"format":"pcbcraft.integrated-library/1","index":{},
        "bundles":bundles,"project":{"name":library_id}});
    let diagnostics = managed::validation(&data)?;
    if single {
        let b = &bundles[0];
        let mut out = native::export(&json!({"part_id":b["manifest"]["id"],"path":path}), b)?;
        out["total"] = json!(1);
        out["land_reviews"] = Value::Object(reviews);
        out["library_id"] = json!(library_id);
        out["diagnostics"] = diagnostics;
        out["installed"] = json!(false);
        return Ok(out);
    }
    crate::design::write_new_document(path, "intlib", name, &data)?;
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    Ok(
        json!({"path":path,"total":ids.len(),"library_id":library_id,"diagnostics":diagnostics,
        "land_reviews":reviews,"installed":false,"sha256":format!("{:x}",Sha256::digest(bytes))}),
    )
}

pub(super) fn preview(p: &Value) -> Fallible<Value> {
    if p["preview"] != true {
        return Err("外部器件只能预览，请用 parts.build 生成待审核的自有库".into());
    }
    if p["format"] == "pcbcraft" {
        return sealed_preview(native::load(p)?, p);
    }
    let mut part = match import::load(p)? {
        import::Loaded::Names(names) => return Ok(json!({"symbol_names":names})),
        import::Loaded::Part(part) => *part,
    };
    let pairs = match mapping(&part, p.get("mapping")) {
        Ok(v) => v,
        Err(e) => {
            let mut detail = part.details(&Value::Null);
            detail["mapping_error"] = json!(e);
            return Ok(detail);
        }
    };
    p["part_id"]
        .as_str()
        .unwrap_or("candidate")
        .clone_into(&mut part.id);
    sealed_preview(part.seal(&pairs)?, p)
}

// Preview the exact serialized resources used for placement and CAM. A unit
// conversion can have more precision than the stored geometry reader retains.
fn sealed_preview(mut bundle: Value, input: &Value) -> Fallible<Value> {
    reference::attach(&mut bundle, input)?;
    let part = super::read_part(&bundle)?;
    let mut detail = part.details(&Value::Null);
    detail["land_review"] =
        super::land_review::compare(&part, &bundle["manifest"]["part"]["land_reference"])?;
    detail["pin_pad_map"] = bundle["manifest"]["facets"]["land"]["pin_pad_map"].clone();
    origin::describe(&mut detail, &bundle, &Value::Null);
    // A freshly parsed candidate has a known source, but never confers
    // library membership. Document audits still require an exact match.
    let source = &mut detail["origin"];
    if source["status"] == "unknown" && source["source_format"].is_string() {
        source["status"] = json!("unreviewed");
    }
    Ok(detail)
}
