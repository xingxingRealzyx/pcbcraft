//! Only locally configured binaries can solve a generated deck. A document
//! cannot supply an executable, command line, output file or working directory.
use super::{Analysis, topology::Circuit};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

mod noise;
pub(super) mod study;
#[cfg(test)]
mod tests;

const MIB: u64 = 1024 * 1024;
const MAX_REPORT: u64 = 128 * MIB;
const MAX_POINTS: usize = 100_000;
const CHECK_FORMAT: &str = "circuitcraft.check/1";
const RESULT_FORMAT: &str = "circuitcraft.result/1";
const INVALID: &str = "CircuitCraft 报告与本次仿真不符或样本无效";
const DENSE_LIMIT: usize = 256;
const MAX_UNKNOWNS: usize = 8192;

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum Backend {
    Dense,
    Sparse,
}

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Matrix {
    unknowns: usize,
    backend: Backend,
}

// Old engines do not describe their matrix. Preserve the legacy path for
// small decks. For newer engines verify the auto backend and independently
// count the nominal circuit's node voltages and branch currents.
fn matrix(report: &Value, expected: Option<usize>) -> Result<Option<Matrix>, String> {
    let Some(value) = report.get("matrix") else {
        if expected.is_some_and(|n| n > DENSE_LIMIT) {
            return Err(INVALID.into());
        }
        return Ok(None);
    };
    let info: Matrix = serde_json::from_value(value.clone()).map_err(|_| INVALID)?;
    if !(1..=MAX_UNKNOWNS).contains(&info.unknowns)
        || expected.is_some_and(|n| info.unknowns != n)
        || (info.backend == Backend::Dense) != (info.unknowns <= DENSE_LIMIT)
    {
        return Err(INVALID.into());
    }
    Ok(Some(info))
}

fn io(e: impl std::fmt::Display) -> String {
    format!("无法运行 CircuitCraft · {e}")
}

fn executable() -> Result<PathBuf, String> {
    if let Some(configured) = env::var_os("CIRCUITCRAFT_BIN") {
        let path = PathBuf::from(configured);
        if !path.is_absolute() || !path.is_file() {
            return Err("CIRCUITCRAFT_BIN 必须是 CircuitCraft 可执行文件的绝对路径".into());
        }
        return path.canonicalize().map_err(io);
    }
    let name = format!("circuitcraft{}", env::consts::EXE_SUFFIX);
    if let Ok(exe) = env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let bundled = dir.join(&name);
        if bundled.is_file() {
            return Ok(bundled);
        }
        // Do not search relative to the current directory or to a moved app.
        if let Some(repo) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2)
            && dir.starts_with(repo.join("target"))
            && let Some(repos) = repo.parent()
        {
            let dev = repos.join("circuitcraft/target/release").join(&name);
            if dev.is_file() {
                return Ok(dev);
            }
        }
    }
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .map(|p| p.join(&name))
        .find(|p| p.is_file())
        .ok_or_else(|| {
            "未找到 CircuitCraft，请设置 CIRCUITCRAFT_BIN 为本机可执行文件的绝对路径".into()
        })
}

// Anonymous files avoid blocked pipes for large traces and keep netlists out
// of process arguments. Check sizes again on exit, even for a very short run.
fn invoke(exe: &Path, command: &str, deck: &str, timeout: Duration) -> Result<Value, String> {
    let mut input = tempfile::tempfile().map_err(io)?;
    input.write_all(deck.as_bytes()).map_err(io)?;
    input.rewind().map_err(io)?;
    let mut out = tempfile::tempfile().map_err(io)?;
    let mut err = tempfile::tempfile().map_err(io)?;
    let mut child = Command::new(exe)
        .args([command, "-"])
        .stdin(input)
        .stdout(out.try_clone().map_err(io)?)
        .stderr(err.try_clone().map_err(io)?)
        .spawn()
        .map_err(io)?;
    let start = Instant::now();
    let status = (|| loop {
        let status = child.try_wait().map_err(io)?;
        if out.metadata().map_err(io)?.len() > MAX_REPORT || err.metadata().map_err(io)?.len() > MIB
        {
            return Err("CircuitCraft 输出超过大小限制，请减少采样点或元件数".to_owned());
        }
        if let Some(done) = status {
            return Ok(done);
        }
        if start.elapsed() >= timeout {
            return Err("CircuitCraft 求解超时，请缩小仿真范围".to_owned());
        }
        std::thread::sleep(Duration::from_millis(10));
    })()
    .inspect_err(|_| {
        let _ = child.kill();
        let _ = child.wait();
    })?;
    if !status.success() {
        err.rewind().map_err(io)?;
        let details = serde_json::from_reader::<_, Value>(err.take(MIB)).unwrap_or_default();
        let message = details["error"].as_str().unwrap_or("未返回错误详情");
        if message.ends_with("unsupported directive .noise") {
            return Err("噪声分析需要 CircuitCraft 0.6.0 或更高版本".into());
        }
        let upgrade = if message.contains("dense solver supports up to 256 unknowns") {
            " · CircuitCraft ≥ 0.5.0 (sparse)"
        } else {
            ""
        };
        return Err(format!(
            "CircuitCraft 求解失败 ({status}) · {}{upgrade}",
            message.chars().take(800).collect::<String>()
        ));
    }
    out.rewind().map_err(io)?;
    let mut bytes = Vec::new();
    out.take(MAX_REPORT).read_to_end(&mut bytes).map_err(io)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("CircuitCraft 报告 JSON 无效 · {e}"))
}

