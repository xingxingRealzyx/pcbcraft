//! Move an unbound native component between candidate libraries. A receipt
//! describes the bytes read here. It cannot grant placement or review rights.
use super::{Fallible, Value, builder, catalog, digest, json, managed, origin, rows, text};
use crate::design::{exchange, storage};
use crate::library::{FACETS, bundle_geometry, bundle_report};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, fs, path::Path};

const FORMAT: &str = "pcbcraft.part/1";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    format: String,
    bundle: Value,
    bundle_sha256: String,
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn single(bytes: &[u8]) -> Fallible<Value> {
    let file: Document =
        serde_json::from_slice(bytes).map_err(|e| format!("无效的 PcbPart：{e}"))?;
    if file.format != FORMAT || file.bundle_sha256 != digest(&file.bundle) {
        return Err("PcbPart 版本不支持或器件内容与 SHA-256 不一致".into());
    }
    Ok(file.bundle)
}

fn select(bytes: &[u8], id: &str) -> Fallible<Value> {
    let mut file: storage::DesignFile =
        serde_json::from_slice(bytes).map_err(|e| format!("无效的 IntLib：{e}"))?;
    file.check()?;
    if file.kind != "intlib" {
        return Err("请选择 PCBCraft 原生 IntLib".into());
    }
    // Validate the actual component table, including duplicate IDs. Never
    // resolve the original source documents or trust a stored index.
    managed::validation(&file.data)?;
    file.data["bundles"]
        .as_array_mut()
        .and_then(|list| list.iter_mut().find(|b| b["manifest"]["id"] == id))
        .map(Value::take)
        .ok_or_else(|| format!("IntLib 中找不到器件 {id}"))
}

fn check_pad(pad: &Value) -> Fallible<()> {
    let nm = exchange::nm;
    let id = text(pad, "id")?;
    let (width, height) = (nm(&pad["size_mm"][0])?, nm(&pad["size_mm"][1])?);
    nm(&pad["xy_mm"][0])?;
    nm(&pad["xy_mm"][1])?;
    if width <= 0
        || height <= 0
        || !matches!(
            pad["shape"].as_str(),
            Some(
                "rect"
                    | "rectangle"
                    | "roundrect"
                    | "circle"
                    | "round"
                    | "oval"
                    | "oblong"
                    | "polygon"
            )
        )
        || (matches!(pad["shape"].as_str(), Some("circle" | "round")) && width != height)
        || pad.get("number").is_some_and(|v| !v.is_string())
        || pad.get("solder_paste_margin_ratio").is_some()
        || !matches!(
            pad["layer"].as_str(),
            Some("top_copper" | "bottom_copper" | "Top Layer" | "Bottom Layer" | "F.Cu" | "B.Cu")
        )
        || pad.get("rotation").is_some_and(|v| !v.is_i64())
        || pad
            .get("roundrect_rratio")
            .is_some_and(|v| v.as_u64().is_none_or(|r| r > 500_000))
        || ["paste", "mask"]
            .iter()
            .any(|k| pad.get(*k).is_some_and(|v| !v.is_boolean()))
    {
        return Err(format!("焊盘 {id} 的尺寸、层或几何不受支持"));
    }
    for key in ["solder_mask_margin", "solder_paste_margin"] {
        if let Some(value) = pad.get(key) {
            let margin = value
                .as_i64()
                .ok_or_else(|| format!("焊盘 {id} 的 {key} 需要整数纳米"))?;
            // Match the positive 4.6 metric aperture range used by CAM.
            if margin.unsigned_abs() >= 10_000_000_000
                || [width, height].into_iter().any(|size| {
                    !(1..10_000_000_000).contains(&(i128::from(size) + 2 * i128::from(margin)))
                })
            {
                return Err(format!("焊盘 {id} 的 {key} 使开窗消失或超出制造坐标范围"));
            }
        }
    }
    let hole = |k: &str| pad.get(k).map(nm).transpose();
    let (d, dx, dy) = (hole("drill_mm")?, hole("drill_x_mm")?, hole("drill_y_mm")?);
    let valid = match pad["mount"].as_str() {
        Some("smd") => d.is_none() && dx.is_none() && dy.is_none(),
        Some("thru_hole" | "np_thru_hole") => d.is_some_and(|d| {
            let (x, y) = (dx.unwrap_or(d), dy.unwrap_or(d));
            d > 0 && d == x.min(y) && x <= width && y <= height && dx.is_some() == dy.is_some()
        }),
        _ => false,
    };
    if !valid || (pad["mount"] == "np_thru_hole") != (pad["number"] == "") {
        return Err(format!("焊盘 {id} 的安装方式、编号或孔径无效"));
    }
    Ok(())
}

