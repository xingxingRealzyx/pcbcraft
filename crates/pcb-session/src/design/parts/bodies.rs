//! Machine-local 3D supplements. Never change the GitHub `IntLib`, its receipt,
//! or any electrical resources. Only the requested STEP is read on placement.
#[cfg(test)]
use super::raw_part;
use super::{Fallible, Value, bound, digest, json, managed, native, text};
use managed::{directory, disk, regular, sha, writer_lock};
use serde::Deserialize;
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const STEP: &str = "resources/body.step";
const FORMAT: &str = "pcbcraft.bodies/1";
const MAX_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pack {
    format: String,
    library_sha256: String,
    items: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    part_id: String,
    body: Value,
    step: String,
}

fn root(home: &Path, lib: &Value) -> Fallible<PathBuf> {
    let hash = text(lib, "sha256").map_err(|_| "请先同步含器件的自有库")?;
    check_hash(hash)?;
    let parent = home.join("bodies");
    directory(&parent)?;
    Ok(parent.join(hash))
}

fn check_hash(hash: &str) -> Fallible<()> {
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    {
        return Err("无效的 STEP 或库 SHA-256".into());
    }
    Ok(())
}

fn read(path: &Path) -> Fallible<Vec<u8>> {
    if regular(path)?.is_none_or(|m| m.len() > MAX_BYTES) {
        return Err(format!("找不到文件或超出 256 MiB 限制 {}", path.display()));
    }
    fs::read(path).map_err(disk)
}

fn current(dir: &Path, lib: &Value) -> Fallible<Value> {
    let path = dir.join("current.json");
    if !directory(dir)? || regular(&path)?.is_none() {
        return Ok(Value::Null);
    }
    let mut v: Value = serde_json::from_slice(&read(&path)?).map_err(disk)?;
    let check = v
        .as_object_mut()
        .and_then(|o| o.remove("index_sha256"))
        .ok_or("本机三维索引缺少摘要")?;
    if check != digest(&v)
        || v["library_sha256"] != lib["sha256"]
        || v["format"] != FORMAT
        || !v["items"].is_object()
    {
        return Err("本机三维索引校验失败".into());
    }
    check_hash(text(&v, "sha256")?)?;
    Ok(v)
}

pub(super) fn load(home: &Path, lib: &mut Value) -> Fallible<()> {
    if lib["sha256"].is_null() {
        return Ok(());
    }
    let dir = root(home, lib)?;
    let mut index = current(&dir, lib)?;
    if !index.is_null() {
        index["directory"] = json!(dir);
        lib["local_bodies"] = index;
    }
    Ok(())
}

pub(super) fn summary(lib: &Value) -> Value {
    let pack = &lib["local_bodies"];
    json!({"sha256":pack["sha256"],"total":pack["items"].as_object().map_or(0,serde_json::Map::len)})
}

fn only_keys(object: &Value, keys: &[&str]) -> Fallible<()> {
    for key in object.as_object().ok_or("缺少三维配准数据")?.keys() {
        if !keys.contains(&key.as_str()) {
            return Err(format!("不支持的三维属性 {key}"));
        }
    }
    Ok(())
}

// The official receipt still identifies the unchanged base part. This distinct
// digest covers the local transform, anchors and STEP content hash.
fn with_body(lib: &Value, raw: &Value, body: &Value) -> Fallible<Value> {
    if raw["manifest"]["facets"]["body"] != json!({"status":"missing"})
        || raw["resources"].get(STEP).is_some()
    {
        return Err("只允许为缺少三维资源的器件补充 STEP".into());
    }
    if body["status"] != "ready" || body["source"]["path"] != STEP || body["mount_side"] != "top" {
        return Err(format!("需要顶面配准的 STEP，资源路径须为 {STEP}"));
    }
    only_keys(
        body,
        &[
            "status",
            "source",
            "footprint_id",
            "coordinate_unit",
            "rotation_unit",
            "frame",
            "translation_xyz",
            "rotation_xyz",
            "rotation_order",
            "mount_side",
            "pin1_orientation",
            "contact_anchors",
            "registration_tolerance_mm",
            "quality",
        ],
    )?;
    only_keys(&body["source"], &["path", "sha256", "format", "provenance"])?;
    check_hash(text(&body["source"], "sha256")?)?;
    for anchor in super::rows(body, "contact_anchors") {
        only_keys(anchor, &["pad_id", "xyz_mm"])?;
    }
    native::check_claims(body)?;
    let mut b = bound(lib, raw);
    b["manifest"]["facets"]["body"] = body.clone();
    b["manifest"]["integrated_source"]["local_body_sha256"] = json!(digest(body));
    Ok(b)
}

pub(super) fn combined(lib: &Value, raw: &Value, body: &Value, step: String) -> Fallible<Value> {
    let mut b = with_body(lib, raw, body)?;
    b["resources"][STEP] = Value::String(step);
    native::check_resources(&b)?;
    Ok(b)
}

