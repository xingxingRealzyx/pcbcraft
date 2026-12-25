//! Small, pinned index for the managed Git channel. Listing and checking the
//! identity of placed models never fetch a part or open the STEP cache.
use super::{
    Fallible, Value, bodies, bound, digest, github, json, managed, native, origin, raw_part,
    read_part, rows, text,
};
use std::{borrow::Cow, collections::BTreeSet, path::Path};

const FORMAT: &str = "pcbcraft.catalog/1";
const STEP: &str = "resources/body.step";
pub(super) const MAX_BYTES: u64 = 96 * 1024 * 1024;

fn hash<'a>(value: &'a Value, key: &str) -> Fallible<&'a str> {
    let s = text(value, key)?;
    if !github::valid_hash(s, 64) {
        return Err(format!("分件库 {key} 指纹无效"));
    }
    Ok(s)
}

pub(super) fn parse(
    bytes: &[u8],
    expected: &str,
    revision: u64,
    base: &str,
    root: &Path,
) -> Fallible<Value> {
    if bytes.len() as u64 > MAX_BYTES || managed::sha(bytes) != expected {
        return Err("器件索引与发布摘要不符".into());
    }
    let index: Value = serde_json::from_slice(bytes).map_err(managed::disk)?;
    let name = text(&index, "library_id")?;
    if index["format"] != FORMAT
        || index["revision"] != revision
        || index["library_sha256"] != base
        || !github::valid_hash(base, 64)
        || name != "PCBCraft"
        || index["parts"].as_array().is_none_or(Vec::is_empty)
    {
        return Err("分件索引与器件库版本不符".into());
    }
    let mut ids = BTreeSet::new();
    let mut hashes = Vec::new();
    for entry in rows(&index, "parts") {
        let row = &entry["summary"];
        let id = text(row, "part_id")?;
        if id.trim() != id
            || id.chars().any(char::is_control)
            || !ids.insert(id.to_ascii_lowercase())
            || row["builtin"] != false
            || !row["pin_count"].is_u64()
            || !row["pad_count"].is_u64()
            || ["name", "value", "prefix", "symbol_kind", "footprint"]
                .iter()
                .any(|k| !row[*k].is_string())
        {
            return Err(format!("器件索引重复或摘要无效 {id}"));
        }
        if let Some(folder) = row.get("category") {
            origin::category(folder)?;
        }
        if let Some(placement) = row.get("assembly") {
            origin::validate_placement(placement, true)?;
        }
        hashes.push(hash(entry, "part_sha256")?);
        let same = hash(entry, "model_key")? == hash(entry, "base_model_key")?;
        match entry["body_mode"].as_str() {
            Some("missing") if same && entry.get("step_sha256") == Some(&Value::Null) => (),
            Some("embedded") if same => {
                hash(entry, "step_sha256")?;
            }
            Some("supplement") if !same => {
                hash(entry, "step_sha256")?;
            }
            _ => return Err(format!("三维资源索引无效 {id}")),
        }
    }
    // Bind the release identity to the exact part files, independent of
    // catalog ordering, release metadata and bound model keys.
    hashes.sort_unstable();
    if hashes.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err("分件索引中不同器件共用了相同的分件文件".into());
    }
    let content = format!("pcbcraft.catalog-content/1\n{}\n", hashes.join("\n"));
    if managed::sha(content.as_bytes()) != base || index["data_sha256"] != base {
        return Err("器件内容指纹与发布摘要不符".into());
    }
    let mut lib = json!({"library_id":name,"revision":&base[..12],"sha256":base,
        "cache_root":root,"data_sha256":base});
    lib["catalog"] = index;
    Ok(lib)
}

pub(super) fn entry<'a>(lib: &'a Value, id: &str) -> Option<&'a Value> {
    rows(&lib["catalog"], "parts").find(|e| e["summary"]["part_id"] == id)
}

fn verify(bytes: Vec<u8>, key: &str) -> Fallible<Vec<u8>> {
    if managed::sha(&bytes) != key {
        return Err(format!("分件库内容与摘要不符 {key}"));
    }
    Ok(bytes)
}

fn step(lib: &Value, key: &str) -> Fallible<Vec<u8>> {
    github::object(lib, &format!("steps/{key}.step"))
}