// The common library validator checks identity, units, finite coordinates,
// dimensions, complete pin mapping, STEP registration and CSV references.
// Also check that the schematic and PCB can represent that data in nm.
fn check_geometry(bundle: &Value) -> Fallible<()> {
    let symbol = bundle_geometry(bundle, "symbol")?;
    exchange::instance_pins(&symbol)?;
    let bounds = &symbol["body"]["bounds_xy"];
    let land = bundle_geometry(bundle, "land")?;
    origin::check_polarity(&bundle["manifest"]["part"]["origin"], &land)?;
    for i in 0..2 {
        if exchange::nm(&bounds[i])? >= exchange::nm(&bounds[i + 2])?
            || exchange::nm(&land["outline_size_mm"][i])? <= 0
        {
            return Err("器件边界小于纳米精度".into());
        }
    }
    for pad in rows(&land, "pads") {
        check_pad(pad)?;
    }
    let mut mapped = BTreeSet::new();
    for pair in rows(&bundle["manifest"]["facets"]["land"], "pin_pad_map") {
        if !mapped.insert(text(pair, "land_pad")?) {
            return Err("同一物理焊盘不能映射到多个引脚".into());
        }
    }
    Ok(())
}

pub(super) fn check_diagnostics(report: &Value) -> Fallible<()> {
    for d in rows(report, "diagnostics") {
        if d["code"] != "FACET_MISSING"
            || !matches!(d["facet"].as_str(), Some("body" | "time" | "freq"))
        {
            return Err(format!("原生器件资源校验失败：{d}"));
        }
    }
    Ok(())
}

pub(super) fn check_resources(bundle: &Value) -> Fallible<()> {
    check_diagnostics(&bundle_report(bundle))?;
    check_inventory(bundle)
}

fn check_inventory(bundle: &Value) -> Fallible<()> {
    let facets = &bundle["manifest"]["facets"];
    let mut paths = BTreeSet::new();
    for (key, facet) in facets.as_object().ok_or("缺少器件模型表")? {
        if !FACETS.contains(&key.as_str()) {
            return Err(format!("未知器件模型 {key}"));
        }
        if facet == &json!({"status":"missing"}) {
            continue;
        }
        let path = text(&facet["source"], "path")?;
        if facet["status"] != "ready"
            || path.chars().any(char::is_control)
            || path.split('/').any(|s| matches!(s, "" | "." | ".."))
        {
            return Err(format!("无效的 {key} 模型状态或资源路径"));
        }
        paths.insert(path);
    }
    if bundle["resources"]
        .as_object()
        .is_none_or(|r| r.len() != paths.len())
        || !(bundle["resource_errors"].is_null() || bundle["resource_errors"] == json!({}))
    {
        return Err("器件资源缺失、未被引用或存在读取错误".into());
    }
    check_geometry(bundle)
}

pub(super) fn check_claims(value: &Value) -> Fallible<()> {
    if let Some(obj) = value.as_object() {
        for (k, v) in obj {
            if matches!(
                k.as_str(),
                "integrated_source"
                    | "integrated"
                    | "baseline"
                    | "reviewed"
                    | "approved"
                    | "trusted"
                    | "original_kind"
                    | "library_sha256"
                    | "component_sha256"
            ) || (k == "kind" && v == "integrated")
                || (k == "status"
                    && !matches!(v.as_str(), Some("unreviewed" | "ready" | "missing")))
            {
                return Err(format!("原生器件不能声明集成或审核状态 {k}"));
            }
            check_claims(v)?;
        }
    }
    if let Some(list) = value.as_array() {
        for child in list {
            check_claims(child)?;
        }
    }
    Ok(())
}

pub(super) fn fingerprint(value: &Value) -> Fallible<&str> {
    digest_field(value, "source_sha256")
}

fn digest_field<'a>(value: &'a Value, key: &str) -> Fallible<&'a str> {
    let hash = text(value, key)?;
    if hash.len() != 64
        || !hash
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    {
        return Err("来源文件 SHA-256 格式无效".into());
    }
    Ok(hash)
}

