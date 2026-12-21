//! Bind schematic references to generated passive elements. Never pass a
//! user-supplied SPICE name through to the solver, even for subcircuits.
use super::super::{Analysis, Result, topology::Circuit};
use super::{INVALID, Matrix, executable, grid, invoke, matrix, validate};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, path::PathBuf, time::Duration};

const CHECK: &str = "circuitcraft.study-check/1";
const REPORT: &str = "circuitcraft.study/1";

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Sweep,
    Corners,
    MonteCarlo,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Probe {
    Voltage,
    Current,
}

#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Measure {
    Last,
    Min,
    Max,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    reference: String,
    tolerance_pct: f64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Settings {
    kind: Mode,
    parts: Vec<Part>,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    samples: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<u32>,
    probe: Probe,
    measure: Measure,
    #[serde(skip_serializing_if = "Option::is_none")]
    lower: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    upper: Option<f64>,
}

pub(in super::super) struct Plan<'a> {
    pub(in super::super) matrix: Option<Matrix>,
    settings: &'a Settings,
    exe: PathBuf,
    request: String,
    target: String,
    digest: String,
    version: String,
    runs: usize,
    nominal_si: Vec<f64>,
}

impl Settings {
    fn count(&self) -> Result<usize> {
        if self.lower.zip(self.upper).is_some_and(|(a, b)| a > b) {
            return Err("合格下限不能高于上限".into());
        }
        match (
            self.kind,
            self.parts.len(),
            self.points,
            self.samples,
            self.seed,
        ) {
            (Mode::Corners, n @ 1..=8, None, None, None) => Ok(1 << n),
            (Mode::Sweep, 1, Some(n @ 2..=1001), None, None)
            | (Mode::MonteCarlo, 1..=32, None, Some(n @ 2..=4096), Some(_)) => Ok(n),
            (Mode::Sweep, ..) => {
                Err("参数扫描限 1 个器件、2 至 1001 个点，不接受 samples 和 seed".into())
            }
            (Mode::Corners, ..) => {
                Err("容差角点限 1 至 8 个器件，不接受 points、samples 和 seed".into())
            }
            (Mode::MonteCarlo, ..) => Err(
                "蒙特卡洛限 1 至 32 个器件、2 至 4096 个样本和一个无符号 32 位种子，不接受 points"
                    .into(),
            ),
        }
    }

    pub(in super::super) fn prepare<'a>(
        &'a self,
        circuit: &Circuit,
        deck: &str,
        analysis: &Analysis,
        report: &mut Value,
    ) -> Result<Plan<'a>> {
        let runs = self.count()?;
        let target = match self.probe {
            Probe::Voltage => &circuit.voltage,
            Probe::Current => &circuit.current,
        }
        .as_deref()
        .ok_or("请先设置参数研究使用的探针")?;
        let mut study = json!(self);
        let mut nominal_si = Vec::new();
        let mut seen = BTreeSet::new();
        for (j, p) in self.parts.iter().enumerate() {
            let name = &p.reference;
            if !seen.insert(name) {
                return Err(format!("参数研究包含重复位号 · {name}"));
            }
            if !(p.tolerance_pct > 0. && p.tolerance_pct < 100.) {
                return Err(format!("容差必须大于 0% 且小于 100% · {name}"));
            }
            let (id, si) = circuit
                .components
                .iter()
                .find_map(|c| c.passive(name))
                .ok_or_else(|| format!("仅支持所选电路内的非零 R、L、C · {name}"))?;
            study["parts"][j]["reference"] = json!(id);
            nominal_si.push(si);
        }
        let request = json!({"netlist":deck,"target":target,"study":study}).to_string();
        let digest = format!("{:x}", Sha256::digest(request.as_bytes()));
        let exe = executable()?;
        let samples = grid(analysis)?.2.len();
        let check = invoke(&exe, "check-study", &request, Duration::from_secs(10))?;
        let version = check["version"].as_str().ok_or(INVALID)?;
        if check["format"] != CHECK
            || check["input_sha256"] != digest
            || check["runs"] != runs
            || check["samples"] != samples
            || version.trim().is_empty()
            || version.len() > 80
            || version.chars().any(char::is_control)
        {
            return Err(INVALID.into());
        }
        report["study"] = json!(self);
        report["study_runs"] = json!(runs);
        report["study_samples"] = json!(samples);
        report["study_version"] = json!(version);
        report["study_sha256"] = json!(digest);
        Ok(Plan {
            matrix: matrix(&check, (!circuit.has_spice).then_some(circuit.unknowns))?,
            settings: self,
            exe,
            request,
            target: target.to_owned(),
            digest,
            version: version.to_owned(),
            runs,
            nominal_si,
        })
    }

    fn nominal(&self, result: &Value) -> Result<f64> {
        let key = match self.probe {
            Probe::Voltage => "voltage",
            Probe::Current => "current",
        };
        let trace = result[key].as_array().ok_or(INVALID)?;
        let mut value = None;
        for sample in trace {
            let y = if let Some(pair) = sample.as_array() {
                pair[0]
                    .as_f64()
                    .ok_or(INVALID)?
                    .hypot(pair[1].as_f64().ok_or(INVALID)?)
            } else {
                number(sample)?
            };
            let prev = value.unwrap_or(y);
            value = Some(match self.measure {
                Measure::Last => y,
                Measure::Min => y.min(prev),
                Measure::Max => y.max(prev),
            });
        }
        value.ok_or_else(|| INVALID.into())
    }

    fn check_value(&self, row: &Value) -> Result<(f64, usize)> {
        let v = number(&row["value"])?;
        let pass = row.get("pass").ok_or(INVALID)?;
        if self.lower.is_none() && self.upper.is_none() {
            if !pass.is_null() {
                return Err(INVALID.into());
            }
            return Ok((v, 0));
        }
        let ok = pass.as_bool().ok_or(INVALID)?;
        let inside = self.lower.is_none_or(|lo| v >= lo) && self.upper.is_none_or(|hi| v <= hi);
        // Independent JSON readers can differ by the last mantissa bit.
        if ok != inside
            && ![self.lower, self.upper]
                .into_iter()
                .flatten()
                .any(|limit| near(v, limit))
        {
            return Err(INVALID.into());
        }
        Ok((v, usize::from(ok)))
    }
}