pub(super) fn resolve<'a>(lib: &'a Value, id: &str) -> Fallible<(Cow<'a, Value>, Option<Value>)> {
    let Some(e) = entry(lib, id) else {
        return Ok((Cow::Borrowed(raw_part(lib, id)?), None));
    };
    let mut supplement = None;
    let key = hash(e, "part_sha256")?;
    let bytes = verify(github::object(lib, &format!("parts/{key}.json"))?, key)?;
    let mut file: Value = serde_json::from_slice(&bytes).map_err(managed::disk)?;
    if file["format"] != "pcbcraft.catalog-part/1"
        || file["bundle"]["resources"].get(STEP).is_some()
        || file.get("supplement").is_none()
        || !file["bundle"].is_object()
    {
        return Err(format!("分件格式无效 {id}"));
    }
    let mut raw = file["bundle"].take();
    let body = &raw["manifest"]["facets"]["body"];
    let extra = file["supplement"].take();
    let missing = body == &json!({"status":"missing"});
    match text(e, "body_mode")? {
        "embedded"
            if extra.is_null()
                && body["source"]["sha256"] == e["step_sha256"]
                && body["source"]["path"] == STEP =>
        {
            let key = hash(e, "step_sha256")?;
            raw["resources"][STEP] = Value::String(
                String::from_utf8(verify(step(lib, key)?, key)?).map_err(managed::disk)?,
            );
        }
        "supplement"
            if missing
                && extra["source"]["sha256"] == e["step_sha256"]
                && extra["source"]["path"] == STEP =>
        {
            supplement = Some(extra);
        }
        "missing" if missing && extra.is_null() => (),
        _ => return Err(format!("分件与三维索引不符 {id}")),
    }
    native::validate(&raw, id)?;
    if read_part(&raw)?.summary() != e["summary"]
        || digest(&bound(lib, &raw)) != e["base_model_key"]
    {
        return Err(format!("分件与发布索引不符 {id}"));
    }
    Ok((Cow::Owned(raw), supplement))
}

pub(super) fn attach(lib: &Value, raw: &Value, extra: Option<Value>) -> Fallible<Value> {
    let id = text(&raw["manifest"], "id")?;
    let Some(e) = entry(lib, id).filter(|e| e["body_mode"] == "supplement") else {
        return bodies::attach(lib, raw);
    };
    if lib["local_bodies"]["items"][id]["model_key"] == e["model_key"]
        && let Ok(bundle) = bodies::attach(lib, raw)
    {
        return Ok(bundle);
    }
    let body = extra.ok_or_else(|| format!("缺少 {id} 的已发布三维资源，请联网重新选取"))?;
    let key = hash(&body["source"], "sha256")?;
    let bytes = verify(step(lib, key)?, key)?;
    let bundle = bodies::combined(
        lib,
        raw,
        &body,
        String::from_utf8(bytes).map_err(managed::disk)?,
    )?;
    if e["model_key"] != digest(&bundle) {
        return Err(format!("分件三维配准与发布索引不符 {id}"));
    }
    Ok(bundle)
}

// Both pre-supplement and complete projects can reference the same release.
// Compare the exact bound model and its pin without contacting the registry.
pub(super) fn compare(lib: &Value, e: &Value, bundle: &Value, hash: &str, out: &mut Value) -> bool {
    let manifest = &bundle["manifest"];
    let integrated = &manifest["integrated_source"];
    let supplied = e["body_mode"] == "supplement" && e["model_key"] == hash;
    let local = !supplied && matches_local(lib, e, bundle, hash);
    if supplied || local {
        out["local_body_sha256"] = manifest["facets"]["body"]["source"]["sha256"].clone();
    }
    let matches = integrated["source_sha256"] == lib["sha256"]
        && integrated["library_id"] == lib["library_id"]
        && integrated["revision"] == lib["revision"]
        && (e["base_model_key"] == hash || supplied || local);
    out["expected_model_key"] = if matches {
        json!(hash)
    } else {
        e["model_key"].clone()
    };
    matches
}

