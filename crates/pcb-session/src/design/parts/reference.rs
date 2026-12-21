//! Read only an explicit local drawing transcription or a sibling of the
//! selected part. Never resolve paths/URLs from imported metadata.
use super::{Fallible, Value, land_review, managed, read_part, text};
use std::{fs::File, io::Read, path::Path};

fn load(path: &Path) -> Fallible<Value> {
    const LIMIT: u64 = 2 * 1024 * 1024;
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("json"))
    {
        return Err("原厂封装尺寸表需要 JSON 文件".into());
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("读取原厂封装尺寸表失败：{e}"))?;
    if bytes.len() as u64 > LIMIT {
        return Err("原厂封装尺寸表不能超过 2 MiB".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("无效的原厂封装尺寸表：{e}"))
}

fn sibling(item: &Value) -> Option<std::path::PathBuf> {
    let path = Path::new(
        ["path", "footprint_path", "symbol_path"]
            .iter()
            .find_map(|key| item[*key].as_str())?,
    );
    // A multi-part container has no unique drawing for this name.
    if ["IntLib", "elibz"].iter().any(|ext| {
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(ext))
    }) {
        return None;
    }
    Some(path.with_extension("land.json"))
}

pub(super) fn attach(bundle: &mut Value, item: &Value) -> Fallible<()> {
    let explicit = item
        .get("land_reference_path")
        .map(|_| text(item, "land_reference_path").map(Path::new))
        .transpose()?;
    let adjacent = sibling(item);
    let part = &mut bundle["manifest"]["part"];
    for path in [adjacent.as_deref(), explicit].into_iter().flatten() {
        if managed::regular(path)?.is_none() {
            if Some(path) == explicit {
                return Err("找不到指定的原厂封装尺寸表".into());
            }
            continue;
        }
        let reference = load(path)?;
        if !reference.is_object() {
            return Err("原厂封装尺寸表须为对象".into());
        }
        if part.get("land_reference").is_some_and(|r| *r != reference) {
            return Err("内嵌、同名或指定的原厂尺寸表冲突，请先核对修订".into());
        }
        // The model digest covers the reference itself. A changed or
        // removed file invalidates the preview even if the pads didn't move.
        part["land_reference"] = reference;
    }
    Ok(())
}

pub(super) fn report(bundle: &Value) -> Fallible<Value> {
    let part = read_part(bundle)?;
    let reference = &bundle["manifest"]["part"]["land_reference"];
    land_review::compare(&part, reference)
}

// Never trust an embedded conclusion. Recheck the actual sealed geometry
// during build and installation, including for third-party native archives.
pub(super) fn validate(bundle: &Value) -> Fallible<()> {
    if let Some(reference) = bundle["manifest"]["part"].get("land_reference") {
        if !reference.is_object() {
            return Err("原厂封装尺寸表须为对象".into());
        }
        let review = report(bundle)?;
        if review["status"] == "review" && review["blocking"] != false {
            let index = review["blocking_finding"].as_u64().unwrap_or(0) as usize;
            return Err(format!(
                "{} 原厂封装尺寸待复核（{} 项差异）{}",
                text(&bundle["manifest"], "id")?,
                super::rows(&review, "findings").count(),
                review["findings"][index]["message"]
                    .as_str()
                    .unwrap_or_default()
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
