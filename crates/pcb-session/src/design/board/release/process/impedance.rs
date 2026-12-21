//! Screen explicit controlled-impedance requests against routed copper.
//! The reference is checked separately from the uncoated microstrip estimate.
use super::{Value, advisory, issue, json, layer, limit, number, objects, rows, stackup};
use crate::design::engineering;
use std::collections::BTreeSet;

pub(super) fn validate(v: &Value) -> Result<(), String> {
    for z in v.as_array().ok_or("impedance 需要数组")? {
        let fields = z.as_object().ok_or("每个阻抗目标需要对象")?;
        if fields.keys().any(|k| {
            !matches!(
                k.as_str(),
                "net"
                    | "negative_net"
                    | "layer"
                    | "reference_layer"
                    | "reference_net"
                    | "target_ohm"
                    | "tolerance_pct"
                    | "gap"
            )
        }) {
            return Err("未知阻抗设置，请使用板文件中的叠层参数".into());
        }
        for k in [
            "net",
            "layer",
            "reference_layer",
            "negative_net",
            "reference_net",
        ] {
            if matches!(k, "negative_net" | "reference_net") && z.get(k).is_none() {
                continue;
            }
            if z[k].as_str().is_none_or(|s| s.trim().is_empty()) {
                return Err(format!("impedance.{k} 需要非空字符串"));
            }
        }
        if z["target_ohm"]
            .as_f64()
            .is_none_or(|x| x <= 0. || x > 1000.)
            || z.get("tolerance_pct")
                .is_some_and(|v| v.as_f64().is_none_or(|x| x <= 0. || x > 50.))
        {
            return Err("阻抗需在 (0, 1000] Ω，容差在 (0, 50]%".into());
        }
        if z["negative_net"] == z["net"]
            || z.get("gap").is_some_and(|v| {
                z.get("negative_net").is_none() || v.as_i64().is_none_or(|g| g <= 0)
            })
        {
            return Err("差分阻抗需要不同网络，gap 为正整数线边距（nm）".into());
        }
    }
    Ok(())
}

fn vector(o: &Value) -> [f64; 2] {
    [("x", "x2"), ("y", "y2")].map(|(a, b)| number(o, b, 0) as f64 - number(o, a, 0) as f64)
}
fn width(o: &Value) -> i64 {
    number(o, "width", 250_000)
}

// Only parallel intervals with non-zero longitudinal overlap couple. A
// declared gap cannot substitute for a missing or misrouted second trace.
fn parallel_gap(a: &Value, b: &Value) -> Option<(f64, f64, i64)> {
    let [dx, dy] = vector(a);
    let [bx, by] = vector(b);
    let len = dx.hypot(dy);
    if len == 0. || bx.hypot(by) == 0. || (dx * by - dy * bx).abs() > 1e-10 * len * bx.hypot(by) {
        return None;
    }
    let [x, y] = ["x", "y"].map(|k| number(b, k, 0) as f64 - number(a, k, 0) as f64);
    let start = (dx * x + dy * y) / len;
    let end = start + (dx * bx + dy * by) / len;
    let (lo, hi) = (start.min(end).max(0.), start.max(end).min(len));
    if lo >= hi {
        return None;
    }
    let gap = (dx * y - dy * x).abs() / len - f64::midpoint(width(a) as f64, width(b) as f64);
    (gap > 0.).then(|| (lo, hi, gap.round() as i64))
}

