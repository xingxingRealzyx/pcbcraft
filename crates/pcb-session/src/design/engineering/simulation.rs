//! Native board-level screening. Source amplitudes, loads and pass bands are
//! supplied by the caller. A calculation never modifies the editor document.
use super::{Document, Result, Value, copper, json, metal, power, si, text};
use crate::design::stackup;
use sha2::{Digest, Sha256};

pub(super) fn number(p: &Value, key: &str, default: f64, min: f64, max: f64) -> Result<f64> {
    p.get(key)
        .map_or(Some(default), Value::as_f64)
        .filter(|v| v.is_finite() && (*v >= min && *v <= max))
        .ok_or_else(|| format!("{key} 需要在 {min} 至 {max} 范围内"))
}
pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub(super) fn field_cpu(lines: &[[f32; 7]], probes: &[[f32; 3]]) -> Vec<f32> {
    probes
        .iter()
        .map(|p| {
            let mut h = [0.; 3];
            for seg in lines {
                let a = std::array::from_fn(|i| f64::from(p[i]) - f64::from(seg[i]));
                let b = std::array::from_fn(|i| f64::from(p[i]) - f64::from(seg[i + 3]));
                let (ma, mb) = (dot(a, a).sqrt(), dot(b, b).sqrt());
                // For a probe very close to a long segment, a and b are nearly
                // opposite. Rationalize the cancellation-prone factor using
                // |a×b|² = (|a||b| - a·b)(|a||b| + a·b).
                let product = ma * mb;
                let projection = dot(a, b);
                let normal = cross(
                    a,
                    std::array::from_fn(|i| f64::from(seg[i]) - f64::from(seg[i + 3])),
                );
                let sum = if projection < 0. {
                    dot(normal, normal) / (product - projection)
                } else {
                    product + projection
                };
                let denom = product * sum;
                if denom <= 1e-16 {
                    continue;
                }
                let coeff = 100. * f64::from(seg[6]) * (ma + mb) / denom;
                for (v, delta) in h.iter_mut().zip(normal) {
                    *v += delta * coeff;
                }
            }
            dot(h, h).sqrt() as f32
        })
        .collect()
}
// The probe sits over the top face. A single-ended trace on the bottom
// face has its image above it, rather than at the same absolute z. A
// via transition needs an explicit return path (e.g. a ground stitch).
pub(super) fn mirrored(lines: &[[f64; 6]], gap: f64) -> Result<Vec<[f64; 6]>> {
    let height = lines.first().ok_or("磁近场需要有效的信号路径")?[2];
    if lines
        .iter()
        .any(|s| (s[2] - height).abs() > 1e-9 || (s[5] - height).abs() > 1e-9)
    {
        return Err("单端信号存在换层，请指定实际返回网络及端点".into());
    }
    let plane = if height < 0. { height + gap } else { -gap };
    Ok(lines
        .iter()
        .map(|s| [s[0], s[1], plane, s[3], s[4], plane])
        .collect())
}
pub(super) fn loop_lines(
    data: &Value,
    p: &Value,
    current: f64,
    a: Vec<[f64; 6]>,
) -> Result<Vec<[f32; 7]>> {
    let back = if p.get("negative_net").is_some() {
        if p["signal_net"] == p["negative_net"] {
            return Err("信号与返回网络必须不同".into());
        }
        si::path(
            data,
            text(p, "negative_net")?,
            text(p, "negative_from_pad")?,
            text(p, "negative_to_pad")?,
        )?
    } else {
        let refs = super::signal::References::new(data, p["ground_net"].as_str().unwrap_or("GND"));
        let board = super::n(
            data,
            "board_thickness_nm",
            stackup::default_thickness(refs.layers.len()),
        ) as f64
            / 1e6;
        let gap = if refs.layers.len() > 2 {
            board.min(1.5)
        } else {
            number(p, "dielectric_mm", board.min(1.5), 0.001, board)?
        };
        let mut image = mirrored(&a, gap)?;
        if refs.layers.len() > 2 {
            let face = refs
                .at_mm(a[0][2])
                .and_then(|i| refs.plane[i])
                .ok_or("信号高度没有匹配的参考面")?;
            for s in &mut image {
                s[2] = -(refs.depths[face] as f64) / 1e6;
                s[5] = s[2];
            }
        }
        image
    };
    if a.is_empty() || back.is_empty() {
        return Err("磁近场需要有长度的信号和返回路径".into());
    }
    let (start, last) = (a[0], *a.last().unwrap());
    let mut loop_path = a;
    let (first_return, last_return) = (back[0], *back.last().unwrap());
    loop_path.push([
        last[3],
        last[4],
        last[5],
        last_return[3],
        last_return[4],
        last_return[5],
    ]);
    loop_path.extend(
        back.iter()
            .rev()
            .map(|v| [v[3], v[4], v[5], v[0], v[1], v[2]]),
    );
    loop_path.push([
        first_return[0],
        first_return[1],
        first_return[2],
        start[0],
        start[1],
        start[2],
    ]);
    Ok(loop_path
        .into_iter()
        .filter(|v| v[..3] != v[3..])
        .map(|v| {
            [
                v[0] as f32,
                v[1] as f32,
                v[2] as f32,
                v[3] as f32,
                v[4] as f32,
                v[5] as f32,
                current as f32,
            ]
        })
        .collect())
}
pub(super) fn field(data: &Value, p: &Value) -> Result<Value> {
    let amp = number(p, "signal_current_ma", 10., 0.001, 10000.)?;
    let (lines, kind, distance) = super::sweep::contour(data, p, amp * 0.001)?;
    let mut result = field_lines(data, p, &lines)?;
    result["return"] = json!(kind);
    result["stitch_distance_mm"] = json!(distance);
    Ok(result)
}
pub(super) fn field_lines(data: &Value, p: &Value, lines: &[[f32; 7]]) -> Result<Value> {
    let amp = number(p, "signal_current_ma", 10., 0.001, 10000.)?;
    let height = number(p, "probe_mm", 2., 0.05, 100.)?;
    let threshold = number(p, "max_field_ut", 1., 0., 1e6)?;
    let count = p
        .get("probe_samples")
        .map_or(Some(129), Value::as_u64)
        .filter(|&v| (9..=257).contains(&v))
        .ok_or("近场采样边长需为 9 到 257 的整数")? as usize;
    if lines.is_empty() || lines.len() * count * count > 100_000_000 {
        return Err("请检查回路或减小采样网格".into());
    }
    let outline = copper::board(data)?;
    let x0 = outline.iter().map(|p| p.x).min().ok_or("缺少板框")? as f64 / 1e6;
    let x1 = outline.iter().map(|p| p.x).max().unwrap() as f64 / 1e6;
    let y0 = outline.iter().map(|p| p.y).min().unwrap() as f64 / 1e6;
    let y1 = outline.iter().map(|p| p.y).max().unwrap() as f64 / 1e6;
    let samples = (0..count * count)
        .map(|i| {
            let a = (i % count) as f64 / (count - 1) as f64;
            let b = (i / count) as f64 / (count - 1) as f64;
            [
                (x0 + (x1 - x0) * a) as f32,
                (y1 - (y1 - y0) * b) as f32,
                height as f32,
            ]
        })
        .collect::<Vec<_>>();
    let backend = p["backend"].as_str().unwrap_or("auto");
    let mut note = None;
    let (values, source, gpu) = if backend == "cpu" {
        (field_cpu(lines, &samples), "cpu", None)
    } else {
        match metal::field(count, count, lines, &samples) {
            Ok((v, device)) => (v, "metal", Some(device)),
            Err(e) if backend == "auto" => {
                note = Some(e);
                (field_cpu(lines, &samples), "cpu", None)
            }
            Err(e) => return Err(e),
        }
    };
    let (index, &peak) = values
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .ok_or("无近场结果")?;
    if !peak.is_finite() {
        return Err("近场计算失败".into());
    }
    let mut area = [0.; 3];
    for s in lines {
        let a = s.map(f64::from);
        for (sum, v) in area
            .iter_mut()
            .zip(cross([a[0], a[1], a[2]], [a[3], a[4], a[5]]))
        {
            *sum += 0.5 * v;
        }
    }
    let rms =
        (values.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>() / values.len() as f64).sqrt();
    Ok(
        json!({"backend":source,"device":gpu,"fallback":note,"rows":count,"cols":count,"field_ut":values,"bounds_mm":[x0,y0,x1,y1],
        "probe_mm":height,"signal_current_ma":amp,"loop_area_mm2":dot(area,area).sqrt(),"segments_mm":lines,
        "peak_ut":peak,"peak_xyz_mm":samples[index],"rms_ut":rms,"limit_ut":threshold,"passed":f64::from(peak)<=threshold,
        "model":"quasistatic_biot_savart","return":if p.get("negative_net").is_some(){"differential_path"}else{"ideal_mirrored_path"},
        "assumptions":"等幅反向电流，端点直线闭合。单端镜像假定存在理想参考面，单层使用外部参考面。换层按最近参考铜区和跨接孔的几何路径估算，未求解实际回流分布。计算指定平面上的准静态磁通密度，未求解共模、外壳、线缆、远场或抗扰度。"}),
    )
}
pub(super) fn inputs(data: &Value, p: &Value) -> Result<Value> {
    let mut params = json!({});
    let preset = &data["parameters"]["simulation"];
    for key in [
        "signal_net",
        "from_pad",
        "to_pad",
        "negative_net",
        "negative_from_pad",
        "negative_to_pad",
        "er",
        "copper_um",
        "dielectric_mm",
        "source_ohm",
        "load_ohm",
        "load_pf",
        "rise_ns",
        "step_v",
        "max_overshoot_pct",
        "max_skew_ps",
        "net",
        "source",
        "loads",
        "ambient_c",
        "convection_w_m2k",
        "heat_sources",
        "max_drop_mv",
        "max_temp_c",
        "probe_mm",
        "probe_samples",
        "signal_current_ma",
        "max_field_ut",
        "via_plating_um",
        "pi_model",
        "sheet_cells",
        "rail_cases",
        "rail_links",
        "rail_loads",
        "signal_cases",
        "signal_exclude",
        "signal_include",
        "coupling_gap_mm",
        "coupling_length_mm",
        "branch_load_pf",
        "ground_net",
        "ground_source",
        "ground_loads",
        "rail_min_width_nm",
        "rail_rise_c",
        "ground_limit_mv",
        "duration_s",
        "frames",
        "electrothermal",
        "copper_temp_c",
        "pdn",
    ] {
        if let Some(v) = preset.get(key) {
            params[key] = v.clone();
        }
    }
    for (k, v) in p.as_object().ok_or("工况参数必须是对象")? {
        if v.is_null() {
            params.as_object_mut().unwrap().remove(k);
        } else {
            params[k] = v.clone();
        }
    }
    Ok(params)
}

