//! Case filenames are generated locally. Reading an evidence directory never
//! executes code, opens a path from a manifest or trusts a stored assessment.
use crate::gate::{antenna, emcraft, rf_model, rows};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const MIB: u64 = 1024 * 1024;
const INDEX: &str = "manifest.json";
const FORMAT: &str = "pcbcraft.emcraft-evidence/1";

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(in crate::gate) fn solver() -> Result<(PathBuf, String), String> {
    let bin = if let Some(path) = env::var_os("EMCRAFT_BIN") {
        PathBuf::from(path)
    } else {
        env::split_paths(&env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute())
            .map(|p| p.join(format!("emcraft{}", env::consts::EXE_SUFFIX)))
            .find(|p| p.is_file())
            .ok_or("未找到 EMCraft，请将 EMCRAFT_BIN 设为本机可执行文件的绝对路径")?
    };
    if !bin.is_absolute() || !bin.is_file() {
        return Err("请检查 EMCRAFT_BIN 的绝对路径".into());
    }
    let bin = bin.canonicalize().map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    std::io::copy(
        &mut fs::File::open(&bin).map_err(|e| e.to_string())?,
        &mut h,
    )
    .map_err(|e| e.to_string())?;
    Ok((bin, format!("{:x}", h.finalize())))
}

pub(in crate::gate) fn write(path: &Path, value: &Value) -> Result<String, String> {
    let bytes = serde_json::to_vec(value).map_err(|e| e.to_string())?;
    let mut file = fs::File::create_new(path).map_err(|e| e.to_string())?;
    file.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(digest(&bytes))
}

fn read(path: &Path, max: u64) -> Result<Vec<u8>, String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > max {
        return Err("证据应为大小合规的普通文件".into());
    }
    let mut bytes = vec![];
    fs::File::open(path)
        .map_err(|e| e.to_string())?
        .take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > max {
        return Err("证据超出大小限制".into());
    }
    Ok(bytes)
}

// Choose the source here, never from the manifest. Early designs depend only
// on the declared stack and antenna area, not a populated board or schematic.
#[derive(Clone, Copy)]
pub(in crate::gate) enum Source<'a> {
    Board(&'a Value),
    Antenna,
}

impl Source<'_> {
    fn export(self, config: &Value) -> Result<(Value, Value), String> {
        match self {
            Self::Board(pcb) => rf_model::export(pcb, config),
            Self::Antenna => antenna::export(config),
        }
    }
}

fn solve(
    dir: &Path,
    source: Source<'_>,
    config: &Value,
    i: usize,
    tool: &Result<(PathBuf, String), String>,
    entry: &mut Value,
) -> Result<Value, String> {
    let (model, notes) = source.export(config)?;
    let file = format!("case-{}.emcraft", i + 1);
    entry["model_sha256"] = json!(write(&dir.join(&file), &model)?);
    entry["model"] = json!(file);
    entry["assumptions"] = notes;
    let (exe, _) = tool.as_ref().map_err(Clone::clone)?;
    let raw = match emcraft::run(exe, &model, config) {
        Ok(data) => data,
        Err(reason) => {
            // A failed FDTD run may still have a useful mesh diagnostic.
            // It is never accepted in place of the native field report.
            if let Ok(mesh) = emcraft::diagnose(exe, &model) {
                let file = format!("case-{}.mesh.json", i + 1);
                entry["mesh_sha256"] = json!(write(&dir.join(&file), &mesh)?);
                entry["mesh"] = json!(file);
            }
            return Err(reason);
        }
    };
    let file = format!("case-{}.json", i + 1);
    entry["report_sha256"] = json!(write(&dir.join(&file), &raw)?);
    entry["report"] = json!(file);
    entry["version"] = raw["version"].clone();
    emcraft::validate(&raw, &model, config)?;
    emcraft::evaluate(&raw, config)
}

