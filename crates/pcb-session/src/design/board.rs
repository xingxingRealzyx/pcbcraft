//! Native board projection, rule checks and manufacturing exports.
mod diagnostics;
mod fabrication;
mod native;
mod release;
pub(super) use fabrication::{panel_cam, profile_points as panel_outline};
pub use release::validate_manufacturing;
pub(super) use release::{panel_pack, panel_process};
#[cfg(test)]
mod tests;

use super::{Document, geometry, parts::LcscSources, stackup, storage, text};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::tempdir;

// A KiCad project's global minimum applies to every net. Individual net
// classes and custom rule areas still require KiCad's full DRC.
pub(super) fn project_clearance(d: &Document) -> Result<Option<i64>, String> {
    if d.kicad_source.is_none() {
        return Ok(None);
    }
    let path = d
        .path
        .as_deref()
        .ok_or("缺少 KiCad 文件路径")?
        .with_extension("kicad_pro");
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("读取 KiCad 项目规则失败：{e}")),
    };
    let project: Value =
        serde_json::from_slice(&raw).map_err(|e| format!("KiCad 项目文件无效：{e}"))?;
    project
        .pointer("/board/design_settings/rules/min_clearance")
        .map(|mm| {
            diagnostics::millimetres_nm(mm)
                .ok()
                .filter(|n| *n >= 0)
                .ok_or_else(|| "KiCad 项目的最小铜间距无效".to_owned())
        })
        .transpose()
}

pub(super) fn digest(path: &Path) -> Result<[u8; 32], String> {
    let mut sha = Sha256::new();
    io::copy(
        &mut fs::File::open(path).map_err(|e| e.to_string())?,
        &mut sha,
    )
    .map_err(|e| e.to_string())?;
    Ok(sha.finalize().into())
}

fn checked_source(d: &Document) -> Result<Option<&Path>, String> {
    let Some(was) = d.board_digest else {
        return Ok(None);
    };
    let path = d.path.as_deref().ok_or("缺少 KiCad 源文件路径")?;
    if digest(path)? != was {
        return Err("KiCad 源文件已更改，请关闭并重新打开后再运行".into());
    }
    Ok(Some(path))
}

// Use the on-disk project for a clean board. For unsaved edits KiCad receives the
// same source revision as the canvas, accompanied by its project rules.
fn current_source(d: &Document, directory: &Path) -> Result<Option<PathBuf>, String> {
    let Some(original) = checked_source(d)? else {
        return Ok(None);
    };
    if !d.dirty() {
        return Ok(Some(original.into()));
    }
    staged_source(d, directory)
}

// DRC may refill zones or rewrite project state. Always give it a disposable
// board and project copy, even when the editor has no unsaved changes.
fn staged_source(d: &Document, directory: &Path) -> Result<Option<PathBuf>, String> {
    let Some(original) = checked_source(d)? else {
        return Ok(None);
    };
    let path = directory.join(original.file_name().ok_or("缺少板文件名")?);
    fs::write(
        &path,
        d.kicad_source.as_deref().ok_or("缺少 KiCad 工作副本")?,
    )
    .map_err(|e| e.to_string())?;
    for ext in ["kicad_pro", "kicad_dru"] {
        let sidecar = original.with_extension(ext);
        if sidecar.is_file() {
            fs::copy(&sidecar, path.with_extension(ext)).map_err(|e| e.to_string())?;
        }
    }
    Ok(Some(path))
}

pub(super) fn program() -> PathBuf {
    if let Some(custom) = std::env::var_os("PCBCRAFT_KICAD_CLI") {
        return PathBuf::from(custom);
    }
    let mac = Path::new("/Applications/KiCad/KiCad.app/Contents/MacOS/kicad-cli");
    if cfg!(target_os = "macos") && mac.is_file() {
        mac.into()
    } else {
        "kicad-cli".into()
    }
}

fn run(
    args: &[&str],
    source: &Path,
    output: &Path,
    project: Option<&Path>,
) -> Result<String, String> {
    run_program(&program(), args, source, output, project)
}