fn check_archive(initial: &Value) -> Fallible<()> {
    let symbol = &initial["inputs"]["symbol"];
    let land = &initial["inputs"]["land"];
    if ![symbol, land].iter().any(|input| {
        ["member_path", "member_sha256", "device_id"]
            .iter()
            .any(|k| input.get(*k).is_some())
            || input["source_file"]
                .as_str()
                .is_some_and(|s| s.to_ascii_lowercase().ends_with(".elibz"))
    }) {
        return Ok(());
    }
    if initial["format"] != "easyeda-pro"
        || symbol["source_file"] != land["source_file"]
        || symbol["source_sha256"] != land["source_sha256"]
        || symbol.get("device_id") != land.get("device_id")
        || symbol.get("device_id").is_some_and(|v| {
            v.as_str()
                .is_none_or(|s| s.is_empty() || s.chars().any(char::is_control))
        })
        || !text(symbol, "source_file")?
            .to_ascii_lowercase()
            .ends_with(".elibz")
    {
        return Err("符号与封装的归档来源不一致".into());
    }
    for (input, extension) in [(symbol, ".esym"), (land, ".efoo")] {
        let path = text(input, "member_path")?;
        super::archive::check_name(path)?;
        if !path.to_ascii_lowercase().ends_with(extension) {
            return Err("归档来源成员格式错误".into());
        }
        digest_field(input, "member_sha256")?;
    }
    Ok(())
}

fn check_import(bundle: &Value, initial: &Value) -> Fallible<()> {
    check_archive(initial)?;
    let mut claim = initial.clone();
    let fields = claim.as_object_mut().ok_or("来源字段无效")?;
    fields.remove("inputs");
    if fields
        .remove("format")
        .is_some_and(|v| v != "kicad" && v != "easyeda" && v != "easyeda-pro")
    {
        return Err("不支持的历史来源格式".into());
    }
    // A plain import with no user declaration has no library ID or revision.
    if fields.len() > 1 {
        let normalized = origin::declaration(&json!({"origin":claim}))?;
        if normalized["lcsc"] != initial["lcsc"] {
            return Err("原生器件的立创商城料号包含多余空白".into());
        }
    }
    for key in ["symbol", "land"] {
        let input = &initial["inputs"][key];
        if input.is_null() {
            continue;
        }
        let hash = fingerprint(input)?;
        if let Some(template) = input.get("builtin_id") {
            let model = template
                .as_str()
                .and_then(catalog::find)
                .ok_or("未知的封装模板")?;
            if hash != digest(&model.land) || bundle_geometry(bundle, "land")? != model.land {
                return Err("声明的模板封装与器件不一致".into());
            }
        }
    }
    Ok(())
}

fn check_origin(bundle: &Value) -> Fallible<()> {
    let m = &bundle["manifest"];
    let part = &m["part"];
    if !part.is_null() && !part.is_object() {
        return Err("器件属性必须是对象".into());
    }
    let Some(declared) = part.get("origin") else {
        return Ok(());
    };
    let initial = if declared["kind"] == "native" {
        let input = &declared["inputs"]["symbol"];
        let name = text(input, "source_file")?;
        let hash = fingerprint(input)?;
        if name.contains(['/', '\\'])
            || name.chars().any(char::is_control)
            || &receipt(m, name, hash) != declared
        {
            return Err("无效的原生来源声明".into());
        }
        let Some(previous) = declared.get("previous") else {
            return Ok(());
        };
        previous
    } else {
        declared
    };
    match initial["kind"].as_str() {
        Some("builtin") => {
            // Compare the complete sealed template including the original
            // record. A local part ID may differ from its template ID.
            let mut expected = builder::candidate(
                &json!({"part_id":m["id"],"template_id":text(initial,"part_id")?}),
            )?;
            if &expected["manifest"]["part"]["origin"] != initial {
                return Err("内置模板来源声明不符".into());
            }
            expected["manifest"]["part"]["origin"] = declared.clone();
            if &expected != bundle {
                return Err("器件内容与声明的内置模板不符".into());
            }
        }
        Some("generated" | "imported") => check_import(bundle, initial)?,
        _ => return Err("不允许声明此器件来源或审核身份".into()),
    }
    Ok(())
}