pub(in crate::gate) fn collect(
    dir: &Path,
    input: &Value,
    source: Source<'_>,
    cases: &[Value],
) -> Result<Value, String> {
    fs::create_dir(dir).map_err(|e| format!("证据需要全新目录 {}，{e}", dir.display()))?;
    let tool = solver();
    let mut entries = vec![];
    for (i, config) in cases.iter().enumerate() {
        let mut entry = json!({"config":config,"recorded":false});
        match solve(dir, source, config, i, &tool, &mut entry) {
            Ok(assessment) => {
                entry["recorded"] = json!(true);
                entry["assessment"] = assessment;
            }
            Err(reason) => entry["error"] = json!(reason),
        }
        entries.push(entry);
    }
    let mut report = json!({"format":FORMAT,"input":input,"solver":"EMCraft",
        "solver_sha256":tool.as_ref().ok().map(|(_,h)|h),"cases":entries});
    let fingerprint = write(&dir.join(INDEX), &report)?;
    report["evidence_sha256"] = json!(fingerprint);
    Ok(report)
}

type Problem = (&'static str, String);
fn invalid(reason: String) -> Problem {
    ("INVALID_EVIDENCE", reason)
}

fn recheck(
    dir: &Path,
    source: Source<'_>,
    config: &Value,
    i: usize,
    entry: &Value,
) -> Result<Value, String> {
    if entry["config"] != *config || entry["recorded"] != true {
        return Err(entry["error"].as_str().unwrap_or("工况缺失或不一致").into());
    }
    let file = format!("case-{}.emcraft", i + 1);
    let (model, notes) = source.export(config)?;
    let bytes = read(&dir.join(&file), 16 * MIB)?;
    if entry["model"] != file
        || entry["model_sha256"] != digest(&bytes)
        || bytes != serde_json::to_vec(&model).map_err(|e| e.to_string())?
        || entry["assumptions"] != notes
    {
        return Err("重新导出的模型或建模假设与证据不符".into());
    }
    let file = format!("case-{}.json", i + 1);
    let bytes = read(&dir.join(&file), 64 * MIB)?;
    if entry["report"] != file || entry["report_sha256"] != digest(&bytes) {
        return Err("原始场解缺失或摘要不符".into());
    }
    let raw: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if entry["version"] != raw["version"] {
        return Err("求解器版本与原始报告不符".into());
    }
    emcraft::validate(&raw, &model, config)?;
    let assessment = emcraft::evaluate(&raw, config)?;
    Ok(
        json!({"config":config,"recorded":true,"assessment":assessment,"assumptions":notes,
        "version":raw["version"],"model_sha256":entry["model_sha256"],"report_sha256":entry["report_sha256"]}),
    )
}

pub(in crate::gate) fn check(
    dir: &Path,
    input: &Value,
    source: Source<'_>,
    cases: &[Value],
    expected: Option<&str>,
) -> Result<Value, Problem> {
    let bytes = read(&dir.join(INDEX), 16 * MIB).map_err(invalid)?;
    let fingerprint = digest(&bytes);
    if expected.is_some_and(|h| h != fingerprint) {
        return Err(invalid("证据与评审指纹不符".into()));
    }
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|e| invalid(e.to_string()))?;
    let entries = rows(&manifest["cases"]);
    if manifest["format"] != FORMAT
        || manifest["solver"] != "EMCraft"
        || entries.len() != cases.len()
    {
        return Err(invalid("外部证据格式或工况数量不符".into()));
    }
    if manifest["input"] != *input {
        return Err((
            "STALE_EVIDENCE",
            "原理图、板图、计划或推导任务已变化，原报告失效".into(),
        ));
    }
    let (_, solver_sha) = solver().map_err(|e| ("SOLVER_UNAVAILABLE", e))?;
    if manifest["solver_sha256"] != solver_sha {
        return Err((
            "STALE_EVIDENCE",
            "EMCraft 可执行文件已变化，需重新求解".into(),
        ));
    }
    let mut checked = vec![];
    for (i, (config, entry)) in cases.iter().zip(entries).enumerate() {
        let result = recheck(dir, source, config, i, entry)
            .map_err(|e| invalid(format!("工况 {} · {e}", i + 1)))?;
        checked.push(result);
    }
    Ok(
        json!({"format":FORMAT,"input":input,"solver":"EMCraft","solver_sha256":solver_sha,
        "evidence_sha256":fingerprint,"cases":checked}),
    )
}