// Mirror CircuitCraft's output grid, including nonintegral endpoints and
// the extra source breakpoint even when it falls between reported samples.
fn sweep(start: f64, stop: f64, increment: f64) -> Result<Vec<f64>, String> {
    let intervals = (stop - start) / increment;
    if !(0.0..=(MAX_POINTS - 1) as f64).contains(&intervals) {
        return Err(INVALID.into());
    }
    let tol = 16.0 * f64::EPSILON * intervals.max(1.0);
    Ok((0..=(intervals + tol).floor() as usize)
        .map(|i| {
            if i != 0 && (i as f64 - intervals).abs() <= tol {
                stop
            } else {
                start + increment * i as f64
            }
        })
        .collect())
}

fn grid(analysis: &Analysis) -> Result<(&'static str, &'static str, Vec<f64>), String> {
    Ok(match *analysis {
        Analysis::Op { .. } => ("op", "", vec![0.]),
        Analysis::Dc {
            start_v,
            stop_v,
            step_v,
        } => ("dc", "values", sweep(start_v, stop_v, step_v)?),
        Analysis::Ac {
            start_hz,
            stop_hz,
            points_per_decade,
            ..
        }
        | Analysis::Noise {
            start_hz,
            stop_hz,
            points_per_decade,
            ..
        } => {
            let n = points_per_decade as f64;
            let span = (stop_hz.log10() - start_hz.log10()) * n;
            if !(0.0..=(MAX_POINTS - 1) as f64).contains(&span) || points_per_decade == 0 {
                return Err(INVALID.into());
            }
            let mut points: Vec<f64> = (0..=(span + 1e-9).floor() as usize)
                .map(|i| {
                    if i == 0 {
                        start_hz
                    } else if (i as f64 - span).abs() < 1e-9 {
                        stop_hz
                    } else {
                        10f64.powf(start_hz.log10() + i as f64 / n)
                    }
                })
                .collect();
            let kind = if matches!(analysis, Analysis::Noise { .. }) {
                // Noise power is integrated over the requested bandwidth, even
                // if the final frequency is between two regular samples.
                if points.last() != Some(&stop_hz) {
                    points.push(stop_hz);
                }
                if points.len() > MAX_POINTS
                    || points.windows(2).any(|w| w[1] <= w[0] || !w[1].is_finite())
                {
                    return Err(INVALID.into());
                }
                "noise"
            } else {
                "ac"
            };
            (kind, "frequency_hz", points)
        }
        Analysis::Tran {
            rise_s,
            step_s,
            stop_s,
            ..
        } => {
            let mut times = sweep(0., stop_s, step_s)?;
            times.push(stop_s);
            if rise_s > 0. && rise_s < stop_s {
                times.push(rise_s);
            }
            times.sort_unstable_by(f64::total_cmp);
            times.dedup_by(|a, b| (*a - *b).abs() <= 16. * f64::EPSILON * a.abs().max(b.abs()));
            *times.last_mut().ok_or(INVALID)? = stop_s;
            ("tran", "time_s", times)
        }
    })
}

// CircuitCraft budgets every node and branch, including for noise sweeps.
// Account for the drive and ground as well as off-grid transient events.
pub(super) fn check_budget(analysis: &Analysis, traces: usize) -> Result<(), String> {
    let (_, _, points) = grid(analysis)?;
    let limit = MAX_POINTS.min(2_000_000 / traces);
    if points.len() > limit {
        return Err(format!(
            "本电路最多支持 {limit} 个采样点，含激励折点和终点。请增大输出间隔或缩小电路范围"
        ));
    }
    Ok(())
}

fn axis(analysis: &Analysis, run: &Value) -> Result<Vec<f64>, String> {
    let (kind, field, expected) = grid(analysis)?;
    if run["kind"] != kind
        || expected.len() > MAX_POINTS
        || (kind == "dc" && (run["source"] != "VDRIVE" || run["unit"] != "V"))
    {
        return Err(INVALID.into());
    }
    for key in ["time_s", "frequency_hz", "values"] {
        if key != field && run.get(key).is_some() {
            return Err(INVALID.into());
        }
    }
    if !field.is_empty() {
        let samples = run[field].as_array().ok_or(INVALID)?;
        if samples.len() != expected.len()
            || !samples.iter().zip(&expected).all(|(v, x)| {
                v.as_f64()
                    .is_some_and(|y| y.is_finite() && (y - x).abs() <= 1e-10 * x.abs())
            })
        {
            return Err(INVALID.into());
        }
    }
    Ok(expected)
}