// An index is not a source of trust. Reconstruct the only permitted delta
// from the release itself. The caller checks the embedded STEP hash and
// registration with bundle_report, without reading the local STEP cache.
pub(super) fn matches(lib: &Value, raw: &Value, bundle: &Value, hash: &str) -> bool {
    let Some(id) = raw["manifest"]["id"].as_str() else {
        return false;
    };
    let local = &lib["local_bodies"]["items"][id];
    if local["model_key"] != hash || !bundle["resources"][STEP].is_string() {
        return false;
    }
    let Ok(mut expected) = with_body(lib, raw, &local["body"]) else {
        return false;
    };
    expected["resources"][STEP] = bundle["resources"][STEP].clone();
    &expected == bundle
}

pub(super) fn attach(lib: &Value, raw: &Value) -> Fallible<Value> {
    let pack = &lib["local_bodies"];
    let id = text(&raw["manifest"], "id")?;
    let Some(item) = pack["items"].get(id) else {
        return Ok(bound(lib, raw));
    };
    let body = &item["body"];
    let hash = text(&body["source"], "sha256")?;
    check_hash(hash)?;
    let dir = Path::new(text(pack, "directory")?);
    let bytes = read(&dir.join(format!("{hash}.step")))?;
    let b = combined(lib, raw, body, String::from_utf8(bytes).map_err(disk)?)?;
    if item["model_key"] != digest(&b) {
        return Err(format!("{id} 三维资源已变化，请重新预览"));
    }
    Ok(b)
}

fn write(path: &Path, bytes: &[u8]) -> Fallible<()> {
    let mut temp = NamedTempFile::new_in(path.parent().ok_or("目标路径无效")?).map_err(disk)?;
    temp.write_all(bytes).map_err(disk)?;
    temp.as_file().sync_all().map_err(disk)?;
    temp.persist(path).map_err(disk)?;
    Ok(())
}

fn validate(lib: &Value, pack: &Pack) -> Fallible<Value> {
    if pack.format != FORMAT || pack.library_sha256 != lib["sha256"] || pack.items.is_empty() {
        return Err("三维补充包为空、版本不支持或与当前自有库指纹不符".into());
    }
    let mut items = json!({});
    for item in &pack.items {
        let id = &item.part_id;
        if items.get(id).is_some() {
            return Err(format!("三维补充包有重复的器件 {id}"));
        }
        let (raw, _) = super::indexed::resolve(lib, id)?;
        let b = combined(lib, &raw, &item.body, item.step.clone())
            .map_err(|e| format!("{id} · {e}"))?;
        let key = digest(&b);
        if let Some(e) = super::indexed::entry(lib, id)
            && e["body_mode"] == "supplement"
            && e["model_key"] != key
        {
            return Err(format!("{id} 本机补充不能替换正式发布的三维资源"));
        }
        items[id] = json!({"model_key":key,"body":item.body});
    }
    Ok(items)
}

pub(super) fn request(home: &Path, lib: &Value, p: &Value) -> Fallible<Value> {
    let flag = |key: &str, default| {
        p.get(key).map_or(Ok(default), |v| {
            v.as_bool().ok_or_else(|| format!("{key} 需要布尔值"))
        })
    };
    let preview = flag("preview", true)?;
    let remove = flag("remove", false)?;
    let dir = root(home, lib)?;
    let _guard = if preview {
        None
    } else {
        Some(writer_lock(&dir)?)
    };
    let old = current(&dir, lib)?;
    let prior = old["sha256"].as_str().unwrap_or("none");
    let mut result = json!({"preview":preview,"library_sha256":lib["sha256"],"current_sha256":prior,"remove":remove});
    let pointer = dir.join("current.json");
    if !preview && p["expected_current"] != prior {
        return Err("本机三维补充包已变化，请重新预览".into());
    }
    if remove || p.get("path").is_none() {
        if p.get("path").is_some() || (!preview && !remove) {
            return Err("指定 path 或 remove 其一".into());
        }
        if !preview {
            if old.is_null() || p["expected_sha256"] != prior {
                return Err("待移除的三维补充包不匹配".into());
            }
            fs::remove_file(pointer).map_err(disk)?;
        }
        result["sha256"] = old["sha256"].clone();
        result["total"] = json!(old["items"].as_object().map_or(0, serde_json::Map::len));
        return Ok(result);
    }
    let bytes = read(Path::new(text(p, "path")?))?;
    let hash = sha(&bytes);
    if !preview && p["expected_sha256"] != hash {
        return Err("三维补充包在预览后已变化".into());
    }
    let pack: Pack = serde_json::from_slice(&bytes).map_err(disk)?;
    drop(bytes);
    let items = validate(lib, &pack)?;
    if !preview {
        for entry in &pack.items {
            let step_hash = text(&entry.body["source"], "sha256")?;
            check_hash(step_hash)?;
            let path = dir.join(format!("{step_hash}.step"));
            if regular(&path)?.is_none() || read(&path)? != entry.step.as_bytes() {
                write(&path, entry.step.as_bytes())?;
            }
        }
        let mut index =
            json!({"format":FORMAT,"library_sha256":lib["sha256"],"sha256":hash,"items":items});
        index["index_sha256"] = json!(digest(&index));
        write(&pointer, &serde_json::to_vec(&index).map_err(disk)?)?;
    }
    result["total"] = json!(pack.items.len());
    result["sha256"] = json!(hash);
    result["installed"] = json!(!preview);
    Ok(result)
}

#[cfg(test)]
mod tests;