pub(in crate::design) fn run(doc: &Document, p: &Value) -> Result<Value> {
    if doc.file.kind != "pcb" || doc.kicad_source.is_some() {
        return Err("仿真需要原生 PCB 文档".into());
    }
    let data = &doc.file.data;
    stackup::validate(data)?;
    if p.get("backend")
        .is_some_and(|v| !matches!(v.as_str(), Some("auto" | "metal" | "cpu")))
    {
        return Err("请选择 auto、cpu 或 metal 后端".into());
    }
    let mode = p
        .get("mode")
        .map_or(Some("all"), Value::as_str)
        .ok_or("仿真类型无效")?;
    if !matches!(
        mode,
        "si" | "pi" | "thermal" | "emc" | "all" | "board" | "rails" | "sweep" | "ground" | "pdn"
    ) {
        return Err("未知仿真类型".into());
    }
    if !matches!(mode, "si" | "all") {
        for key in ["driver_model", "receiver_model", "require_overshoot"] {
            if p.get(key).is_some() {
                return Err(format!(
                    "{key} 只适用于指定端点的 SI，请在扫描时逐项写入 signal_cases"
                ));
            }
        }
    }
    let layers = stackup::names(data);
    let mut result = json!({"format":"pcbcraft.simulation/1","layer_count":layers.len(),"copper_layers":layers,"layer_z_nm":stackup::positions_nm(data,&layers),"document_id":doc.id,"revision":doc.file.revision,"mode":mode,
        "board_data_sha256":format!("{:x}",Sha256::digest(serde_json::to_vec(data).map_err(|e|e.to_string())?)),
        "parameters":p,"screening_only":true,"passed":true});
    if matches!(mode, "board" | "rails" | "sweep" | "ground" | "pdn") {
        let params = inputs(data, p)?;
        result["parameters"] = params.clone();
        match mode {
            "ground" => result["ground"] = super::return_dc::solve(data, &params)?,
            "pdn" => result["pdn"] = super::pdn::solve(data, &params)?,
            "rails" => result["rails"] = super::rails::analyze(data, &params)?,
            "sweep" => result["sweep"] = super::sweep::analyze(data, &params)?,
            _ => return super::review::run(doc, &params, result),
        }
        result["passed"] = json!(result[mode]["passed"] == true);
        result["complete"] = json!(result[mode]["complete"] == true);
        return Ok(result);
    }
    if matches!(mode, "all" | "si") {
        result["si"] = super::si_assessment::solve(data, p)?;
    }
    if matches!(mode, "all" | "pi" | "thermal") {
        let mut solution = power::solve(data, p)?;
        for key in ["pi", "thermal"] {
            if mode == "all" || mode == key {
                result[key] = solution[key].take();
            }
        }
    }
    if matches!(mode, "all" | "emc") {
        result["emc"] = field(data, p)?;
    }
    for k in ["si", "pi", "thermal", "emc"] {
        if (mode == "all" || mode == k) && result[k]["passed"] != true {
            result["passed"] = json!(false);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finite_wire_matches_analytic_field_and_current_reversal() {
        let probe = [[0., 0., 1.]];
        let line = [[-1., 0., 0., 1., 0., 0., 0.01]];
        let value = field_cpu(&line, &probe)[0];
        assert!((value - 2.0_f32.sqrt()).abs() < 1e-6);
        let opposite = [1., 0., 0., -1., 0., 0., 0.01];
        assert!(field_cpu(&[line[0], opposite], &probe)[0].abs() < 1e-7);
    }
    #[test]
    fn bottom_image_does_not_cancel_signal_and_layer_change_requires_return() {
        let input = [[-5., 0., -1.6, 5., 0., -1.6]];
        let mirror = mirrored(&input, 1.6).unwrap();
        assert!(mirror[0][2].abs() < 1e-9);
        assert!((mirror[0][5] - input[0][5] - 1.6).abs() < 1e-9);
        let crossed = [[0., 0., 0., 0., 0., -1.6]];
        assert!(mirrored(&crossed, 1.5).is_err());
        let d = json!({"board_thickness_nm":1_600_000,"objects":[
            {"id":"a","type":"pad","x":-5_000_000,"y":0,"w":400_000,"h":400_000,"layer":"Bottom Layer","net":"N"},
            {"id":"b","type":"pad","x":5_000_000,"y":0,"w":400_000,"h":400_000,"layer":"Bottom Layer","net":"N"},
            {"id":"t","type":"track","x":-5_000_000,"y":0,"x2":5_000_000,"y2":0,"width":150_000,"layer":"Bottom Layer","net":"N"}
        ]});
        let mut p = json!({"signal_net":"N","from_pad":"a","to_pad":"b","dielectric_mm":1.6});
        let path = si::path(&d, "N", "a", "b").unwrap();
        let lines = loop_lines(&d, &p, 0.01, path.clone()).unwrap();
        assert_eq!(lines.len(), 4);
        assert!(field_cpu(&lines, &[[0., 0., 1.]])[0] > 1.);
        p["dielectric_mm"] = json!(1.7);
        assert!(loop_lines(&d, &p, 0.01, path).is_err());
    }
    #[test]
    fn long_filament_near_limit_matches_analytic_center_field() {
        let lines = [[-150., 0., 0., 150., 0., 0., 0.01]];
        let probes = [[0., 0., 0.05], [0., 0.05, 0.05], [145., 0., 0.05]];
        let host = field_cpu(&lines, &probes);
        let expected = 2. / 0.05 * 150. / 150.0_f32.hypot(0.05);
        assert!((host[0] - expected).abs() < 1e-5);
        #[cfg(pcb_metal)]
        {
            let gpu = metal::field(3, 1, &lines, &probes);
            if let Err(e) = &gpu
                && e.contains("No Metal GPU")
            {
                return;
            }
            let (device, _) = gpu.unwrap();
            for (a, b) in host.iter().zip(device) {
                assert!((a - b).abs() < 1e-4);
            }
        }
    }
    #[test]
    #[cfg(pcb_metal)]
    fn metal_kernels_agree_with_cpu_if_available() {
        let lines = [
            [-2., 0., 0., 2., 0., 0., 0.01],
            [2., 0.3, 0., -2., 0.3, 0., 0.01],
        ];
        let samples: Vec<_> = (0..256)
            .map(|i| [(i % 16) as f32 / 2. - 4., (i / 16) as f32 / 2. - 4., 1.])
            .collect();
        let gpu = metal::field(16, 16, &lines, &samples);
        if let Err(e) = &gpu
            && e.contains("No Metal GPU")
        {
            return;
        }
        let (values, name) = gpu.unwrap();
        assert!(!name.is_empty());
        for (a, b) in field_cpu(&lines, &samples).iter().zip(values) {
            assert!((a - b).abs() < 1e-4);
        }
        let t = metal::solve(
            2,
            1,
            &[[0., 1., 0., 0., 0.5, 3.], [1., 0., 0., 0., 0.5, 0.]],
            60,
        )
        .unwrap();
        assert!((t[0] - 2.).abs() < 1e-5 && (t[1] - 1.).abs() < 1e-5);
    }
}
