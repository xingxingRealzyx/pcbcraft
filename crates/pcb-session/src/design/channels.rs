//! Reusable child sheets. A reviewed instance is materialized as ordinary
//! schematic objects so ERC, netlisting, simulation and ECO see the same nets.
//! The links and object identities survive save/reopen and child-sheet refresh.
mod hierarchy;
mod variants;

use super::{DesignSession, Document, geometry, text};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, String>;

fn objects(data: &Value) -> Result<&[Value]> {
    data["objects"]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| "原理图图元无效".into())
}

fn identifier<'a>(value: &'a Value, key: &str) -> Result<&'a str> {
    let name = text(value, key)?;
    if name.trim() != name
        || name.chars().count() > 64
        || name.contains(['/', '\\', '{', '}'])
        || name.chars().any(char::is_control)
    {
        return Err(format!(
            "{key} 名称不合规，请使用不超过 64 个字符的单行名称"
        ));
    }
    Ok(name)
}

fn digest<T: serde::Serialize>(v: T) -> Result<String> {
    Ok(format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&v).map_err(|e| e.to_string())?)
    ))
}

fn key(doc: &Document) -> &str {
    doc.file.data["design_id"].as_str().unwrap_or(&doc.id)
}

pub(super) fn request(s: &mut DesignSession, method: &str, p: &Value) -> Result<Value> {
    let i = s.index(p, false)?;
    let doc = &s.docs[i];
    doc.revision_check(p)?;
    if doc.file.kind != "sch" {
        return Err("层次与变体需要原理图文档".into());
    }
    if method == "sheet.variants" && p.get("action").is_none_or(|v| v == "list") {
        return variants::list(&doc.file.data);
    }
    doc.writable()?;
    let preview = p
        .get("preview")
        .map_or(Some(true), Value::as_bool)
        .ok_or("preview 应为布尔值")?;
    let mut next = doc.file.data.clone();
    let mut result = if method == "sheet.channels" {
        hierarchy::plan(s, doc, &mut next, p)?
    } else {
        variants::plan(&mut next, p)?
    };
    geometry::check_storage("sch", &next)?;
    let fingerprint = digest((&doc.id, doc.file.revision, method, &next, &result))?;
    if !preview {
        if p["expected_revision"].as_u64() != Some(doc.file.revision)
            || p["expected_fingerprint"] != fingerprint
        {
            return Err("原理图、子图或变体设置已变化，请重新预览".into());
        }
        s.docs[i].replace(next)?;
    }
    let doc = &s.docs[i];
    result["document_id"] = json!(doc.id);
    result["revision"] = json!(doc.file.revision);
    result["preview"] = json!(preview);
    result["fingerprint"] = json!(fingerprint);
    Ok(result)
}