fn checked_run<'a>(
    report: &'a Value,
    deck: &str,
    analysis: &Analysis,
) -> Result<(&'a str, &'a Value, Vec<f64>), String> {
    let version = report["version"].as_str().ok_or(INVALID)?;
    if report["format"] != RESULT_FORMAT
        || report["input_sha256"] != format!("{:x}", Sha256::digest(deck.as_bytes()))
        || version.trim().is_empty()
        || version.len() > 80
        || version.chars().any(char::is_control)
    {
        return Err(INVALID.into());
    }
    let [run] = report["analyses"].as_array().ok_or(INVALID)?.as_slice() else {
        return Err(INVALID.into());
    };
    Ok((version, run, axis(analysis, run)?))
}

fn validate(
    report: &Value,
    deck: &str,
    analysis: &Analysis,
    voltage: Option<&str>,
    current: Option<&str>,
) -> Result<Value, String> {
    let (version, run, x) = checked_run(report, deck, analysis)?;
    let ac = matches!(analysis, Analysis::Ac { .. });
    let finite = |n: &Value| n.as_f64().is_some_and(f64::is_finite);
    for field in ["voltages_v", "currents_a"] {
        let traces = run[field].as_object().ok_or(INVALID)?;
        if traces.is_empty()
            || traces.values().any(|trace| {
                !trace.as_array().is_some_and(|samples| {
                    samples.len() == x.len()
                        && samples.iter().all(|v| {
                            if ac {
                                v.as_array()
                                    .is_some_and(|pair| pair.len() == 2 && pair.iter().all(finite))
                            } else {
                                finite(v)
                            }
                        })
                })
            })
        {
            return Err(INVALID.into());
        }
    }
    if run["currents_a"].get("VDRIVE").is_none() {
        return Err(INVALID.into());
    }
    let mut result = json!({"kind":run["kind"],"axis":x,"version":version});
    if let Some(node) = voltage {
        result["voltage"] = if node == "0" {
            let zero = if ac { json!([0., 0.]) } else { json!(0.) };
            Value::Array(vec![zero; x.len()])
        } else {
            run["voltages_v"].get(node).ok_or(INVALID)?.clone()
        };
    }
    if let Some(branch) = current {
        result["current"] = run["currents_a"].get(branch).ok_or(INVALID)?.clone();
    }
    Ok(result)
}

pub(super) fn solve(
    deck: &str,
    analysis: &Analysis,
    circuit: &Circuit,
) -> Result<(Value, Option<Matrix>), String> {
    if deck.len() > 2 * MIB as usize {
        return Err("CircuitCraft 网表超过 2 MiB 限制".into());
    }
    let report = invoke(&executable()?, "solve", deck, Duration::from_secs(30))?;
    let info = matrix(&report, (!circuit.has_spice).then_some(circuit.unknowns))?;
    let result = if matches!(analysis, Analysis::Noise { .. }) {
        info.ok_or(INVALID)?;
        let (version, run, x) = checked_run(&report, deck, analysis)?;
        noise::validate(
            version,
            run,
            &x,
            circuit.voltage.as_deref().ok_or(INVALID)?,
            &circuit.noise_sources(),
        )?
    } else {
        validate(
            &report,
            deck,
            analysis,
            circuit.voltage.as_deref(),
            circuit.current.as_deref(),
        )?
    };
    Ok((result, info))
}

pub(super) fn check(
    deck: &str,
    analysis: &Analysis,
    circuit: &Circuit,
) -> Result<Option<Matrix>, String> {
    if deck.len() > 2 * MIB as usize {
        return Err("CircuitCraft 网表超过 2 MiB 限制".into());
    }
    let noise = matches!(analysis, Analysis::Noise { .. });
    if !noise && !circuit.has_spice && circuit.unknowns <= DENSE_LIMIT {
        return Ok(None);
    }
    let summary = invoke(&executable()?, "check", deck, Duration::from_secs(10))?;
    if summary["format"] != CHECK_FORMAT
        || summary["input_sha256"] != format!("{:x}", Sha256::digest(deck.as_bytes()))
        || summary["samples"] != grid(analysis)?.2.len()
    {
        return Err(INVALID.into());
    }
    let info = matrix(&summary, (!circuit.has_spice).then_some(circuit.unknowns))?;
    if noise && info.is_none() {
        return Err(INVALID.into());
    }
    Ok(info)
}
