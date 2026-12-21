//! Drive the standalone solver, retaining its native report. PCB full-wave
//! results are screening evidence, not calibrated acceptance measurements.
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

mod review;
#[cfg(test)]
mod tests;

const MIB: u64 = 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(1800);

/// Pass filenames directly, never shell text. Files avoid blocked pipe writers
/// when Metal emits progress and a large field report at the same time.
fn invoke(
    executable: &Path,
    stage: &str,
    inputs: &[&Path],
    output: &Path,
    timeout: Duration,
) -> Result<(), String> {
    let io = |e: std::io::Error| format!("EMCraft {stage} · {e}");
    let err = output.with_extension("stderr");
    let mut child = Command::new(executable)
        .arg(stage)
        .args(inputs)
        .stdin(Stdio::null())
        .stdout(File::create(output).map_err(io)?)
        .stderr(File::create(&err).map_err(io)?)
        .spawn()
        .map_err(io)?;
    let start = Instant::now();
    let result = (|| loop {
        let done = child.try_wait().map_err(io)?;
        if fs::metadata(output).map_err(io)?.len() > 64 * MIB
            || fs::metadata(&err).map_err(io)?.len() > 2 * MIB
        {
            return Err(format!("EMCraft {stage} 的输出超过上限"));
        }
        if let Some(status) = done {
            return Ok(status);
        }
        if start.elapsed() > timeout {
            return Err(format!("EMCraft {stage} 运行超时，已停止"));
        }
        std::thread::sleep(Duration::from_millis(100));
    })();
    let status = result.inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    if !status.success() {
        let log = fs::read(&err).map_err(io)?;
        let message = String::from_utf8_lossy(&log);
        let reason = message
            .lines()
            .rev()
            .find(|s| !s.trim().is_empty() && !s.starts_with("EMCRAFT_PROGRESS"))
            .unwrap_or("没有错误详情");
        return Err(format!(
            "EMCraft {stage} ({status}) · {}",
            reason.chars().take(800).collect::<String>()
        ));
    }
    Ok(())
}

pub(super) fn previous(mesh: &Value) -> Result<Option<&'static str>, String> {
    match mesh.as_str() {
        Some("preview") => Ok(None),
        Some("standard") => Ok(Some("preview")),
        Some("fine") => Ok(Some("standard")),
        Some("ultra") => Ok(Some("fine")),
        _ => Err("EMCraft 网格应为 preview、standard、fine 或 ultra".into()),
    }
}

fn write_project(path: &Path, project: &Value) -> Result<(), String> {
    let bytes = serde_json::to_vec(project).map_err(|e| e.to_string())?;
    if bytes.len() > 16 * 1024 * 1024 {
        return Err("EMCraft 工程超过 16 MiB 上限".into());
    }
    fs::write(path, bytes).map_err(|e| e.to_string())
}

pub(super) fn run(executable: &Path, model: &Value, config: &Value) -> Result<Value, String> {
    review::check_config(model, config)?;
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let path = |name| dir.path().join(name);
    let project = path("board.emcraft");
    let fine = path("fields.json");
    write_project(&project, model)?;
    // EMCraft's 'converge' does not contain the target radiation pattern.
    // Use 'fields' and the equivalent adjacent-level 'compare' instead.
    invoke(executable, "fields", &[&project], &fine, TIMEOUT)?;
    let report = if let Some(mesh) = previous(&model["mesh"])? {
        let mut lower = model.clone();
        lower["mesh"] = json!(mesh);
        let coarse = path("coarse.json");
        let result = path("comparison.json");
        write_project(&project, &lower)?;
        invoke(executable, "solve", &[&project], &coarse, TIMEOUT)?;
        invoke(executable, "compare", &[&coarse, &fine], &result, TIMEOUT)?;
        result
    } else {
        fine
    };
    // The collector archives the returned report before invoking validate.
    read_report(&report)
}

/// Separate mesh-only diagnostics for a failed solve. No substitute sweep or
/// reconstructed reflection data is ever attached to a failed case.
pub(super) fn diagnose(executable: &Path, model: &Value) -> Result<Value, String> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let project = dir.path().join("board.emcraft");
    let report = dir.path().join("mesh.json");
    write_project(&project, model)?;
    invoke(executable, "mesh", &[&project], &report, TIMEOUT)?;
    read_report(&report)
}

fn read_report(report: &Path) -> Result<Value, String> {
    let source = File::open(report).map_err(|e| e.to_string())?;
    serde_json::from_reader(source.take(64 * MIB))
        .map_err(|e| format!("EMCraft 报告 JSON 无效 · {e}"))
}

// Native JSON expands default 'holes' arrays and omits optional empty lists.
// Round trips through independently built binaries can also alter the last ULP.
fn default_field(k: &str, v: &Value) -> bool {
    match k {
        "holes" | "layers" | "environment" | "vias_mm" | "components" | "dielectrics" => {
            v.as_array().is_some_and(Vec::is_empty)
        }
        "port_width_mm" => v.as_f64() == Some(0.),
        "precision" | "coax" | "fabrication" | "copper" | "top_mask" | "bottom_mask" => v.is_null(),
        _ => false,
    }
}

fn same_model(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.iter().all(|(k, v)| {
                y.get(k)
                    .map_or_else(|| default_field(k, v), |w| same_model(v, w))
            }) && y
                .iter()
                .all(|(k, v)| x.contains_key(k) || default_field(k, v))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| same_model(v, w))
        }
        (Value::Number(x), Value::Number(y)) => x
            .as_f64()
            .zip(y.as_f64())
            .is_some_and(|(v, w)| (v - w).abs() <= 1e-12 * (1. + w.abs())),
        _ => a == b,
    }
}

pub(super) fn validate(raw: &Value, model: &Value, config: &Value) -> Result<(), String> {
    if !same_model(&raw["project"], model) {
        return Err("EMCraft 报告中的工程几何、材料、端口或工况与导出模型不一致".into());
    }
    evaluate(raw, config).map(drop)
}

pub(super) fn evaluate(raw: &Value, config: &Value) -> Result<Value, String> {
    review::assess(raw, config)
}
