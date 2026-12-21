//! Compare manifests as data. Never open a pathname supplied by a previous manifest.
use super::{Digest, Sha256, Value, json, text};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::Read,
    path::Path,
};

const MAX: u64 = 32 * 1024 * 1024;

fn hashes(rows: &Value, field: &str) -> Result<BTreeMap<String, String>, String> {
    let mut entries = BTreeMap::new();
    for item in rows.as_array().ok_or("交付清单缺少文件列表")? {
        let name = text(item, field)?;
        let sha = text(item, "sha256")?;
        if name.len() > 512
            || sha.len() != 64
            || !sha.bytes().all(|b| b.is_ascii_hexdigit())
            || entries
                .insert(name.to_owned(), sha.to_ascii_lowercase())
                .is_some()
        {
            return Err("清单中的文件名、摘要或唯一性无效".into());
        }
    }
    Ok(entries)
}

fn difference(old: &Value, new: &Value, field: &str) -> Result<Value, String> {
    let a = hashes(old, field)?;
    let b = hashes(new, field)?;
    let names: BTreeSet<_> = a.keys().chain(b.keys()).collect();
    let rows = names
        .into_iter()
        .map(|name| {
            let status = match (a.get(name), b.get(name)) {
                (Some(x), Some(y)) if x == y => "unchanged",
                (Some(_), Some(_)) => "modified",
                (None, _) => "added",
                (_, None) => "removed",
            };
            json!({"name":name,"status":status,"before":a.get(name),"after":b.get(name)})
        })
        .collect();
    Ok(Value::Array(rows))
}

pub(super) fn compare(new: &Value, path: &Value) -> Result<Value, String> {
    let path = Path::new(
        path.as_str()
            .filter(|v| !v.trim().is_empty())
            .ok_or("previous_manifest 需要上版 manifest.json 路径")?,
    );
    if !path.is_file() {
        return Err("上版清单必须是普通文件".into());
    }
    let mut bytes = Vec::new();

    fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX {
        return Err("上版清单超过 32 MiB".into());
    }
    let old: Value = serde_json::from_slice(&bytes).map_err(|e| format!("无法读取交付清单 {e}"))?;
    if !matches!(
        old["format"].as_str(),
        Some(super::GENERIC_FORMAT | super::JLC_FORMAT)
    ) || !old["revision"].is_u64()
        || !old["board_sha256"].is_string()
        || old["items"].as_array().is_none_or(Vec::is_empty)
    {
        return Err("无法识别上版 PCBCraft 交付清单".into());
    }
    let empty = json!([]);
    let layers = |v: &Value| {
        v["manufacturing"]
            .get("plots")
            .cloned()
            .unwrap_or_else(|| empty.clone())
    };
    Ok(json!({
        "previous_sha256":format!("{:x}",Sha256::digest(&bytes)),
        "previous_revision":old["revision"],"board_changed":old["board_sha256"]!=new["board_sha256"],
        "settings_changed":old["manufacturing"]["settings"]!=new["manufacturing"]["settings"],
        "items":difference(&old["items"],&new["items"],"name")?,
        "plots":difference(&layers(&old),&layers(new),"archive_name")?
    }))
}