fn run_program(
    program: &Path,
    args: &[&str],
    source: &Path,
    output: &Path,
    project: Option<&Path>,
) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(args);
    if let Some(dir) = project {
        command.current_dir(dir);
        if !args.iter().any(|a| matches!(*a, "pos" | "drill")) {
            command
                .arg("--define-var")
                .arg(format!("KIPRJMOD={}", dir.display()));
        }
    }
    let result = command
        .arg("--output")
        .arg(output)
        .arg(source)
        .output()
        .map_err(|e| format!("无法启动 kicad-cli；可设置 PCBCRAFT_KICAD_CLI：{e}"))?;
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
    if !result.status.success() {
        return Err(format!("kicad-cli {}：{}", result.status, log.trim()));
    }
    Ok(log)
}

fn drc(d: &Document) -> Result<Value, String> {
    drc_with_program(d, &program())
}

fn drc_with_program(d: &Document, program: &Path) -> Result<Value, String> {
    let tmp = tempdir().map_err(|e| e.to_string())?;
    let Some(source) = staged_source(d, tmp.path())? else {
        let mut report = geometry::validate(&d.id, &d.file);
        report["engine"] = json!("pcbcraft");
        return Ok(report);
    };
    let path = tmp.path().join("drc.json");
    let project = d.path.as_deref().and_then(Path::parent);
    run_program(
        program,
        &[
            "pcb",
            "drc",
            "--format",
            "json",
            "--units",
            "mm",
            "--refill-zones",
            "--all-track-errors",
        ],
        &source,
        &path,
        project,
    )?;
    checked_source(d)?;
    let raw: Value = serde_json::from_slice(&fs::read(path).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let diagnostics = diagnostics::parse(&raw, &d.file.data)?;
    let valid = !diagnostics.iter().any(|o| o["severity"] == "error");
    Ok(
        json!({"engine":"kicad-cli","document_id":d.id,"revision":d.file.revision,"valid":valid,
        "diagnostics":diagnostics,"raw":raw}),
    )
}

// A cached pour is movable only if KiCad can regenerate it. Never feed the
// original file to --save-board or publish KiCad's wholesale format rewrite.
pub(super) fn refill_after_drag(d: &mut Document, data: &Value) -> Result<(), String> {
    let tmp = tempdir().map_err(|e| e.to_string())?;
    let path = staged_source(d, tmp.path())?.ok_or("重铺铜需要 KiCad 板文件")?;
    let source = d.kicad_source.as_deref().ok_or("缺少 KiCad 工作副本")?;
    let edited = crate::kicad_edit::apply(source, &d.file.data, data)?;
    fs::write(&path, &edited).map_err(|e| e.to_string())?;
    let output = tmp.path().join("refill.json");
    let original = d.path.as_deref().ok_or("缺少 KiCad 文件路径")?;
    run(
        &[
            "pcb",
            "drc",
            "--format",
            "json",
            "--units",
            "mm",
            "--refill-zones",
            "--save-board",
            "--all-track-errors",
            "--severity-error",
        ],
        &path,
        &output,
        original.parent(),
    )
    .map_err(|e| format!("重铺铜失败，未移动走线。{e}"))?;
    checked_source(d)?;
    let raw = serde_json::from_slice(&fs::read(output).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let findings = diagnostics::parse(&raw, data)?;
    if findings.iter().any(|issue| issue["severity"] == "error") {
        let prior = drc(d)?;
        diagnostics::reject_new_errors(&prior["diagnostics"], &findings)?;
    }
    let refilled = fs::read_to_string(path).map_err(|e| e.to_string())?;
    if refilled == edited {
        return Err("KiCad 未写回覆铜，走线未移动".into());
    }
    let patched = crate::kicad_edit::update_zone_fills(&edited, &refilled)?;
    let projection = super::project_board(original, &patched)?;
    d.publish_change(projection.data, Some(patched))
}

/// Publish a staged directory atomically without replacing an existing destination.
pub fn publish_directory(from: &Path, into: &Path) -> Result<(), String> {
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use rustix::fs::{CWD, RenameFlags, renameat_with};
        renameat_with(CWD, from, CWD, into, RenameFlags::NOREPLACE).map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        fs::rename(from, into).map_err(|e| e.to_string())
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Err(format!("此平台不支持安全发布输出目录：{}", into.display()))
    }
}

fn produced_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map_err(|e| e.to_string())?.is_file() {
            return Err("KiCad 输出包含意外的目录或符号链接".into());
        }
        if entry.metadata().map_err(|e| e.to_string())?.len() == 0 {
            return Err(format!("KiCad 生成空文件 {}", entry.path().display()));
        }
        files.push(PathBuf::from(entry.file_name()));
    }
    if files.is_empty() {
        return Err("KiCad 未生成输出文件".into());
    }
    files.sort();
    Ok(files)
}

