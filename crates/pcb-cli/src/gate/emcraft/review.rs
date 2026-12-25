//! Check the native data again on read. Never accept an agent-supplied score.
use super::{previous, same_model};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub(super) struct Window {
    start_mhz: f64,
    stop_mhz: f64,
    target_mhz: f64,
    points: usize,
    z0_ohm: f64,
    port_mm: [f64; 2],
}

#[derive(Deserialize)]
pub(super) struct Limits {
    band_start_mhz: Option<f64>,
    band_stop_mhz: Option<f64>,
    max_s11_db: f64,
    min_efficiency_pct: Option<f64>,
    min_peak_gain_dbi: Option<f64>,
}

pub(super) fn check_config(model: &Value, config: &Value) -> Result<(Window, Limits), String> {
    if model["model"] != "pcb_fdtd" || model["format"] != "emcraft/1" || !model["coax"].is_null() {
        return Err("需要 EMCraft PCB 板端模型，暂不接受同轴参考面转换".into());
    }
    previous(&model["mesh"])?;
    for key in [
        "start_mhz",
        "stop_mhz",
        "points",
        "target_mhz",
        "reference_ohm",
        "mesh",
        "port_width_mm",
    ] {
        let field = if key == "reference_ohm" {
            "z0_ohm"
        } else {
            key
        };
        let Some(expected) = config.get(key) else {
            continue;
        };
        if !model.get(field).map_or_else(
            || super::default_field(field, expected),
            |value| same_model(expected, value),
        ) {
            return Err(format!("EMCraft 模型与计划参数 {key} 不一致"));
        }
    }
    let w =
        Window::deserialize(model).map_err(|e| format!("EMCraft 模型缺失端口或扫频设置 · {e}"))?;
    let limits = Limits::deserialize(config).map_err(|e| format!("天线性能限值无效 · {e}"))?;
    let start = limits.band_start_mhz.unwrap_or(w.start_mhz);
    let stop = limits.band_stop_mhz.unwrap_or(w.stop_mhz);
    if !(100.0..=20000.).contains(&w.start_mhz)
        || w.stop_mhz > 20000.
        || w.stop_mhz > w.start_mhz * 3.
        || w.stop_mhz - w.start_mhz < 0.01 - 1e-9
        || !(3..=1001).contains(&w.points)
        || !(1.0..=1000.).contains(&w.z0_ohm)
        || start < w.start_mhz
        || stop > w.stop_mhz
        || start >= stop
        || !(start..=stop).contains(&w.target_mhz)
        || limits.max_s11_db >= 0.
        || limits
            .min_efficiency_pct
            .is_some_and(|v| !(0.0..=100.).contains(&v))
    {
        return Err("天线工作频段、目标频点、阻抗、采样点数或性能限值不合理".into());
    }
    Ok((w, limits))
}

#[derive(Deserialize)]
struct Sample {
    mhz: f64,
    s11_db: f64,
    s11_re: f64,
    s11_im: f64,
    r_ohm: f64,
    x_ohm: f64,
}

fn close(x: f64, y: f64) -> bool {
    (x - y).abs() <= 1e-8 * (1. + y.abs())
}

impl Sample {
    fn check(&self, mhz: f64, z0: f64) -> Result<(), String> {
        let (x, y) = (self.s11_re, self.s11_im);
        let rho = x.hypot(y);
        let norm = (1. - x).powi(2) + y * y;
        if (self.mhz - mhz).abs() > 1e-8
            || rho >= 1.
            || !close(20. * rho.max(1e-15).log10(), self.s11_db)
            || !close(z0 * (1. - x * x - y * y) / norm, self.r_ohm)
            || !close(2. * z0 * y / norm, self.x_ohm)
        {
            return Err(format!(
                "EMCraft {mhz} MHz 的频率、复数反射系数与阻抗数据不一致"
            ));
        }
        Ok(())
    }
}

fn sweep(data: &Value, w: &Window) -> Result<Vec<Sample>, String> {
    let points = Vec::<Sample>::deserialize(data)
        .map_err(|e| format!("EMCraft 复数扫频数据不完整 · {e}"))?;
    if points.len() != w.points {
        return Err("EMCraft 采样点数与计划不一致".into());
    }
    for (i, s) in points.iter().enumerate() {
        s.check(
            w.start_mhz + (w.stop_mhz - w.start_mhz) * i as f64 / (w.points - 1) as f64,
            w.z0_ohm,
        )?;
    }
    Ok(points)
}

fn number(v: &Value, k: &str) -> Result<f64, String> {
    v[k].as_f64()
        .ok_or_else(|| format!("EMCraft 报告缺少数值 {k}"))
}

