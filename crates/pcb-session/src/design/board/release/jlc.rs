//! JLCPCB domestic ordering profile. The archive contains only CAM data.
//! Preflight and publish take the same path, including reading back the ZIP.
use super::{
    LcscSources, MAX_PLOT_BYTES, assembly, drill_files, fabrication, process, produced_files,
    reports, text,
};
use crate::design::DesignFile;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::Path,
};
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter, write::SimpleFileOptions};

pub(super) struct Settings {
    process: Value,
    assembly: Option<Value>,
}

impl Settings {
    pub(super) fn parse(input: &Value) -> Result<Self, String> {
        let obj = input.as_object().ok_or("manufacturing 需要对象")?;
        if input["profile"] != "jlcpcb"
            || obj
                .keys()
                .any(|k| !matches!(k.as_str(), "profile" | "assembly" | "process"))
        {
            return Err("制造配置仅支持 profile=jlcpcb、process 和可选的 assembly".into());
        }
        let process = input.get("process").cloned().unwrap_or_else(|| json!({}));
        let assembly = input.get("assembly").cloned();
        if !process.is_object() || assembly.as_ref().is_some_and(|a| !a.is_object()) {
            return Err("process 和 assembly 需要对象，裸板请省略 assembly".into());
        }
        process::validate(&process)?;
        let assembly = assembly.as_ref().map(assembly::normalize).transpose()?;
        Ok(Self { process, assembly })
    }
}

fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn is_drill(s: &str) -> bool {
    Path::new(s).extension().is_some_and(|e| e == "drl")
}

// https://www.jlc.com/portal/server_guide_41517.html (section 2)
// Inner layer numbers are physical, starting at L2. Viewer keys stay stable.
fn archive_name(name: &str) -> Result<String, String> {
    let label = match name {
        "Board-F_Cu.gbr" => "TopCopper",
        "Board-B_Cu.gbr" => "BottomCopper",
        "Board-F_Mask.gbr" => "TopSolderMask",
        "Board-B_Mask.gbr" => "BottomSolderMask",
        "Board-F_Paste.gbr" => "TopPasteMask",
        "Board-B_Paste.gbr" => "BottomPasteMask",
        "Board-F_Silkscreen.gbr" => "TopSilkscreen",
        "Board-B_Silkscreen.gbr" => "BottomSilkscreen",
        "Board-Edge_Cuts.gbr" => "Board_Outline",
        s if is_drill(s) => return Ok(s.to_owned()),
        s => {
            let inner = s
                .strip_prefix("Board-In")
                .and_then(|s| s.strip_suffix("_Cu.gbr"))
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| (1..=62).contains(n))
                .ok_or("无法识别制造图层")?;
            return Ok(format!("InnerLayer{}.gbr", inner + 1));
        }
    };
    Ok(format!("{label}.gbr"))
}

pub(in crate::design) fn pack(
    dir: &Path,
    dest: &Path,
    functions: &Value,
    verified: &Value,
    preview: bool,
) -> Result<(Vec<Value>, Value), String> {
    let mut out = ZipWriter::new(File::create(dest).map_err(err)?);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .last_modified_time(DateTime::default());
    let mut items = Vec::new();
    for name in produced_files(dir)? {
        let name = name.to_str().ok_or("无效图层文件名")?;
        let role = text(functions, name)?;
        let archive = archive_name(name)?;
        let raw = fs::read(dir.join(name)).map_err(err)?;
        if sha(&raw) != verified[name] {
            return Err(format!("反解析后图层发生变化 {name}"));
        }
        out.start_file(&archive, opts).map_err(err)?;
        out.write_all(&raw).map_err(err)?;
        items.push(
            json!({"name":name,"archive_name":archive,"file_function":role,
            "kind":if is_drill(name){"drill"}else{"gerber"},
            "bytes":raw.len(),"sha256":sha(&raw)}),
        );
    }
    out.finish().map_err(err)?.sync_all().map_err(err)?;
    // Use the exact bytes inside the archive for the viewer. The independent
    // geometry reader has already validated their pre-compression hashes.
    let mut archive = ZipArchive::new(File::open(dest).map_err(err)?).map_err(err)?;
    if archive.len() != items.len() {
        return Err("压缩包图层数不一致".into());
    }
    let mut budget = MAX_PLOT_BYTES;
    let mut plots = json!({});
    for (index, item) in items.iter().enumerate() {
        let mut member = archive.by_index(index).map_err(err)?;
        let mut buf = Vec::new();
        member.read_to_end(&mut buf).map_err(err)?;
        if member.name() != text(item, "archive_name")? || sha(&buf) != item["sha256"] {
            return Err("制板压缩包回读校验失败".into());
        }
        if preview && member.size() <= budget {
            budget -= member.size();
            plots[text(item, "name")?] = Value::String(String::from_utf8(buf).map_err(err)?);
        }
    }
    Ok((items, plots))
}