fn export_options(format: &str) -> Result<(&'static [&'static str], bool), String> {
    let (args, multiple): (&[&str], bool) = match format {
        "kicad" => (&[], false),
        "gerber" => (&["pcb", "export", "gerbers", "--check-zones"], true),
        "drill" => (&["pcb", "export", "drill", "--format", "excellon"], true),
        "position" => (
            &[
                "pcb", "export", "pos", "--format", "csv", "--units", "mm", "--side", "both",
            ],
            false,
        ),
        "svg" => (
            &[
                "pcb",
                "export",
                "svg",
                "--mode-single",
                "--page-size-mode",
                "2",
                "--exclude-drawing-sheet",
                "--check-zones",
            ],
            false,
        ),
        "step" => (&["pcb", "export", "step"], false),
        _ => return Err(format!("未知的工程输出格式：{format}")),
    };
    Ok((args, multiple))
}

fn blocking_issue(issue: &Value) -> bool {
    issue["severity"] != "info"
}

// Manufacturing checks (including vendor-specific checks) may add findings
// after routing_quality was computed. Never rely on DRC validity alone.
fn manufacturing_ready(report: &Value) -> bool {
    report["valid"] == true
        && report["routing_quality"]["passed"] == true
        && report["diagnostics"]
            .as_array()
            .is_some_and(|items| !items.iter().any(blocking_issue))
}

fn prepare_native_output(
    d: &Document,
    strict: bool,
    manufacturing: bool,
    diagnostics: &mut Vec<Value>,
) -> Result<Document, String> {
    let mut prepared = d.preview_copy();
    super::engineering::refill(&mut prepared.file.data)?;
    let mut report = super::engineering::drc(&prepared)?;
    if (strict || manufacturing)
        && (report["valid"] != true
            || !prepared.file.data["objects"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|o| o["type"] == "outline"))
    {
        return Err("制造检查未通过，请先处理 DRC 错误".into());
    }
    if manufacturing && !manufacturing_ready(&report) {
        let issue = report["diagnostics"]
            .as_array()
            .and_then(|items| items.iter().find(|issue| blocking_issue(issue)));
        let reason = issue
            .and_then(|d| d["message"].as_str())
            .unwrap_or("连通性检查未完成");
        return Err(format!(
            "布线验收未通过，已阻止制造输出。{reason}。请检查 board.routing_audit"
        ));
    }
    diagnostics.append(report["diagnostics"].as_array_mut().ok_or("缺少检查结果")?);
    Ok(prepared)
}

fn check_output(diagnostics: &[Value]) -> Result<(), String> {
    if let Some(issue) = diagnostics.iter().find(|issue| blocking_issue(issue)) {
        return Err(format!(
            "制造输出未通过检查（{}）：{}",
            issue["code"].as_str().unwrap_or("CAM"),
            issue["message"].as_str().unwrap_or("请复核输出诊断")
        ));
    }
    Ok(())
}

// Publish only after both the refilled input and generated files pass.
fn publish_outputs(
    outputs: &Path,
    staged: &Path,
    dest: &Path,
    multiple: bool,
) -> Result<Vec<PathBuf>, String> {
    let names = produced_files(outputs)?;
    if multiple {
        super::publish_directory(outputs, dest)?;
        return Ok(names.iter().map(|f| dest.join(f)).collect());
    }
    if names.len() != 1 || !staged.is_file() {
        return Err("未在指定路径生成单个文件".into());
    }
    fs::hard_link(staged, dest).map_err(|e| format!("输出文件不能写入：{e}"))?;
    Ok(vec![dest.to_owned()])
}

