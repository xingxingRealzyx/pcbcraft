//! Read-only physical placement snapshot for `ArrayCraft`. The board has no
//! recording channel order. Consumers must map references to WAV channels.
#[cfg(test)]
mod tests;

use super::{DesignSession, Document, geometry, parts, stackup, text};
use crate::library::Fallible;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

fn identity<'a>(v: &'a Value, key: &str) -> Fallible<&'a str> {
    let name = text(v, key)?;
    if name.trim() != name || name.chars().any(char::is_control) {
        return Err(format!("{key} 含有首尾空白或控制字符"));
    }
    Ok(name)
}

fn placement(fp: &Value, reference: &str, model_key: &str) -> Fallible<Value> {
    let coordinate = |field: &str| {
        fp[field]
            .as_i64()
            .ok_or_else(|| format!("{reference} 的封装原点 {field} 需要整数纳米"))
    };
    // Same right-handed frame as the 3D assembly. The consumer flips local
    // Y and Z on the bottom before applying the CCW rotation about +Z.
    // Keep the footprint origin, never an SMT pick-up point or a mesh center.
    let side = match geometry::layer_name(text(fp, "layer")?) {
        "F.Cu" => "top",
        "B.Cu" => "bottom",
        _ => return Err(format!("{reference} 的封装必须在顶面或底面")),
    };
    let rotation = fp
        .get("rotation")
        .map_or(Some(0), Value::as_i64)
        .ok_or_else(|| format!("{reference} 的封装旋转角必须为整数"))?
        .rem_euclid(360);
    Ok(json!({"reference":reference,"model_key":model_key,
        "origin_nm":[coordinate("x")?,coordinate("y")?],"side":side,"rotation_deg":rotation}))
}

pub(super) fn request(s: &DesignSession, doc: &Document, p: &Value) -> Fallible<Value> {
    let part_id = identity(p, "part_id")?;
    if p.as_object().is_some_and(|params| {
        params.keys().any(|key| {
            !matches!(
                key.as_str(),
                "part_id" | "document_id" | "expected_revision"
            )
        })
    }) {
        return Err("阵列贴装仅接受 part_id、document_id 和 expected_revision".into());
    }
    let data = &doc.file.data;
    if doc.file.kind != "pcb" || doc.kicad_source.is_some() || data["imported_kicad"] == true {
        return Err("阵列贴装需要原生 PCB".into());
    }
    let thickness = data["board_thickness_nm"]
        .as_i64()
        .ok_or("请在叠层中明确设置板厚 board_thickness_nm（整数纳米）")?;
    stackup::validate(data)?;
    let audit = parts::audit(s, doc)?;
    if let Some(error) = audit["library_error"].as_str() {
        return Err(format!("无法核验阵元库 · {error}"));
    }
    let library_sha = text(&audit["library"], "sha256").map_err(|_| "缺少已启用的自有器件库")?;
    let mut footprints = BTreeMap::new();
    for fp in data["objects"]
        .as_array()
        .ok_or("缺少板图对象")?
        .iter()
        .filter(|o| o["type"] == "footprint")
    {
        if footprints.insert(text(fp, "id")?, fp).is_some() {
            return Err("封装 ID 重复，无法核对阵元".into());
        }
    }
    let mut seen = BTreeSet::new();
    let mut placements = BTreeMap::new();
    let mut dnp = BTreeSet::new();
    let mut model = None;
    for item in audit["items"].as_array().ok_or("缺少器件溯源结果")? {
        let reference = identity(item, "reference")?;
        if !seen.insert(reference.to_ascii_uppercase()) {
            return Err(format!("重复位号 {reference}，无法确定录音通道"));
        }
        let origin = &item["origin"];
        let id = identity(origin, "part_id")
            .map_err(|_| format!("{reference} 未绑定可识别的库器件，无法确定阵元范围"))?;
        if id != part_id {
            continue;
        }
        let fp = footprints
            .get(text(item, "id")?)
            .ok_or("阵元缺少封装实例")?;
        if fp
            .get("dnp")
            .map_or(Some(false), Value::as_bool)
            .ok_or_else(|| format!("{reference} 的 dnp 需要布尔值"))?
        {
            dnp.insert(reference);
            continue;
        }
        if origin["baseline"] != true || origin["library_sha256"] != library_sha {
            return Err(format!("{reference} 的模型或焊盘未通过自有库基线核验"));
        }
        let mpn = identity(origin, "mpn").map_err(|_| format!("{reference} 缺少有效 MPN"))?;
        let key = text(item, "model_key")?;
        if model.is_some_and(|prev| prev != (mpn, key)) {
            return Err(format!("{part_id} 的已装实例型号或模型不一致"));
        }
        model = Some((mpn, key));
        placements.insert(reference, placement(fp, reference, key)?);
    }
    let (mpn, _) = model.ok_or_else(|| format!("板上没有已装的 {part_id}"))?;
    let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
    Ok(
        json!({"format":"pcbcraft.array-placements/1","board_sha256":format!("{:x}", Sha256::digest(bytes)),
        "revision":doc.file.revision,"thickness_nm":thickness,"library_sha256":library_sha,
        "library_revision":audit["library_revision"],"part_id":part_id,"mpn":mpn,
        "placements":placements.into_values().collect::<Vec<_>>(),"dnp":dnp}),
    )
}
