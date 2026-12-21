//! Import a complete native PCB rule set from an explicit local file.
use super::{Document, Value, geometry, json, text};
use sha2::{Digest, Sha256};
use std::{fs, io::Read};

const MAX_RULE_BYTES: usize = 1024 * 1024;

pub(super) fn request(d: &mut Document, p: &Value) -> Result<Value, String> {
    if d.file.kind != "pcb" || d.kicad_source.is_some() {
        return Err("规则导入仅支持原生 PCB 文档".into());
    }
    let preview = match p.get("preview") {
        None => true,
        Some(v) => v.as_bool().ok_or("preview 必须为布尔值")?,
    };
    if !preview {
        d.writable()?;
        if p.get("expected_revision").is_none() {
            return Err("应用规则导入需要 expected_revision".into());
        }
        d.revision_check(p)?;
        text(p, "expected_fingerprint")?;
    }
    let path = text(p, "path")?;
    let meta = fs::metadata(path).map_err(|e| format!("读取规则文件失败：{e}"))?;
    if !meta.is_file() || meta.len() > MAX_RULE_BYTES as u64 {
        return Err("需要不超过 1 MiB 的规则文件".into());
    }
    let file = fs::File::open(path).map_err(|e| format!("读取规则文件失败：{e}"))?;
    let meta = file
        .metadata()
        .map_err(|e| format!("读取规则文件失败：{e}"))?;
    if !meta.is_file() || meta.len() > MAX_RULE_BYTES as u64 {
        return Err("需要不超过 1 MiB 的规则文件".into());
    }
    // Limit the read itself as well: a file may grow after the metadata check.
    let mut bytes = Vec::new();
    file.take(MAX_RULE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("读取规则文件失败：{e}"))?;
    if bytes.len() > MAX_RULE_BYTES {
        return Err("需要不超过 1 MiB 的规则文件".into());
    }
    let fingerprint = format!("{:x}", Sha256::digest(&bytes));
    if !preview && text(p, "expected_fingerprint")? != fingerprint {
        return Err("规则文件已改变，请重新预览".into());
    }
    let file: Value =
        serde_json::from_slice(&bytes).map_err(|e| format!("规则文件 JSON 无效：{e}"))?;
    if file["format"] != "pcbcraft-rules" || file["version"].as_u64() != Some(1) {
        return Err("不支持的规则文件格式或版本".into());
    }
    let rules = file
        .get("rules")
        .filter(|v| v.is_object())
        .ok_or("规则文件缺少 rules 对象")?;
    let before = d.file.data["rules"].clone();
    let mut candidate = d.file.data.clone();
    geometry::edit(
        "pcb",
        &mut candidate,
        "document.rules",
        &json!({"rules":rules}),
    )?;
    geometry::check_storage("pcb", &candidate)?;
    let changed = before != *rules;
    if !preview {
        d.replace(candidate)?;
    }
    Ok(
        json!({"document_id":d.id,"revision":d.file.revision,"preview":preview,
        "changed":changed,"replacement_scope":["data.rules"],"before_rules":before,
        "rules":rules,"fingerprint":fingerprint,"refill_existing_zones":!preview && changed}),
    )
}