fn geometry_ok(g: &Value) -> bool {
    g["pass"] == true
        && ["missing", "disconnected", "shared_nodes", "unresolved_gaps"]
            .iter()
            .all(|k| g[k] == 0)
}

fn grid_valid(grid: &Value, steps: &Value) -> bool {
    steps.as_u64().is_some_and(|s| s > 0)
        && grid
            .as_array()
            .is_some_and(|g| g.len() == 3 && g.iter().all(|x| x.as_u64().is_some_and(|n| n > 0)))
}

// The same valley and phase criteria as EMCraft's adjacent-level comparison.
// Compute from the two sweeps instead of trusting only the summary flags.
fn interior_dip(samples: &[Sample]) -> Option<f64> {
    let best = samples
        .iter()
        .min_by(|a, b| a.s11_db.total_cmp(&b.s11_db))?;
    (samples.first()?.s11_db > best.s11_db && samples.last()?.s11_db > best.s11_db)
        .then_some(best.mhz)
}

fn check_convergence(
    raw: &Value,
    w: &Window,
    samples: &[Sample],
    blockers: &mut Vec<String>,
) -> Result<Option<Vec<Sample>>, String> {
    let level = &raw["project"]["mesh"];
    let c = &raw["convergence"];
    let Some(coarse) = previous(level)? else {
        if !c.is_null() {
            return Err("预览网格没有前一档，报告的收敛对照无效".into());
        }
        blockers.push("预览仅求解一档，尚未验证空间网格收敛".into());
        return Ok(None);
    };
    if c["fine_mesh"] != *level
        || c["coarse_mesh"] != coarse
        || c["adaptive"] != false
        || !grid_valid(&c["coarse_grid"], &c["coarse_steps"])
    {
        return Err("缺少所选网格与相邻粗网格的有效对照".into());
    }
    let lower = sweep(&c["coarse_samples"], w)?;
    let mut max_db = 0f64;
    let mut max_gamma = 0f64;
    for (a, b) in samples.iter().zip(&lower) {
        max_db = max_db.max((a.s11_db - b.s11_db).abs());
        max_gamma = max_gamma.max((a.s11_re - b.s11_re).hypot(a.s11_im - b.s11_im));
    }
    if !close(max_db, number(c, "max_delta_db")?)
        || !close(max_gamma, number(c, "max_complex_delta")?)
    {
        return Err("EMCraft 网格差异与逐频点结果不一致".into());
    }
    let step = (w.stop_mhz - w.start_mhz) / (w.points - 1) as f64;
    let shift_ok = interior_dip(samples)
        .zip(interior_dip(&lower))
        .is_some_and(|(a, b)| {
            (a - b).abs() <= step.max(0.0025 * (w.start_mhz + w.stop_mhz)) + 1e-9
        });
    let coarse_tail = number(c, "coarse_tail_db")?;
    if !shift_ok
        || c["passed"] != true
        || c["temporal_ok"] != true
        || c["spatial_ok"] != true
        || c["coarse_converged"] != true
        || coarse_tail >= -40.
        || !geometry_ok(&c["coarse_geometry"])
        || c["interior_minima"] != true
        || max_db > 0.5
        || max_gamma > 0.05
    {
        blockers.push("EMCraft 相邻网格或两档时域收敛检查未通过".into());
    }
    let usable = c["temporal_ok"] == true
        && c["coarse_converged"] == true
        && coarse_tail < -40.
        && geometry_ok(&c["coarse_geometry"]);
    Ok(usable.then_some(lower))
}

fn pattern(f: &Value) -> Result<(), String> {
    let size = |key: &str| -> Result<usize, String> {
        f[key]
            .as_array()
            .filter(|a| !a.is_empty() && a.iter().all(Value::is_number))
            .map(Vec::len)
            .ok_or_else(|| format!("EMCraft 方向图 {key} 缺失或无效"))
    };
    let count = size("theta_deg")? * size("phi_deg")?;
    for k in ["gain_dbi", "realized_gain_dbi", "directivity_dbi"] {
        if count < 4 || size(k)? != count {
            return Err(format!("EMCraft 方向图 {k} 采样维度不一致"));
        }
        let peak = f[k]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .fold(f64::NEG_INFINITY, f64::max);
        if !close(peak, number(f, &format!("peak_{k}"))?) {
            return Err(format!("EMCraft 方向图 {k} 峰值不一致"));
        }
    }
    Ok(())
}