fn dimensions(tracks: &[&Value], pair: bool) -> (BTreeSet<(i64, Option<i64>)>, usize) {
    let mut cases = BTreeSet::new();
    let mut missing = 0;
    for track in tracks {
        if !pair {
            cases.insert((width(track), None));
            continue;
        }
        // Sweep longitudinal overlap endpoints. A trace may face several
        // shorter traces with different spacings over disjoint intervals.
        let [dx, dy] = vector(track);
        let mut events = vec![];
        for (start, end, gap) in tracks
            .iter()
            .filter(|t| t["net"] != track["net"])
            .filter_map(|t| parallel_gap(track, t))
        {
            events.extend([(start, gap, true), (end, gap, false)]);
        }
        events.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut active = std::collections::BTreeMap::<i64, usize>::new();
        let mut pos = 0.;
        let mut lost = 0.;
        for (at, gap, enter) in events {
            if at > pos {
                if let Some((&nearest, _)) = active.first_key_value() {
                    cases.insert((width(track), Some(nearest)));
                } else {
                    lost += at - pos;
                }
            }
            if enter {
                *active.entry(gap).or_default() += 1;
            } else if let Some(n) = active.get_mut(&gap) {
                *n -= 1;
                if *n == 0 {
                    active.remove(&gap);
                }
            }
            pos = at;
        }
        missing += usize::from(lost + dx.hypot(dy) - pos > 0.5);
    }
    (cases, missing)
}

fn reference_gaps(
    data: &Value,
    signal_layer: &str,
    reference_layer: &str,
    reference: &str,
    nets: &BTreeSet<&str>,
) -> Vec<Value> {
    // Restrict the plane search to the declared foil. A valid more distant
    // reference must not hide a split or missing copper on this one.
    let projected: Vec<_> = objects(data)
        .iter()
        .filter(|o| {
            (o["type"] == "zone" && layer(o) == reference_layer && o["net"] == reference)
                || (o["type"] == "track"
                    && layer(o) == signal_layer
                    && nets.contains(o["net"].as_str().unwrap_or_default()))
        })
        .cloned()
        .collect();
    let local = json!({"layers":data["layers"],"board_thickness_nm":data["board_thickness_nm"],"objects":projected});
    engineering::reference_gaps(&local, reference, nets)
        .into_iter()
        .filter(|g| g["layer"] == signal_layer)
        .collect()
}

fn estimates(
    data: &Value,
    z: &Value,
    cases: BTreeSet<(i64, Option<i64>)>,
) -> Result<(Vec<Value>, f64, bool), String> {
    let target = z["target_ohm"].as_f64().unwrap();
    // Avoid recomputing the board's full length report per width/gap class.
    // Explicit layer + reference_layer fix the geometry from the same stack.
    let model = json!({"layers":data["layers"],"board_thickness_nm":data["board_thickness_nm"],"rules":{"stackup":data["rules"]["stackup"]}});
    let mut values = vec![];
    let mut worst = 0_f64;
    let mut mismatch = false;
    for (width, gap) in cases {
        let mut query =
            json!({"layer":z["layer"],"reference_layer":z["reference_layer"],"width":width});
        if let Some(g) = gap {
            query["gap"] = json!(g);
            mismatch |= z["gap"]
                .as_i64()
                .is_some_and(|target| target.abs_diff(g) > 1);
        }
        let result = engineering::analysis(&model, &query)?;
        let actual = result[if gap.is_some() {
            "pair_ohm"
        } else {
            "single_ohm"
        }]
        .as_f64()
        .ok_or("缺少估计值")?;
        let error = 100. * (actual / target - 1.).abs();
        worst = worst.max(error);
        values
            .push(json!({"width_nm":width,"gap_nm":gap,"estimated_ohm":actual,"error_pct":error}));
    }

    Ok((values, worst, mismatch))
}

