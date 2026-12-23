//! A reviewed rectangular array of one refilled native PCB. No document edits.
mod drawing;
mod layout;

use super::{DesignSession, Document, board, engineering, parts, stackup, storage, text};
pub(super) use layout::Layout;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

type Result<T> = std::result::Result<T, String>;
type Point = (i64, i64);
pub(super) type DrillMark = (i64, Point, Point);
const MM: i64 = 1_000_000;

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn make_files(doc: &Document, layout: &Layout, dir: &Path, manifest: &mut Value) -> Result<()> {
    let raw = tempfile::tempdir_in(dir.parent().ok_or("缺少暂存目录")?).map_err(error)?;
    let (cam, roles, marks) = board::panel_cam(&doc.file, layout, raw.path())?;
    let archive = dir.join("Panel-Gerber.zip");
    let (plots, _) = board::panel_pack(raw.path(), &archive, &roles, &cam["sha256"], false)?;
    let svg = drawing::drawing(layout, manifest, &cam, &marks)?;
    fs::write(dir.join("Panel.svg"), &svg).map_err(error)?;
    manifest["geometry"] = cam;
    manifest["plots"] = Value::Array(plots);
    manifest["artifacts"] = json!({
        "Panel.svg": sha(svg.as_bytes()),
        "Panel-Gerber.zip": sha(&fs::read(archive).map_err(error)?)
    });
    Ok(())
}

fn issue(code: &str, message: &str) -> Value {
    json!({"code":code,"message":message,"severity":"error"})
}

pub(super) fn request(session: &DesignSession, doc: &Document, p: &Value) -> Result<Value> {
    if doc.file.kind != "pcb"
        || doc.kicad_source.is_some()
        || doc.file.data["imported_kicad"] == true
    {
        return Err("拼板需要原生 PCB 文档".into());
    }
    for key in p.as_object().ok_or("拼板参数需要对象")?.keys() {
        if !matches!(
            key.as_str(),
            "document_id"
                | "expected_revision"
                | "preview"
                | "path"
                | "expected_fingerprint"
                | "rows"
                | "columns"
                | "gap"
                | "rail"
                | "bridge"
                | "drill"
                | "process"
        ) {
            return Err(format!("不支持的拼板参数 {key}"));
        }
    }
    let preview = p
        .get("preview")
        .map_or(Ok(true), |v| v.as_bool().ok_or("preview 需要布尔值"))?;
    let dest = if preview {
        None
    } else {
        if p["expected_revision"] != doc.file.revision {
            return Err("导出需要匹配板图修订".into());
        }
        text(p, "expected_fingerprint")?;
        let path = storage::resolved(Path::new(text(p, "path")?))?;
        if path.try_exists().map_err(error)? {
            return Err("目标目录已存在".into());
        }
        Some(path)
    };
    let mut findings = Vec::new();
    let layout = Layout::build(&doc.file.data, p, &mut findings)?;
    if let Err(e) = parts::require(session, &doc.file.kind, &doc.file.data) {
        findings.push(issue("PARTS_OUTSIDE_LIBRARY", &e));
    }
    let mut source = doc.preview_copy();
    engineering::refill(&mut source.file.data)?;
    let drc = engineering::drc(&source)?;
    let process = board::panel_process(&source.file.data, p.get("process").unwrap_or(&json!({})))?;
    for checks in [&drc, &process] {
        findings.extend_from_slice(checks["diagnostics"].as_array().ok_or("无法读取检查结果")?);
    }
    layout.check_limits(&process["limits"], &mut findings)?;
    let mut manifest = json!({
        "format":"pcbcraft.panel/1", "revision":doc.file.revision,
        "board_sha256":sha(&serde_json::to_vec(&doc.file.data).map_err(error)?),
        "stackup":stackup::profile(&source.file.data), "layout":layout,
        "unit":"nm","view":"top","origin":"lower-left","y_up":true,
        "process":process["settings"],"single_board_rules":process["rule_version"],
        "requires_fabricator_review":true
    });
    let tmp = match dest.as_ref().and_then(|path| path.parent()) {
        Some(parent) => tempfile::tempdir_in(parent),
        None => tempfile::tempdir(),
    }
    .map_err(error)?;
    let folder = tmp.path().join("panel");
    fs::create_dir(&folder).map_err(error)?;
    let mut ready = drc["valid"] == true && findings.iter().all(|item| item["severity"] == "info");
    if ready && let Err(reason) = make_files(&source, &layout, &folder, &mut manifest) {
        ready = false;
        findings.push(issue("PANEL_CAM", &reason));
    }
    manifest["diagnostics"] = Value::Array(findings);
    let bytes = serde_json::to_vec_pretty(&manifest).map_err(error)?;
    let signature = ready.then(|| sha(&bytes));
    if let Some(path) = &dest {
        if !ready {
            return Err("拼板预检未通过".into());
        }
        if p["expected_fingerprint"].as_str() != signature.as_deref() {
            return Err("拼板参数、板图或制板数据已变化，请重新预检".into());
        }
        fs::write(folder.join("Panel.json"), &bytes).map_err(error)?;
        board::publish_directory(&folder, path)?;
    }
    Ok(
        json!({"ready":ready,"preview":preview,"path":dest,"fingerprint":signature,
              "manifest":manifest,"document_id":doc.id,"revision":doc.file.revision}),
    )
}