fn radiation(
    f: &Value,
    target: &Sample,
    limits: &Limits,
    blockers: &mut Vec<String>,
) -> Result<bool, String> {
    pattern(f)?;
    let accepted = number(f, "accepted_w")?;
    let radiated = number(f, "radiated_w")?;
    let flux = number(f, "flux_w")?;
    let error = number(f, "power_error_pct")?;
    let efficiency = number(f, "efficiency_pct")?;
    if (number(f, "mhz")? - target.mhz).abs() > 1e-8
        || accepted <= 0.
        || radiated <= 0.
        || !close(accepted, 1. - target.s11_re.powi(2) - target.s11_im.powi(2))
        || !close(efficiency, 100. * radiated / accepted)
        || !close(error, 100. * (radiated - flux).abs() / radiated)
    {
        return Err("EMCraft 目标频点与辐射功率、效率或通量不一致".into());
    }
    let reliable = f["reliable"] == true && flux > 0. && efficiency <= 100. && error <= 5.;
    if !reliable {
        blockers.push("远场内部自检未通过，效率和增益仅供诊断".into());
    }
    if limits.min_efficiency_pct.is_some_and(|x| efficiency < x) {
        blockers.push("目标频点辐射效率低于下限".into());
    }
    let gain = number(f, "peak_gain_dbi")?;
    if limits.min_peak_gain_dbi.is_some_and(|x| gain < x) {
        blockers.push("目标频点峰值增益低于下限".into());
    }
    Ok(reliable)
}

// Numerical issues take precedence over any apparent RF performance error.
// This distinction matters for automated iteration: tuning against a broken
// mesh can reward shorts and gaps that do not exist on the physical board.
struct NumericalChecks {
    geometry: bool,
    temporal: bool,
    spatial: Option<bool>,
    fields: bool,
}

fn guidance(checks: &NumericalChecks, limits_met: bool) -> Value {
    let NumericalChecks {
        geometry,
        temporal,
        spatial,
        fields,
    } = *checks;
    let (action, reason) = if !geometry {
        (
            "repair_mesh",
            "先复核离散铜、馈点与参考地，修正网格后重算。不要据此调整实板",
        )
    } else if !temporal {
        ("check_decay", "复核端口激励和时域衰减后重算")
    } else if spatial != Some(true) {
        ("check_convergence", "检查相邻网格的几何和收敛性后重算")
    } else if !fields {
        ("check_fields", "复核远场、能量平衡及模型完整性后重算")
    } else if !limits_met {
        (
            "compare_candidates",
            "保留原板，比较辐射体、匹配或布局候选，逐案重铺与复验",
        )
    } else {
        ("physical_review", "保留当前方案，复核模型和限值并安排实测")
    };
    json!({"action":action,"reason":reason,"usable_for_tuning":geometry && temporal && spatial==Some(true) && fields})
}

fn check_solver(raw: &Value) -> Result<(), String> {
    if raw["solver"] != "yee-fdtd-metal-cpml"
        || raw["version"].as_str().is_none_or(|s| s.trim().is_empty())
        || !grid_valid(&raw["grid"], &raw["steps"])
        || number(raw, "step_ps")? <= 0.
        || raw["discretization"]["port_edges"]
            .as_u64()
            .is_none_or(|n| n == 0)
        || !raw["feed_planes"].is_null()
    {
        return Err("EMCraft 报告缺少有效的板端求解器、版本、端口或网格信息".into());
    }
    Ok(())
}