fn number(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|x| x.is_finite())
        .ok_or_else(|| INVALID.into())
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * a.abs().max(b.abs())
}

impl Plan<'_> {
    pub(in super::super) fn solve(
        &self,
        deck: &str,
        analysis: &Analysis,
        circuit: &Circuit,
    ) -> Result<(Value, Value)> {
        let mut reply = invoke(&self.exe, "study", &self.request, Duration::from_secs(30))?;
        if reply["format"] != REPORT
            || reply["input_sha256"] != self.digest
            || reply["target"] != self.target
            || reply["nominal"]["version"] != self.version
            || matrix(&reply, None)? != self.matrix
            || matrix(&reply["nominal"], None)? != self.matrix
        {
            return Err(INVALID.into());
        }
        let result = validate(
            &reply["nominal"],
            deck,
            analysis,
            circuit.voltage.as_deref(),
            circuit.current.as_deref(),
        )?;
        self.validate_results(&reply["study_result"], &result)?;
        Ok((result, reply["study_result"].take()))
    }

    fn validate_parameters(&self, row: &Value, i: usize) -> Result<()> {
        let values = row["values_si"].as_array().ok_or(INVALID)?;
        if values.len() != self.nominal_si.len() {
            return Err(INVALID.into());
        }
        for (j, v) in values.iter().enumerate() {
            let n = self.nominal_si[j];
            let f = self.settings.parts[j].tolerance_pct / 100.;
            let x = number(v)?;
            let valid = match self.settings.kind {
                Mode::Sweep => near(
                    x,
                    n * (1. + f * (2. * i as f64 / (self.runs - 1) as f64 - 1.)),
                ),
                Mode::Corners => near(x, n * if i & (1 << j) == 0 { 1. - f } else { 1. + f }),
                Mode::MonteCarlo => {
                    // Reconstruct this row and column from the public v1 stream.
                    // Range checks alone cannot detect a stale seed or shuffled rows.
                    let seed = self.settings.seed.ok_or(INVALID)?;
                    let mut hash = Sha256::new();
                    hash.update(b"circuitcraft.uniform/1");
                    for word in [seed, i as u32, j as u32] {
                        hash.update(word.to_be_bytes());
                    }
                    let mut first = [0_u8; 8];
                    first.copy_from_slice(&hash.finalize()[..8]);
                    let draw = (u64::from_be_bytes(first) >> 11) as f64 / (1_u64 << 52) as f64 - 1.;
                    near(x, n * (1. + f * draw))
                }
            };
            if !valid || x <= 0. {
                return Err(INVALID.into());
            }
        }
        Ok(())
    }

    fn validate_results(&self, data: &Value, result: &Value) -> Result<()> {
        let unit = match self.settings.probe {
            Probe::Voltage => "V",
            Probe::Current => "A",
        };
        let rows = data["rows"].as_array().ok_or(INVALID)?;
        if rows.len() != self.runs
            || data["unit"] != unit
            || !near(number(&data["nominal"])?, self.settings.nominal(result)?)
        {
            return Err(INVALID.into());
        }
        let mut values = Vec::with_capacity(self.runs);
        let mut passed = 0;
        for (i, row) in rows.iter().enumerate() {
            self.validate_parameters(row, i)?;
            let (v, count) = self.settings.check_value(row)?;
            passed += count;
            values.push(v);
        }
        let sum = &data["summary"];
        let expected = if self.settings.lower.is_some() || self.settings.upper.is_some() {
            json!(passed)
        } else {
            Value::Null
        };
        if sum.get("passed") != Some(&expected) {
            return Err(INVALID.into());
        }
        values.sort_by(f64::total_cmp);
        let n = self.runs as f64;
        let quantile = |q: f64| {
            let pos = q * (n - 1.);
            (1. - pos.fract()) * values[pos.floor() as usize]
                + pos.fract() * values[pos.ceil() as usize]
        };
        let scale = values[0].abs().max(values[self.runs - 1].abs());
        let mean = values.iter().map(|x| x / n).sum::<f64>();
        let stddev = values.iter().fold(0_f64, |a, x| a.hypot(x - mean)) / n.sqrt();
        for (key, x) in [
            ("min", values[0]),
            ("max", values[self.runs - 1]),
            ("mean", mean),
            ("stddev", stddev),
            ("p05", quantile(0.05)),
            ("p50", quantile(0.5)),
            ("p95", quantile(0.95)),
        ] {
            if !x.is_finite() || (number(&sum[key])? - x).abs() > 1e-10 * scale {
                return Err(INVALID.into());
            }
        }
        if number(&sum["stddev"])? < 0. {
            return Err(INVALID.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(settings: &Settings) -> Plan<'_> {
        Plan {
            matrix: None,
            settings,
            exe: PathBuf::new(),
            request: String::new(),
            target: "N1".into(),
            digest: String::new(),
            version: "0.3.0".into(),
            runs: settings.count().unwrap(),
            nominal_si: vec![10_000.],
        }
    }

    #[test]
    fn rejects_partial_or_inconsistent_study_results() {
        let settings: Settings = serde_json::from_value(json!({"kind":"corners",
            "parts":[{"reference":"R7","tolerance_pct":5}],"probe":"voltage",
            "measure":"max","lower":4.25}))
        .unwrap();
        let plan = plan(&settings);
        let result = json!({"voltage":[[3.,4.],[0.,1.]]});
        let data = json!({"unit":"V","nominal":5.,
            "rows":[{"values_si":[9500.],"value":4.,"pass":false},
                    {"values_si":[10500.],"value":6.,"pass":true}],
            "summary":{"min":4.,"max":6.,"mean":5.,"stddev":1.,
                "p05":4.1,"p50":5.,"p95":5.9,"passed":1}});
        plan.validate_results(&data, &result).unwrap();
        for (field, change) in [
            ("/nominal", json!(1.)),
            ("/unit", json!("A")),
            ("/rows", json!([data["rows"][0]])),
            ("/rows/0/values_si", json!([10500.])),
            ("/rows/1/pass", json!(false)),
            ("/rows/1/value", Value::Null),
            ("/summary/mean", json!(5.1)),
            ("/summary/stddev", json!(-1.)),
            ("/summary/p95", json!(5.5)),
            ("/summary/passed", json!(2)),
        ] {
            let mut broken = data.clone();
            *broken.pointer_mut(field).unwrap() = change;
            assert!(plan.validate_results(&broken, &result).is_err(), "{field}");
        }
    }

    #[test]
    fn random_rows_must_match_seed_and_position_even_inside_tolerance() {
        let mut settings: Settings = serde_json::from_value(json!({"kind":"monte_carlo",
            "parts":[{"reference":"R7","tolerance_pct":5}],"probe":"current",
            "measure":"min","samples":64,"seed":42}))
        .unwrap();
        let row = json!({"values_si":[10_400.311_308_197_32]});
        plan(&settings).validate_parameters(&row, 0).unwrap();
        assert!(plan(&settings).validate_parameters(&row, 1).is_err());
        settings.seed = Some(43);
        assert!(plan(&settings).validate_parameters(&row, 0).is_err());
    }
}