fn measure(
    data: &Value,
    profile: &Value,
    z: &Value,
    out: &mut Vec<Value>,
) -> Result<Value, String> {
    let layers = stackup::names(data);
    let layer_index = |k: &str| {
        stackup::index(z[k].as_str().unwrap_or(""), &layers).ok_or("缺少指定的信号层或参考层")
    };
    let (i, j) = (layer_index("layer")?, layer_index("reference_layer")?);
    if (i != 0 && i + 1 != layers.len()) || i.abs_diff(j) != 1 {
        return Err("当前近似要求外层信号及相邻参考层，内层带状线需专门求解".into());
    }
    let reference = z["reference_net"].as_str().unwrap_or("GND");
    let nets: BTreeSet<_> = ["net", "negative_net"]
        .iter()
        .filter_map(|k| z[*k].as_str())
        .collect();
    if nets.contains(reference) {
        return Err("参考网络不能与信号网络相同".into());
    }
    let tracks: Vec<_> = objects(data)
        .iter()
        .filter(|o| {
            o["type"] == "track"
                && layer(o) == layers[i]
                && nets.contains(o["net"].as_str().unwrap_or_default())
        })
        .collect();
    if nets.iter().any(|n| !tracks.iter().any(|t| t["net"] == *n)) {
        return Err("信号层缺少实际走线，无法核对阻抗".into());
    }
    let gaps = reference_gaps(data, &layers[i], &layers[j], reference, &nets);
    if let Some(gap) = gaps.first() {
        let mut d = issue(
            "JLC_REFERENCE",
            format!(
                "{} 层有 {} 段走线缺少 {reference} 参考铜",
                layers[i],
                gaps.len()
            ),
            tracks[0],
        );
        d["object_id"] = gap["object_id"].clone();
        d["locations_nm"] = gap["locations_nm"].clone();
        out.push(d);
    }
    if layers.len() < 4
        || profile["even_spacing"] == true
        || !rows(&data["layers"])
            .iter()
            .any(|l| l["name"] == layers[i.max(j)] && l["er"].is_number())
    {
        out.push(advisory(
            "JLC_STACK_REVIEW",
            "请核对厂家可选阻抗叠构、介质厚度与介电常数，当前仅做微带近似",
            tracks[0],
        ));
    }
    let tolerance = z["tolerance_pct"].as_f64().unwrap_or(10.);
    if tolerance < limit("impedance_pct") as f64 {
        out.push(advisory(
            "JLC_IMPEDANCE_TOLERANCE",
            "所需公差小于常规 ±10%，请联系板厂确认",
            tracks[0],
        ));
    }
    let target = z["target_ohm"].as_f64().unwrap();
    let (cases, missing) = dimensions(&tracks, nets.len() == 2);
    if cases.is_empty() {
        return Err("差分网络没有可测量的平行耦合区段".into());
    }
    if missing != 0 {
        out.push(advisory(
            "JLC_UNCOUPLED",
            format!("{missing} 条差分线段存在未耦合区，未耦合部分需另行复核"),
            tracks[0],
        ));
    }
    let (values, worst, mismatch) = estimates(data, z, cases)?;
    if mismatch {
        out.push(issue(
            "JLC_PAIR_GAP",
            "实测平行线边距与指定 gap 不一致",
            tracks[0],
        ));
    }
    if worst > tolerance {
        out.push(issue(
            "JLC_IMPEDANCE",
            format!(
                "{} 目标 {target} Ω，最大估计偏差 {worst:.2}% 超过 {tolerance}%",
                z["net"]
            ),
            tracks[0],
        ));
    }
    Ok(
        json!({"request":z,"reference_net":reference,"approximate":true,"model":"uncoated_microstrip",
        "tracks":tracks.len(),"uncoupled":missing,"reference_gaps":gaps.len(),"measurements":values,
        "within_tolerance":worst<=tolerance,"tolerance_pct":tolerance,"max_error_pct":worst}),
    )
}

pub(super) fn inspect(
    data: &Value,
    requests: &Value,
    profile: &Value,
    out: &mut Vec<Value>,
) -> Vec<Value> {
    rows(requests)
        .iter()
        .map(|z| {
            measure(data, profile, z, out).unwrap_or_else(|e| {
                out.push(issue(
                    "JLC_IMPEDANCE",
                    format!("{} 阻抗未核对，{e}", z["net"]),
                    &Value::Null,
                ));
                json!({"request":z,"error":e})
            })
        })
        .collect()
}
