//! The native solver accepts shared parameter bags. Workflows use one mode per
//! case, so reject ignored fields (especially misspelled targets and limits).
use super::{Gauge, Value, number, text};

fn allowed(key: &str, mode: &str) -> bool {
    match key {
        "mode" | "backend" => true,
        "signal_net" | "from_pad" | "to_pad" | "negative_net" | "negative_from_pad"
        | "negative_to_pad" | "ground_net" | "dielectric_mm" => matches!(mode, "si" | "emc"),
        "driver_model" | "er" | "source_ohm" | "load_ohm" | "load_pf" | "rise_ns" | "step_v"
        | "branch_load_pf" | "receiver_model" | "require_overshoot" => mode == "si",
        "probe_mm" | "probe_samples" | "signal_current_ma" => mode == "emc",
        "copper_um" => mode != "emc",
        "pi_model" | "sheet_cells" | "net" | "source" | "loads" | "via_plating_um"
        | "copper_temp_c" => {
            matches!(mode, "pi" | "thermal")
        }
        "heat_sources" | "ambient_c" | "convection_w_m2k" | "duration_s" | "frames" => {
            mode == "thermal"
        }
        _ => false,
    }
}

fn quantity(rows: &Value, id: &str, key: &str) -> Result<bool, String> {
    let mut positive = false;
    for row in rows
        .as_array()
        .filter(|a| a.len() <= 1024)
        .ok_or("电流负载或热源需为不超过 1024 项的数组")?
    {
        text(row, id)?;
        for k in row.as_object().ok_or("负载或热源需要对象")?.keys() {
            if k != id && k != key && !(key == "watts" && k == "heat_capacity_j_k") {
                return Err(format!("未识别的负载或热源字段 {k}"));
            }
        }
        let value = number(row, key)?;
        if !(0.0..=1e4).contains(&value) {
            return Err(format!("{key} 需在 0 至 10000 内"));
        }
        positive |= value > 0.;
    }
    Ok(positive)
}

pub(super) fn check(case: &Value, schema: &[Gauge]) -> Result<(), String> {
    for key in case.as_object().ok_or("工况必须为对象")?.keys() {
        if !matches!(key.as_str(), "name" | "params" | "targets") {
            return Err(format!("未识别的仿真工况字段 {key}"));
        }
    }
    let p = &case["params"];
    let mode = text(p, "mode")?;
    for key in p.as_object().ok_or("仿真 params 必须为对象")?.keys() {
        if !allowed(key, mode)
            && !schema
                .iter()
                .any(|m| key.strip_prefix("max_") == Some(m.key))
        {
            return Err(format!("{mode} 不支持仿真参数 {key}"));
        }
    }
    if p.get("backend").is_some_and(|v| v != "auto" && v != "cpu") {
        return Err("设计任务使用 cpu 仿真后端".into());
    }
    if mode == "si" {
        super::engineering::driver::resolve(p)?;
        super::engineering::si_assessment::validate(p)?;
    }
    if matches!(mode, "si" | "emc") {
        if p.get("branch_load_pf").is_some() && !(0.0..=1e4).contains(&number(p, "branch_load_pf")?)
        {
            return Err("branch_load_pf 需在 0 至 10000 pF 内，开路填 0".into());
        }
        let signal = text(p, "signal_net")?;
        if text(p, "from_pad")? == text(p, "to_pad")? {
            return Err("信号起点和终点必须不同".into());
        }
        if p.get("ground_net").is_some() {
            text(p, "ground_net")?;
        }
        if ["negative_net", "negative_from_pad", "negative_to_pad"]
            .iter()
            .any(|&k| p.get(k).is_some())
        {
            if text(p, "negative_net")? == signal {
                return Err("差分两路需要不同的网络".into());
            }
            if text(p, "negative_from_pad")? == text(p, "negative_to_pad")? {
                return Err("负端起点和终点必须不同".into());
            }
        }
        return Ok(());
    }
    let heat = p
        .get("heat_sources")
        .map(|v| quantity(v, "reference", "watts"))
        .transpose()?
        .unwrap_or(false);
    let load = p
        .get("loads")
        .map(|v| quantity(v, "pad", "current_a"))
        .transpose()?
        .unwrap_or(false);
    if mode == "pi" || load || p.get("net").is_some() || p.get("source").is_some() {
        text(p, "net")?;
        text(p, "source")?;
        if !load {
            return Err("电源工况需指定正负载电流".into());
        }
    }
    if (p.get("pi_model").is_some() && (p["pi_model"] != "sheet" || !load))
        || p.get("sheet_cells")
            .is_some_and(|v| !load || v.as_u64().is_none_or(|n| !(64..=512).contains(&n)))
    {
        return Err("铜面求解需要电流负载、pi_model=sheet 及可选 64～512 的 sheet_cells".into());
    }
    if !load && !heat {
        return Err("热工况需指定发热器件功率或电流负载".into());
    }
    Ok(())
}