// Reconstruct the original base before accepting a machine-local override.
// A mutable local index alone must never authorize a change to the footprint.
fn matches_local(lib: &Value, entry: &Value, bundle: &Value, key: &str) -> bool {
    let id = entry["summary"]["part_id"].as_str().unwrap_or_default();
    if lib["local_bodies"]["items"][id]["model_key"] != key || entry["body_mode"] == "embedded" {
        return false;
    }
    let mut raw = bundle.clone();
    let Some(m) = raw["manifest"].as_object_mut() else {
        return false;
    };
    m.remove("integrated_source");
    let Some(resources) = raw["resources"].as_object_mut() else {
        return false;
    };
    resources.remove(STEP);
    raw["manifest"]["facets"]["body"] = json!({"status":"missing"});
    digest(&bound(lib, &raw)) == entry["base_model_key"] && bodies::matches(lib, &raw, bundle, key)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::design::parts) fn fixture() -> (Value, Value, Vec<u8>) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("Only.IntLib");
        super::super::builder::build(&json!({"library_id":"PCBCraft","path":path,
            "items":[{"part_id":"RES","template_id":"R_0603"}]}))
        .unwrap();
        let bytes = std::fs::read(path).unwrap();
        let mut lib = managed::embedded(&bytes, &managed::sha(&bytes)).unwrap();
        let part = serde_json::to_vec(&json!({"format":"pcbcraft.catalog-part/1",
            "bundle":lib["bundles"][0],"supplement":null}))
        .unwrap();
        let hash = managed::sha(&part);
        let base = managed::sha(format!("pcbcraft.catalog-content/1\n{hash}\n").as_bytes());
        lib["sha256"] = json!(base);
        lib["revision"] = json!(&base[..12]);
        let raw = &lib["bundles"][0];
        let selected = bound(&lib, raw);
        let key = digest(&selected);
        let summary = read_part(raw).unwrap().summary();
        (
            json!({"format":FORMAT,"library_id":"PCBCraft","revision":4,"library_sha256":base,
            "data_sha256":base,"parts":[{"summary":summary,"base_model_key":key,
                "model_key":key,"body_mode":"missing","step_sha256":null,"part_sha256":hash}]}),
            selected,
            part,
        )
    }

    fn read(index: &Value) -> Fallible<Value> {
        let bytes = serde_json::to_vec(index).unwrap();
        parse(
            &bytes,
            &managed::sha(&bytes),
            4,
            index["library_sha256"].as_str().unwrap(),
            Path::new("unavailable"),
        )
    }

    #[test]
    fn offline_list_and_audit_match_native_keys_without_git_or_snapshot() {
        let (index, mut bundle, _) = fixture();
        let mut lib = read(&index).unwrap();
        let filtered = super::super::list(&lib, &json!({"query":"res"})).unwrap();
        assert_eq!(filtered["items"][0], index["parts"][0]["summary"]);
        assert_eq!(lib["data_sha256"], index["data_sha256"]);
        let mut info = json!({});
        origin::describe(&mut info, &bundle, &lib);
        assert_eq!(info["origin"]["baseline"], true);
        bundle["manifest"]["name"] = json!("changed");
        origin::describe(&mut info, &bundle, &lib);
        assert_eq!(info["origin"]["reason"], "baseline_mismatch");
        lib["catalog"]["parts"][0]["base_model_key"] = json!(digest(&bundle));
        lib["sha256"] = json!("0".repeat(64));
        origin::describe(&mut info, &bundle, &lib);
        assert_eq!(info["origin"]["baseline"], false);
    }

    #[test]
    fn content_identity_depends_on_sorted_distinct_part_files() {
        let (mut index, _, _) = fixture();
        let mut other = index["parts"][0].clone();
        other["summary"]["part_id"] = json!("OTHER");
        other["part_sha256"] = json!("0".repeat(64));
        index["parts"].as_array_mut().unwrap().push(other);
        assert!(read(&index).is_err());
        let first = index["parts"][0]["part_sha256"].as_str().unwrap();
        let fingerprint = managed::sha(
            format!("pcbcraft.catalog-content/1\n{}\n{first}\n", "0".repeat(64)).as_bytes(),
        );
        index["library_sha256"] = json!(fingerprint);
        index["data_sha256"] = json!(fingerprint);
        read(&index).unwrap();
        index["parts"].as_array_mut().unwrap().reverse();
        read(&index).unwrap();
        index["parts"][1]["part_sha256"] = json!("0".repeat(64));
        let duplicate = managed::sha(
            format!("pcbcraft.catalog-content/1\n{0}\n{0}\n", "0".repeat(64)).as_bytes(),
        );
        index["library_sha256"] = json!(duplicate);
        index["data_sha256"] = json!(duplicate);
        assert!(read(&index).is_err());
    }

    #[test]
    fn reject_invalid_pins_paths_body_modes_and_ambiguous_ids() {
        let (index, _, _) = fixture();
        let bytes = serde_json::to_vec(&index).unwrap();
        assert!(parse(&bytes, &"0".repeat(64), 4, &"a".repeat(64), Path::new(".")).is_err());
        for (pointer, value) in [
            ("/revision", json!(3)),
            ("/data_sha256", Value::Null),
            ("/data_sha256", json!("e".repeat(64))),
            ("/parts/0/part_sha256", json!("d".repeat(64))),
            ("/parts/0/part_sha256", json!("../other")),
            ("/parts/0/step_sha256", json!("1".repeat(64))),
            ("/parts/0/model_key", json!("f".repeat(64))),
            ("/parts/0/body_mode", json!("embedded")),
        ] {
            let mut broken = index.clone();
            *broken.pointer_mut(pointer).unwrap() = value;
            assert!(read(&broken).is_err(), "{pointer}");
        }
        let mut duplicate = index["parts"][0].clone();
        duplicate["summary"]["part_id"] = json!("res");
        let mut broken = index.clone();
        broken["parts"].as_array_mut().unwrap().push(duplicate);
        assert!(read(&broken).is_err());
    }
}