fn artifacts(path: &Path, smt: bool) -> Result<Vec<Value>, String> {
    let mut files = Vec::new();
    for folder in ["PCB", "SMT", "Assembly", "Reports"] {
        if !smt && matches!(folder, "SMT" | "Assembly") {
            continue;
        }
        let dir = path.join(folder);
        for item in produced_files(&dir)? {
            let bytes = fs::read(dir.join(&item)).map_err(err)?;
            let name = format!("{folder}/{}", item.display());
            let kind = match folder {
                "PCB" => "archive",
                "SMT" if name.ends_with("BOM.xlsx") => "bom",
                "SMT" => "position",
                "Assembly" => "assembly",
                _ => "report",
            };
            files.push(json!({"name":name,"kind":kind,"bytes":bytes.len(),"sha256":sha(&bytes)}));
        }
    }
    Ok(files)
}

fn merge(report: &mut Value, checks: &Value) -> Result<(), String> {
    let findings = checks["diagnostics"].as_array().ok_or("缺少制造检查项")?;
    if findings.iter().any(|i| i["severity"] == "error") {
        report["valid"] = json!(false);
    }
    report["diagnostics"]
        .as_array_mut()
        .ok_or("缺少 DRC")?
        .extend_from_slice(findings);
    Ok(())
}

pub(super) fn prepare(
    file: &DesignFile,
    path: &Path,
    preview: bool,
    options: &Settings,
    sources: &LcscSources,
    manifest: &mut Value,
    report: &mut Value,
) -> Result<(Vec<Value>, Value, Value), String> {
    let drc = report.clone();
    manifest["format"] = json!(super::JLC_FORMAT);
    let dfm = process::inspect(&file.data, &options.process)?;
    merge(report, &dfm)?;
    let mfg = &mut manifest["manufacturing"];
    *mfg = json!({"profile":"jlcpcb","gerber":"RS-274X","drill":"Excellon",
        "settings":{"process":dfm["settings"],"assembly":options.assembly},"process":dfm});
    if let Some(settings) = &options.assembly {
        let dir = path.join("SMT");
        fs::create_dir(&dir).map_err(err)?;
        mfg["assembly"] = assembly::prepare(&file.data, settings, &dir, sources)?;
        merge(report, &mfg["assembly"])?;
    }
    let work = tempfile::tempdir_in(path.parent().ok_or("缺少临时目录")?).map_err(err)?;
    let mut functions = fabrication::export_rs274x(file, work.path())?["file_functions"].take();
    let drills = drill_files(file, work.path())?;
    for group in drills.as_array().ok_or("缺少孔组")? {
        functions[text(group, "file")?] = group["file_function"].clone();
    }
    mfg["geometry"] = fabrication::verify_plots(file, work.path())?;
    if mfg["geometry"]["valid"] != true {
        return Err("制造文件反解析不一致".into());
    }
    let dir = path.join("PCB");
    fs::create_dir(&dir).map_err(err)?;
    let (members, plots) = pack(
        work.path(),
        &dir.join("Board-JLCPCB-Gerber.zip"),
        &functions,
        &mfg["geometry"]["sha256"],
        preview,
    )?;
    mfg["plots"] = Value::Array(members);
    manifest["drill_groups"] = drills.clone();
    reports::write(path, file, manifest, &drc)?;
    Ok((artifacts(path, options.assembly.is_some())?, plots, drills))
}
