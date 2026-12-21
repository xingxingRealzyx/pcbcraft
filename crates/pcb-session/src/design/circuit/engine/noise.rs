//! Noise returns two single-sided density spectra and a list of integrated
//! generators. Check their identity and units before exposing schematic names.
use super::INVALID;
use crate::design::circuit::Result;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn magnitude(v: &Value) -> Result<f64> {
    v.as_f64()
        .filter(|x| x.is_finite() && *x >= 0.)
        .ok_or_else(|| INVALID.into())
}

fn close(a: f64, b: f64) -> bool {
    a.is_finite() && b.is_finite() && (a - b).abs() <= 1e-9 * a.max(b)
}

fn mechanism(element: &str, code: &str) -> bool {
    match element.as_bytes()[0].to_ascii_lowercase() {
        b'r' => code == "thermal",
        b'd' => matches!(code, "shot" | "flicker"),
        b'm' => matches!(code, "channel_thermal" | "flicker"),
        b'q' => matches!(code, "collector_shot" | "base_shot" | "flicker"),
        b'a' => matches!(
            code,
            "voltage_white" | "voltage_flicker" | "plus_current" | "minus_current"
        ),
        _ => false,
    }
}

fn contributions(run: &Value, sources: &BTreeMap<String, &str>, rms: f64) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut seen = BTreeSet::new();
    let mut sum = 0_f64;
    let mut last = f64::INFINITY;
    for item in run["contributions"].as_array().ok_or(INVALID)? {
        let element = item["element"].as_str().ok_or(INVALID)?;
        let reference = sources.get(element).ok_or(INVALID)?;
        let code = item["mechanism"].as_str().ok_or(INVALID)?;
        let value = magnitude(&item["output_rms_v"])?;
        if value > last || !mechanism(element, code) || !seen.insert((element, code)) {
            return Err(INVALID.into());
        }
        last = value;
        // The engine integrates each generator independently. Interpolating
        // the summed spectrum would give a different result between points.
        sum = sum.hypot(value);
        rows.push(json!({"element":element, "reference":reference,
            "mechanism":code, "output_rms_v":value}));
    }
    if !close(sum, rms) {
        return Err(INVALID.into());
    }
    Ok(rows)
}

pub(super) fn validate(
    version: &str,
    run: &Value,
    axis: &[f64],
    probe: &str,
    sources: &BTreeMap<String, &str>,
) -> Result<Value> {
    if probe == "0"
        || run["output"] != probe
        || run["reference"] != "0"
        || run["source"] != "VDRIVE"
        || run["input_unit"] != "V"
        || run.get("voltages_v").is_some()
        || run.get("currents_a").is_some()
        || axis.is_empty()
    {
        return Err(INVALID.into());
    }
    let trace = |name: &str| {
        run[name]
            .as_array()
            .filter(|v| v.len() == axis.len())
            .ok_or(INVALID)
    };
    let gain = trace("gain")?;
    let output = trace("output_v_per_sqrt_hz")?;
    let input = trace("input_per_sqrt_hz")?;
    let (mut min_gain, mut max_gain) = (f64::INFINITY, 0_f64);
    for ((g, out), sample) in gain.iter().zip(output).zip(input) {
        let (g, out) = (magnitude(g)?, magnitude(out)?);
        min_gain = min_gain.min(g);
        max_gain = max_gain.max(g);
        if g <= 1e-15 {
            if !sample.is_null() {
                return Err(INVALID.into());
            }
        } else if !close(out / g, magnitude(sample)?) {
            return Err(INVALID.into());
        }
    }
    let rms = magnitude(&run["output_rms_v"])?;
    let referred = run.get("input_rms").ok_or(INVALID)?;
    let zero_gain = min_gain <= 1e-15;
    let single = axis.len() == 1;
    if single && rms != 0. || zero_gain != referred.is_null() {
        return Err(INVALID.into());
    }
    if !zero_gain {
        let input_rms = magnitude(referred)?;
        // Referred power uses the same positive quadrature with every term
        // divided by squared gain. Bound it even when gain varies in-band.
        if input_rms < rms / max_gain * (1. - 1e-9) || input_rms > rms / min_gain * (1. + 1e-9) {
            return Err(INVALID.into());
        }
    }
    let mut warnings = BTreeSet::new();
    for entry in run["warnings"].as_array().ok_or(INVALID)? {
        let code = entry.as_str().ok_or(INVALID)?;
        if code.is_empty()
            || code.len() > 80
            || !code.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            || !warnings.insert(code)
        {
            return Err(INVALID.into());
        }
    }
    if warnings.contains("single_point") != single || warnings.contains("zero_gain") != zero_gain {
        return Err(INVALID.into());
    }
    let rows = contributions(run, sources, rms)?;
    Ok(json!({
        "kind":"noise", "version":version, "axis":axis, "gain":gain,
        "output_v_per_sqrt_hz":output, "input_per_sqrt_hz":input,
        "output_rms_v":rms, "input_rms":referred, "contributions":rows, "warnings":warnings,
    }))
}