fn export(d: &Document, p: &Value) -> Result<Value, String> {
    let format = text(p, "format")?;
    let (args, multiple) = export_options(format)?;
    let dest = storage::resolved(Path::new(text(p, "path")?))?;
    if dest.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("输出已存在：{}", dest.display()));
    }
    let parent = dest.parent().ok_or("缺少目标目录")?;
    let tmp = tempfile::Builder::new()
        .prefix(".pcbcraft-export-")
        .tempdir_in(parent)
        .map_err(|e| e.to_string())?;
    let generated = tmp.path().join("source");
    fs::create_dir(&generated).map_err(|e| e.to_string())?;
    let stem = Path::new(&d.file.name).file_stem().unwrap_or_default();
    let mut source = generated.join(stem);
    source.set_extension("kicad_pcb");
    let mut diagnostics = Vec::new();
    let origin = current_source(d, &generated)?;
    let local = origin.is_none()
        && matches!(format, "gerber" | "drill" | "position" | "svg" | "step")
        && p["engine"] != "kicad-cli";
    // A different exporter must read the same refilled, inspected snapshot.
    // Imported sources and draft visualizations keep their own export policy.
    let manufacturing =
        d.kicad_source.is_none() && matches!(format, "gerber" | "drill" | "position");
    let prepared;
    let file = if manufacturing || (local && format == "step") {
        prepared = prepare_native_output(d, p["strict"] == true, manufacturing, &mut diagnostics)?;
        &prepared.file
    } else {
        &d.file
    };
    let board = if local {
        &source
    } else if let Some(path) = &origin {
        path
    } else {
        diagnostics.extend(native::write_source(file, &source, format)?);
        if manufacturing {
            check_output(&diagnostics)?;
        }
        &source
    };
    let outputs = tmp.path().join("output");
    fs::create_dir(&outputs).map_err(|e| e.to_string())?;
    let staged = if multiple {
        outputs.clone()
    } else {
        outputs.join(dest.file_name().ok_or("缺少目标文件名")?)
    };
    let mut details = Value::Null;
    let layers = stackup::names(&d.file.data);
    let log = if local && format == "svg" {
        let mut prepared = d.preview_copy();
        super::engineering::refill(&mut prepared.file.data)?;
        fs::write(&staged, super::plot::svg(&prepared.file.data, true)?)
            .map_err(|e| e.to_string())?;
        String::new()
    } else if local {
        details = fabrication::export(file, format, &staged)?;
        if let Some(items) = details["diagnostics"].as_array_mut() {
            if manufacturing {
                check_output(items)?;
            }
            diagnostics.append(items);
        }
        details["log"].as_str().unwrap_or_default().to_string()
    } else if format == "kicad" {
        fs::copy(board, &staged).map_err(|e| e.to_string())?;
        String::new()
    } else {
        let project = d
            .path
            .as_deref()
            .filter(|p| origin.is_some() && *p != board)
            .and_then(Path::parent);
        let mut args = args.to_vec();
        let svg_layers;
        if format == "svg" {
            svg_layers = format!("{},F.SilkS,B.SilkS,Edge.Cuts", layers.join(","));
            args.extend(["--layers", &svg_layers]);
        }
        run(&args, board, &staged, project)?
    };
    checked_source(d)?;
    let files = publish_outputs(&outputs, &staged, &dest, multiple)?;
    let engine = if local || format == "kicad" {
        "pcbcraft"
    } else {
        "kicad-cli"
    };
    let mut result = json!({"format":format,"engine":engine,"path":dest,"files":files,"diagnostics":diagnostics,
        "log":log,"document_id":d.id,"revision":d.file.revision,"copper_layers":layers});
    for field in ["layers", "drill_groups", "holes", "board_solids"] {
        if let Some(value) = details.get_mut(field) {
            result[field] = value.take();
        }
    }
    Ok(result)
}

pub(super) fn request(d: &Document, method: &str, p: &Value) -> Result<Value, String> {
    request_with_sources(d, method, p, &LcscSources::new())
}

pub(super) fn request_with_sources(
    d: &Document,
    method: &str,
    p: &Value,
    sources: &LcscSources,
) -> Result<Value, String> {
    if d.file.kind != "pcb" {
        return Err("此命令需要 PCB 文档".into());
    }
    if p.get("strict").is_some_and(|v| !v.is_boolean()) {
        return Err("strict 必须是布尔值".into());
    }
    if p.get("engine")
        .is_some_and(|v| v != "pcbcraft" && v != "kicad-cli")
    {
        return Err("无效的检查或输出引擎".into());
    }
    if method == "board.export" && p["format"] == "release" {
        return release::run(d, p, sources);
    }
    if p.get("manufacturing").is_some() || p.get("previous_manifest").is_some() {
        return Err("制造配置和版本对比仅适用于 format=release".into());
    }
    if method == "board.drc" {
        if p["engine"] == "pcbcraft" || d.kicad_source.is_none() {
            return super::engineering::drc(d);
        }
        drc(d)
    } else {
        export(d, p)
    }
}
