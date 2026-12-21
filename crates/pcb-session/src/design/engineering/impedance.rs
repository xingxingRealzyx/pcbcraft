//! Invert exactly the same uncoated microstrip approximation as board.analysis.
//! Width is quantized to nm. Never relax a manufacturing floor to hit a target.
use super::{
    Result, Value, allowed_layer, analysis, fanout, geometry, json, layer_rule, n, pair_clearance,
    positive, rows, text, traces,
};
pub(in crate::design) fn solve(data: &Value, p: &Value) -> Result<Value> {
    let layer = geometry::layer_name(text(p, "layer")?);
    if !matches!(layer, "F.Cu" | "B.Cu") {
        return Err("微带反算限外层走线，内层须按带状线模型复核".into());
    }
    let target = p["target_ohm"]
        .as_f64()
        .filter(|&x| x > 0. && x <= 1000.)
        .ok_or("目标阻抗需在 0 至 1000 Ω 之间")?;
    let tolerance = p
        .get("tolerance_pct")
        .map_or(Some(10.), Value::as_f64)
        .filter(|&x| (0.0..=50.).contains(&x))
        .ok_or("阻抗容差应在 0 至 50%")?;
    let rules = &data["rules"];
    let net = if p.get("net").is_some() {
        text(p, "net")?
    } else {
        ""
    };
    let mut nets = vec![net];
    let mut gap_min = 1;
    let mut gap_max = 2_000_000_000;
    if p.get("negative_net").is_some() {
        let negative = text(p, "negative_net")?;
        if net.is_empty() || net == negative {
            return Err("差分反算需要两条不同网络".into());
        }
        nets.push(negative);
        gap_min = gap_min.max(pair_clearance(
            rules, net, "track", negative, "track", layer,
        ));
        for pair in rules["differential_pairs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|estimate| {
                (estimate["positive"] == net && estimate["negative"] == negative)
                    || (estimate["positive"] == negative && estimate["negative"] == net)
            })
        {
            gap_max = gap_max.min(n(pair, "max_gap", gap_max));
        }
    }
    let (lo, mut hi) = width_limits(rules, &nets, layer)?;
    if hi < lo || gap_max < gap_min {
        return Err("线宽或间距规则没有交集".into());
    }
    let mut params = p.clone();
    let gap = positive(p, "gap", 200_000.clamp(gap_min, gap_max))?;
    if !(gap_min..=gap_max).contains(&gap) {
        return Err("线边距与制造或差分约束冲突".into());
    }
    params["width"] = json!(lo);
    params["gap"] = json!(gap);
    let mut estimate = analysis(data, &params)?;
    let height = estimate["height"].as_f64().unwrap();
    let thickness = estimate["thickness"].as_f64().unwrap();
    let er = estimate["er"].as_f64().unwrap();
    let factor = if nets.len() == 2 {
        2. * (1. - 0.48 * (-0.96 * gap as f64 / height).exp())
    } else {
        1.
    };
    let ideal =
        (5.98 * height * (-target * (er + 1.41).sqrt() / (87. * factor)).exp() - thickness) / 0.8;
    hi = hi.min((6. * height).floor() as i64);
    if hi < lo {
        return Err("制造线宽下限超出微带模型".into());
    }
    let width = (ideal.round() as i64).clamp(lo, hi);
    params["width"] = json!(width);
    estimate = analysis(data, &params)?;
    let measured = estimate[if nets.len() == 2 {
        "pair_ohm"
    } else {
        "single_ohm"
    }]
    .as_f64()
    .unwrap();
    let delta = (measured / target - 1.).abs() * 100.;
    estimate.as_object_mut().unwrap().remove("nets");
    estimate["width_nm"] = json!(width);
    estimate["width_limits_nm"] = json!([lo, hi]);
    estimate["gap_nm"] = json!(gap);
    estimate["target_ohm"] = json!(target);
    estimate["tolerance_pct"] = json!(tolerance);
    estimate["estimated_ohm"] = json!(measured);
    estimate["error_pct"] = json!(delta);
    estimate["within_tolerance"] = json!(delta <= tolerance + 1e-9);
    if !net.is_empty() && estimate["within_tolerance"] == true {
        estimate["scope"] = json!({"name":format!("Z {layer} · {}",nets.join("/")),"layer":layer,"nets":nets,"preferred_track_width":width,"priority":100});
    }
    Ok(estimate)
}
pub(super) fn pair(data: &mut Value, p: &Value) -> Result<Value> {
    if p.get("width").is_some() {
        return Err("反算阻抗与指定线宽不能同时使用".into());
    }
    let pads = p["ids"]
        .as_array()
        .filter(|a| a.len() == 4)
        .ok_or("选择两对焊盘")?
        .iter()
        .map(|v| {
            rows(data)
                .find(|o| o["id"] == *v && o["type"] == "pad")
                .ok_or("未找到差分焊盘".to_owned())
        })
        .collect::<Result<Vec<_>>>()?;
    let mut q = p.clone();
    q["net"] = pads[0]["net"].clone();
    q["negative_net"] = pads[2]["net"].clone();
    q["layer"] = json!(traces::pair_layer(data, p, &pads)?);
    let mut z = solve(data, &q)?;
    // Symmetric fan-outs require matching parity between pitch and centre distance.
    let dx = n(pads[0], "x", 0).abs_diff(n(pads[2], "x", 0));
    let dy = n(pads[0], "y", 0).abs_diff(n(pads[2], "y", 0));
    if (dx.max(dy) + z["width_nm"].as_u64().unwrap() + z["gap_nm"].as_u64().unwrap()) % 2 != 0 {
        let width = n(&z, "width_nm", 0);
        let limits = &z["width_limits_nm"];
        if limits[0] == limits[1] {
            return Err("固定线宽和间距无法对称扇出".into());
        }
        q["width"] = json!(if limits[1] == width {
            width - 1
        } else {
            width + 1
        });
        q["gap"] = z["gap_nm"].clone();
        let solved = analysis(data, &q)?;
        z["single_ohm"] = solved["single_ohm"].clone();
        let measured = solved["pair_ohm"].as_f64().unwrap();
        let delta = (measured / z["target_ohm"].as_f64().unwrap() - 1.).abs() * 100.;
        z["error_pct"] = json!(delta);
        z["estimated_ohm"] = json!(measured);
        z["pair_ohm"] = json!(measured);
        z["width_nm"] = q["width"].clone();
        z["width"] = q["width"].clone();
        z["within_tolerance"] = json!(delta <= z["tolerance_pct"].as_f64().unwrap() + 1e-9);
        if z.get("scope").is_some() {
            z["scope"]["preferred_track_width"] = q["width"].clone();
        }
    }
    if z["within_tolerance"] != true {
        return Err(format!(
            "未满足差分阻抗容差，最近估算值 {} Ω",
            z["estimated_ohm"]
        ));
    }
    q["width"] = z["width_nm"].clone();
    q["gap"] = z["gap_nm"].clone();
    let mut result = traces::pair(data, &q).or_else(|_| fanout::route(data, &q))?;
    result["impedance"] = z;
    Ok(result)
}

fn width_limits(rules: &Value, nets: &[&str], layer: &str) -> Result<(i64, i64)> {
    let mut lo = 1;
    let mut hi = 100_000_000;
    for name in nets {
        if !allowed_layer(rules, name, layer) {
            return Err(format!("{name} 禁止在 {layer} 走线"));
        }
        lo = lo.max(layer_rule(rules, name, layer, "min_track_width"));
        let max = layer_rule(rules, name, layer, "max_track_width");
        if max > 0 {
            hi = hi.min(max);
        }
    }
    Ok((lo, hi))
}