pub(super) fn validate(bundle: &Value, id: &str) -> Fallible<()> {
    check_diagnostics(&bundle_report(bundle))?;
    validate_after_report(bundle, id)
}

// Only for bundles whose full facet diagnostics have already been checked.
pub(super) fn validate_after_report(bundle: &Value, id: &str) -> Fallible<()> {
    if id != id.trim() || id.chars().any(char::is_control) || bundle["manifest"]["id"] != id {
        return Err(format!("器件 ID 与 {id} 不一致"));
    }
    if bundle.as_object().is_none_or(|obj| {
        obj.keys()
            .any(|k| !matches!(k.as_str(), "manifest" | "resources" | "resource_errors"))
    }) {
        return Err("原生器件包包含未知字段".into());
    }
    check_claims(&bundle["manifest"])?;
    check_origin(bundle)?;
    check_inventory(bundle)?;
    super::reference::validate(bundle)
}

fn receipt(m: &Value, name: &str, hash: &str) -> Value {
    let mut current = json!({"kind":"native","format":"pcbcraft","library_id":name,"revision":&hash[..12],"inputs":{}});
    for key in FACETS {
        let facet = &m["facets"][key];
        if facet["status"] == "ready" {
            current["inputs"][key] = json!({"source_file":name,"source_sha256":hash,"provenance":facet["source"]["provenance"]});
        }
    }
    let prior = &m["part"]["origin"];
    // Retain the initial attribution once. Never inherit an import receipt as
    // proof of this input or grow the manifest on repeated round trips.
    let initial = if prior["kind"] == "native" {
        &prior["previous"]
    } else {
        prior
    };
    if !initial.is_null() {
        for k in [
            "category",
            "manufacturer",
            "mpn",
            "lcsc",
            "notes",
            "evidence",
        ] {
            if let Some(s) = initial[k].as_str() {
                current[k] = json!(s);
            }
        }
        if let Some(assembly) = initial.get("assembly") {
            current["assembly"] = assembly.clone();
        }
        current["previous"] = initial.clone();
    }
    current
}

pub(super) fn load(item: &Value) -> Fallible<Value> {
    if [
        "origin",
        "mapping",
        "template_id",
        "symbol_path",
        "footprint_path",
        "footprint_part_id",
        "symbol_name",
        "name",
        "value",
        "prefix",
    ]
    .iter()
    .any(|key| item.get(*key).is_some())
    {
        return Err("原生器件不能覆盖来源、名称或引脚映射".into());
    }
    let path = Path::new(text(item, "path")?);
    let id = text(item, "part_id")?;
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.contains('\\') && !s.chars().any(char::is_control))
        .ok_or("无效的器件来源文件名")?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default();
    if !ext.eq_ignore_ascii_case("PcbPart") && !ext.eq_ignore_ascii_case("IntLib") {
        return Err("请选择 .PcbPart 或 .IntLib 文件".into());
    }
    if !path
        .symlink_metadata()
        .map_err(|e| e.to_string())?
        .is_file()
    {
        return Err("需要普通原生器件文件".into());
    }
    let bytes = fs::read(path).map_err(|e| format!("读取 {} 失败：{e}", path.display()))?;
    let mut bundle = if ext.eq_ignore_ascii_case("PcbPart") {
        single(&bytes)?
    } else {
        select(&bytes, id)?
    };
    validate(&bundle, id)?;
    bundle["manifest"]["part"]["origin"] = receipt(&bundle["manifest"], name, &sha(&bytes));
    Ok(bundle)
}

pub(super) fn export(p: &Value, bundle: &Value) -> Fallible<Value> {
    let path = Path::new(text(p, "path")?);
    let id = text(p, "part_id")?;
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("PcbPart"))
    {
        return Err("原生器件输出文件需为 .PcbPart".into());
    }
    validate(bundle, id)?;
    let hash = digest(bundle);
    let bytes =
        serde_json::to_vec_pretty(&json!({"format":FORMAT,"bundle":bundle,"bundle_sha256":hash}))
            .map_err(|e| e.to_string())?;
    storage::persist_bytes(path, &bytes, None)?;
    Ok(
        json!({"format":FORMAT,"part_id":id,"path":path,"sha256":sha(&bytes),"bytes":bytes.len(),"bundle_sha256":hash}),
    )
}

#[cfg(test)]
mod tests;