pub(super) fn assess(raw: &Value, config: &Value) -> Result<Value, String> {
    let p = &raw["project"];
    let (w, limits) = check_config(p, config)?;
    let f = &raw["fields"];
    check_solver(raw)?;
    let target =
        Sample::deserialize(&raw["target"]).map_err(|e| format!("EMCraft 目标频点无效 · {e}"))?;
    target.check(w.target_mhz, w.z0_ohm)?;
    let data = sweep(&raw["samples"], &w)?;
    let mut blockers = vec![];
    let geometry = geometry_ok(&raw["geometry"]) && raw["discretization"]["unresolved_gaps"] == 0;
    if !geometry {
        blockers.push("离散铜几何存在漏采、断裂、误连、未解析间隙或检查缺失".into());
    }
    let temporal = number(raw, "tail_db")? < -40. && raw["converged"] == true;
    if !temporal {
        blockers.push("端口时域衰减尚未达到 −40 dB".into());
    }

    let coarse = check_convergence(raw, &w, &data, &mut blockers)?;
    let convergence_checks = blockers.len();
    let mesh_convergence = raw["convergence"]
        .is_object()
        .then_some(blockers.is_empty());
    let fields = radiation(f, &target, &limits, &mut blockers)?;
    let start = limits.band_start_mhz.unwrap_or(w.start_mhz);
    let stop = limits.band_stop_mhz.unwrap_or(w.stop_mhz);
    let mut band: Vec<_> = data
        .iter()
        .filter(|s| s.mhz >= start - 1e-8 && s.mhz <= stop + 1e-8)
        .collect();
    if band.len() < 3 || band[0].mhz > start + 1e-8 || band[band.len() - 1].mhz < stop - 1e-8 {
        blockers.push("工作带至少需要三个实算频点并覆盖两个边界".into());
    }
    // The separately evaluated target can lie between regular sweep points.
    if let Some(on_grid) = band.iter().find(|s| (s.mhz - target.mhz).abs() < 1e-8) {
        if !close(on_grid.s11_re, target.s11_re) || !close(on_grid.s11_im, target.s11_im) {
            return Err("EMCraft 独立目标频点与同频扫频结果不一致".into());
        }
    } else {
        band.push(&target);
    }
    let worst = band
        .iter()
        .max_by(|a, b| a.s11_db.total_cmp(&b.s11_db))
        .ok_or("工作带内没有采样点")?;
    let best = data
        .iter()
        .min_by(|a, b| a.s11_db.total_cmp(&b.s11_db))
        .ok_or("扫频结果为空")?;
    if worst.s11_db > limits.max_s11_db {
        blockers.push("工作带内最差采样 S11 超出限值".into());
    }
    // A distinct, opt-in design screen. Keep the strict spatial convergence
    // verdict intact even if both validated sweeps satisfy the band limits.
    let dual_grid=coarse.and_then(|lower|{
        let points:Vec<_>=lower.iter().filter(|s|s.mhz>=start-1e-8 && s.mhz<=stop+1e-8).collect();
        let high=points.iter().max_by(|a,b|a.s11_db.total_cmp(&b.s11_db))?;
        let passed=geometry && temporal && fields && blockers.len()==convergence_checks
            && points.len()>=3 && points.first()?.mhz<=start+1e-8 && points.last()?.mhz>=stop-1e-8
            && high.s11_db<=limits.max_s11_db && worst.s11_db<=limits.max_s11_db;
        Some(json!({"passed":passed,"coarse_band_points":points.len(),"coarse_worst_mhz":high.mhz,
            "coarse_worst_s11_db":high.s11_db,"coarse_tail_db":raw["convergence"]["coarse_tail_db"],
            "fine_worst_s11_db":worst.s11_db,"spatial_convergence":mesh_convergence,"production_qualified":false}))
    });
    let checks = NumericalChecks {
        geometry,
        temporal,
        spatial: mesh_convergence,
        fields,
    };
    let design_passed = blockers.is_empty();
    let decision = guidance(&checks, design_passed);
    let mut advisories = vec!["EMCraft PCB 场解仅供筛查，实物匹配和辐射性能仍需验证"];
    if limits.min_efficiency_pct.is_none() {
        advisories.push("未指定目标频点辐射效率要求");
    }
    let c = &raw["convergence"];
    Ok(json!({
        "status":if design_passed {"DESIGN_PASS"} else {"HOLD"},
        "screening_only":true,"blockers":blockers,"advisories":advisories,"guidance":decision,
        "dual_grid":dual_grid,"design_passed":design_passed, "physical_validation":"UNMEASURED",
        "solver":raw["solver"],"version":raw["version"],"mesh":p["mesh"],"grid":raw["grid"],
        "geometry":raw["geometry"], "warnings":f["warnings"],
        "port_mm":w.port_mm,"reference_ohm":w.z0_ohm,
        "limits":{"max_s11_db":limits.max_s11_db,"min_efficiency_pct":limits.min_efficiency_pct,"min_peak_gain_dbi":limits.min_peak_gain_dbi},
        "metrics":{
            "band_start_mhz":start,"band_stop_mhz":stop,"band_points":band.len(),
            "worst_s11_db":worst.s11_db,"worst_mhz":worst.mhz,
            "sweep_min_s11_db":best.s11_db,"sweep_min_mhz":best.mhz,
            "target_mhz":target.mhz,"target_s11_db":target.s11_db,"r_ohm":target.r_ohm,"x_ohm":target.x_ohm,
            "efficiency_pct":f["efficiency_pct"],"peak_gain_dbi":f["peak_gain_dbi"],"peak_realized_gain_dbi":f["peak_realized_gain_dbi"],
            "peak_directivity_dbi":f["peak_directivity_dbi"],"power_error_pct":f["power_error_pct"],
            "tail_db":raw["tail_db"],"field_reliable":geometry && temporal && fields,
            "mesh_convergence":mesh_convergence,"max_delta_db":c["max_delta_db"],"max_complex_delta":c["max_complex_delta"]
        }
    }))
}
