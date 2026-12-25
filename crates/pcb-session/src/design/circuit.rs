//! Read-only bridge from the native schematic connectivity graph to `CircuitCraft`.
//! Component values come from the verified library snapshots. No SPICE fragment
//! (including node names) is accepted from the schematic or caller.
mod engine;
mod preflight;
pub(super) use preflight::preflight;
mod spice;
#[cfg(test)]
mod tests;
mod topology;
pub(super) use topology::nominal;

use super::{DesignSession, Document, exchange, parts};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, String>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase", deny_unknown_fields)]
enum Analysis {
    Op {
        voltage_v: f64,
    },
    Dc {
        start_v: f64,
        stop_v: f64,
        step_v: f64,
    },
    Ac {
        #[serde(default)]
        bias_v: f64,
        amplitude_v: f64,
        start_hz: f64,
        stop_hz: f64,
        points_per_decade: usize,
    },
    Noise {
        #[serde(default)]
        bias_v: f64,
        start_hz: f64,
        stop_hz: f64,
        points_per_decade: usize,
    },
    Tran {
        voltage_v: f64,
        rise_s: f64,
        step_s: f64,
        stop_s: f64,
    },
}

impl Analysis {
    fn directives(self, output: Option<&str>) -> Result<(String, String)> {
        let within_budget = |intervals: f64| (0.0..=99_999.0).contains(&intervals);
        match self {
            Self::Op { voltage_v } => Ok((format!("DC {voltage_v:e}"), ".op".into())),
            Self::Dc {
                start_v,
                stop_v,
                step_v,
            } => {
                if step_v == 0.
                    || !within_budget((stop_v - start_v) / step_v)
                    || ((stop_v - start_v) != 0.
                        && (start_v + step_v).to_bits() == start_v.to_bits())
                {
                    return Err("直流扫描步进无效、方向错误或超过 100000 个采样点".into());
                }
                Ok((
                    format!("DC {start_v:e}"),
                    format!(".dc VDRIVE {start_v:e} {stop_v:e} {step_v:e}"),
                ))
            }
            Self::Ac {
                bias_v,
                amplitude_v,
                start_hz,
                stop_hz,
                points_per_decade,
            } => {
                if amplitude_v <= 0.
                    || start_hz <= 0.
                    || stop_hz < start_hz
                    || !(1..=100_000).contains(&points_per_decade)
                    || !within_budget(
                        (stop_hz.log10() - start_hz.log10()) * points_per_decade as f64,
                    )
                {
                    return Err(
                        "交流幅值、起始频率和点数须为正，终止频率不得低于起始频率，最多 100000 点"
                            .into(),
                    );
                }
                Ok((
                    format!("DC {bias_v:e} AC {amplitude_v:e}"),
                    format!(".ac dec {points_per_decade} {start_hz:e} {stop_hz:e}"),
                ))
            }
            Self::Noise {
                bias_v,
                start_hz,
                stop_hz,
                points_per_decade,
            } => {
                let node = output.filter(|s| *s != "0").ok_or(NOISE_PROBE)?;
                if start_hz <= 0.
                    || stop_hz < start_hz
                    || !(1..=100_000).contains(&points_per_decade)
                    || !within_budget(
                        (stop_hz.log10() - start_hz.log10()) * points_per_decade as f64,
                    )
                {
                    return Err(
                        "噪声分析的起始频率和点数须为正，终止频率不得低于起始频率，最多 100000 点"
                            .into(),
                    );
                }
                Ok((
                    format!("DC {bias_v:e} AC 1"),
                    format!(
                        ".noise V({node}) VDRIVE dec {points_per_decade} {start_hz:e} {stop_hz:e}"
                    ),
                ))
            }
            Self::Tran {
                voltage_v,
                rise_s,
                step_s,
                stop_s,
            } => {
                if step_s <= 0.
                    || stop_s <= 0.
                    || !(0.0..=stop_s).contains(&rise_s)
                    || !within_budget(stop_s / step_s)
                {
                    return Err(
                        "瞬态输出间隔和终止时间须为正，上升时间须在 0 到终止时间内，最多 100000 点"
                            .into(),
                    );
                }
                let drive = if rise_s == 0. {
                    format!("DC 0 PWL(0 {voltage_v:e} {stop_s:e} {voltage_v:e})")
                } else {
                    format!("DC 0 PWL(0 0 {rise_s:e} {voltage_v:e})")
                };
                Ok((drive, format!(".tran {step_s:e} {stop_s:e}")))
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Probes {
    voltage: Option<String>,
    current: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Supply {
    net: String,
    voltage_v: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Setup {
    #[serde(rename = "document_id")]
    _document_id: Option<String>,
    #[serde(rename = "expected_revision")]
    _expected_revision: Option<u64>,
    #[serde(default)]
    references: Vec<String>,
    drive: String,
    ground: String,
    supply: Option<Supply>,
    analysis: Analysis,
    probes: Probes,
    study: Option<engine::study::Settings>,
    #[serde(default = "preview_default")]
    preview: bool,
    expected_fingerprint: Option<String>,
}

const NOISE_PROBE: &str = "噪声分析仅支持一个非接地电压探针";

fn preview_default() -> bool {
    true
}

fn rows<'a>(obj: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    obj[key].as_array().into_iter().flatten()
}

pub(super) fn simulate(session: &DesignSession, doc: &Document, params: &Value) -> Result<Value> {
    let setup: Setup =
        serde_json::from_value(params.clone()).map_err(|e| format!("电路仿真参数无效 · {e}"))?;
    if matches!(setup.analysis, Analysis::Noise { .. }) {
        if setup.study.is_some() {
            return Err("噪声分析暂不支持参数研究".into());
        }
        if setup.probes.voltage.is_none() || setup.probes.current.is_some() {
            return Err(NOISE_PROBE.into());
        }
    } else if setup.probes.voltage.is_none() && setup.probes.current.is_none() {
        return Err("至少选择一个电压或电流探针".into());
    }
    let data = &doc.file.data;
    let nl = exchange::netlist(data)?;
    let erc = exchange::check_erc(Some(session), data, &nl)?;
    if let Some(d) = rows(&erc, "diagnostics").find(|d| d["severity"] == "error") {
        return Err(format!(
            "原理图电气检查未通过 · {}",
            d["message"].as_str().unwrap_or_default()
        ));
    }
    let audit = parts::audit(session, doc)?;
    if let Some(message) = audit["library_error"].as_str() {
        return Err(format!("无法确认自有器件库 · {message}"));
    }
    let circuit = topology::compile(&setup, data, &nl, &audit)?;
    let deck = &circuit.deck;
    let spice = circuit.has_spice;
    let total = rows(&audit, "items").count();
    let partial = circuit.components.len() < total;
    // The session's document ID is ephemeral. The electrical revision and
    // connectivity must instead match when preflight and solve use separate CLIs.
    let mut report = json!({
        "format":"pcbcraft.circuit/1", "revision":doc.file.revision,
        "design_id":data["design_id"],"basis":if spice {"spice"}else{"nominal"},"supply":setup.supply,"library":audit["library"],
        "commit":audit["commit"], "total":total, "partial":partial,
        "analysis":setup.analysis, "drive":setup.drive, "ground":setup.ground,
        "probes":setup.probes,"deck":deck,"nodes":circuit.nodes,
        "components":circuit.components,"boundary":circuit.boundary,
        "erc_warnings":rows(&erc,"diagnostics").filter(|v| v["severity"]=="warning").collect::<Vec<_>>(),
        "schematic_sha256":format!("{:x}",Sha256::digest(data.to_string().as_bytes())),
    });
    let plan = setup
        .study
        .as_ref()
        .map(|settings| settings.prepare(&circuit, deck, &setup.analysis, &mut report))
        .transpose()?;
    let hash = format!("{:x}", Sha256::digest(report.to_string().as_bytes()));
    if let Some(expected) = &setup.expected_fingerprint
        && expected != &hash
    {
        return Err("原理图、器件库、工况或探针已更改，请重新检查电路".into());
    }
    report["fingerprint"] = json!(hash);
    report["document_id"] = json!(doc.id);
    report["preview"] = json!(setup.preview);
    // Solver metadata is evidence from this invocation, not an electrical
    // design input. Noise previews always verify support in the local engine.
    let mut matrix = plan.as_ref().and_then(|p| p.matrix);
    if setup.preview && plan.is_none() {
        matrix = engine::check(deck, &setup.analysis, &circuit)?;
    }
    if !setup.preview {
        if spice && setup.expected_fingerprint.is_none() {
            return Err("SPICE 模型须先预检端口和来源后传入 expected_fingerprint".into());
        }
        if partial && setup.expected_fingerprint.is_none() {
            return Err(
                "局部试算需先检查电路，确认省略的负载按开路处理后传入 expected_fingerprint".into(),
            );
        }
        if let Some(plan) = plan {
            if setup.expected_fingerprint.is_none() {
                return Err(
                    "参数研究须先确认器件、探针与运行次数后传入 expected_fingerprint".into(),
                );
            }
            let (nominal, study_result) = plan.solve(deck, &setup.analysis, &circuit)?;
            report["result"] = nominal;
            report["study_result"] = study_result;
        } else {
            let (result, info) = engine::solve(deck, &setup.analysis, &circuit)?;
            report["result"] = result;
            matrix = info;
        }
    }
    if let Some(info) = matrix {
        report["matrix"] = json!(info);
    }
    Ok(report)
}

pub(super) fn coverage(session: &DesignSession, doc: &Document, p: &Value) -> Result<Value> {
    if doc.file.kind != "sch" {
        return Err("请先打开原理图".into());
    }
    let references = p
        .get("references")
        .map(|r| serde_json::from_value::<Vec<String>>(r.clone()))
        .transpose()
        .map_err(|_| "references 必须为位号数组")?
        .unwrap_or_default();
    let data = &doc.file.data;
    let netlist = exchange::netlist(data)?;
    let audit = parts::audit(session, doc)?;
    let mut result = topology::coverage(data, &netlist, &audit, &references)?;
    result["document_id"] = json!(&doc.id);
    result["revision"] = json!(doc.file.revision);
    Ok(result)
}
