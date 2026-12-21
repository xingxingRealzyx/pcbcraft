//! Inspect actual copper on the evaluated copy. Keep a geometric ground
//! reference check separate from the DC voltage solution.
use super::super::copper::mesh;
use super::{Policy, engineering, face, objects, role, rows, selected};
use clipper2_rust::{self as clip, EndType, FillRule, JoinType, Paths64};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn union(zones: &[&Value]) -> Paths64 {
    let paths = zones.iter().flat_map(|z| mesh(z)).collect();
    clip::union_subjects_64(&paths, FillRule::NonZero)
}
fn pieces(paths: &Paths64) -> usize {
    paths.iter().filter(|p| clip::area(p) > 0.).count()
}

// The first inward offset that separates a lobe is an estimate, not the
// effective cross section of every possible path. Null means no split seen.
fn neck(paths: &Paths64, extra: Option<f64>) -> Option<f64> {
    let mut widths = vec![
        0.10f64, 0.15, 0.20, 0.25, 0.30, 0.4, 0.5, 0.6, 0.8, 1., 1.25, 1.5, 2.,
    ];
    widths.extend(extra);
    widths.sort_by(f64::total_cmp);
    let initial = pieces(paths);
    let mut last = initial;
    for width in widths {
        let shrunk = clip::inflate_paths_64(
            paths,
            -(width * 5e5 - 2.).max(0.),
            JoinType::Square,
            EndType::Polygon,
            2.,
            1_000.,
        );
        let count = pieces(&shrunk);
        if count > last || (extra.is_some_and(|limit| width <= limit) && count < initial) {
            return Some(width);
        }
        if count == 0 {
            break;
        }
        last = count;
    }
    None
}
fn ground(data: &Value, area: f64) -> (Vec<Value>, BTreeMap<String, i64>) {
    let mut groups = BTreeMap::<_, Vec<_>>::new();
    for o in objects(data).filter(|o| engineering::is_plane(o)) {
        if let Some(n) = o["net"].as_str()
            && engineering::is_ground(data, n)
        {
            groups.entry((n, face(o))).or_default().push(o);
        }
    }
    let mut result = vec![];
    let mut gaps = BTreeMap::new();
    let signals: BTreeSet<_> = objects(data)
        .filter(|o| o["type"] == "track")
        .filter_map(|o| o["net"].as_str())
        .filter(|n| !engineering::is_power_or_ground(data, n))
        .collect();
    let mut seen = BTreeSet::new();
    for ((net, l), zones) in groups {
        let paths = union(&zones);
        let coverage = if area > 0. {
            clip::area_paths(&paths) / area
        } else {
            0.
        };
        result.push(json!({"net":net,"layer":l,"coverage":coverage,"islands":pieces(&paths),"dedicated":role(data,l)=="ground"}));
        if seen.insert(net) {
            for gap in engineering::reference_gaps(data, net, &signals) {
                let k = format!("{net}/{}", gap["net"].as_str().unwrap_or_default());
                *gaps.entry(k).or_default() += gap["length_nm"].as_i64().unwrap_or_default();
            }
        }
    }
    (result, gaps)
}

fn worst_case<'a>(
    policy: &'a Policy,
    sim: &'a Value,
    n: &str,
) -> (&'a Value, &'a Value, Option<f64>) {
    let cases: Vec<_> = policy
        .simulations
        .iter()
        .zip(rows(&sim["cases"]))
        .filter(|(c, _)| c["params"]["mode"] == "pi" && c["params"]["net"] == n)
        .collect();
    let ratio = |r: &Value| {
        r["metrics"][0]["value"]
            .as_f64()
            .map_or(f64::INFINITY, |v| {
                v / r["metrics"][0]["target"].as_f64().unwrap_or(1.).max(1e-12)
            })
    };
    let worst = cases
        .iter()
        .max_by(|(_, a), (_, b)| ratio(a).total_cmp(&ratio(b)));
    let (case, result) = worst.copied().unwrap_or((&Value::Null, &Value::Null));

    let peak = cases
        .iter()
        .filter_map(|(_, r)| r["peak_current_density_a_mm2"].as_f64())
        .max_by(f64::total_cmp);

    (case, result, peak)
}

pub(in crate::design::workflow) fn inspect(
    data: &Value,
    policy: &Policy,
    sim: &Value,
    changes: &Value,
) -> Value {
    let Some(settings) = &policy.power_distribution else {
        return Value::Null;
    };
    let area = engineering::board_outline(data).map_or(0., |p| clip::area(&p).abs());
    let (gnd, gaps) = ground(data, area);
    let mut issues = vec![];
    if area <= 0. {
        issues.push("供电规划缺少有效板框".to_owned());
    }
    let mut rails = vec![];
    let mut complexity = 0usize;
    let mut nonpreferred = 0usize;
    for n in selected(policy) {
        let objects: Vec<_> = objects(data).filter(|o| o["net"] == n).collect();
        let tracks: Vec<_> = objects
            .iter()
            .copied()
            .filter(|o| o["type"] == "track")
            .collect();
        let vias = objects.iter().filter(|o| o["type"] == "via").count();
        let layers: BTreeSet<_> = objects
            .iter()
            .filter(|o| o["type"] == "track" || engineering::is_plane(o))
            .map(|o| face(o))
            .collect();
        let mut copper_area = 0.;
        let mut smallest: Option<f64> = None;
        let mut islands = 0;
        let mut plane = false;
        complexity += tracks.len();
        // Respect a rule's preferred width for main trunks. Breakouts
        // below this width are still checked by the native width rules.
        nonpreferred += tracks
            .iter()
            .filter(|o| {
                let w =
                    engineering::layer_rule(&data["rules"], n, face(o), "preferred_track_width");
                w > 0 && o["width"].as_i64().is_some_and(|v| v > w)
            })
            .count();
        for l in &layers {
            let zones: Vec<_> = objects
                .iter()
                .copied()
                .filter(|o| engineering::is_plane(o) && face(o) == *l)
                .collect();
            if zones.is_empty() {
                continue;
            }
            let paths = union(&zones);
            let a = clip::area_paths(&paths);
            let pieces = pieces(&paths);
            islands += pieces;
            // Count real fragments and outline complexity. A contour cannot
            // win just by making routed centerlines disappear.
            complexity += pieces
                + zones
                    .iter()
                    .map(|z| rows(&z["points"]).count().div_ceil(4))
                    .sum::<usize>();
            copper_area += a;
            plane |= area > 0. && a > area * 0.75;
            if let Some(width) = neck(&paths, settings.min_neck_mm) {
                smallest = Some(smallest.map_or(width, |v| v.min(width)));
            }
        }
        let operation = rows(&changes["power"]).find(|x| x["plan"]["net"] == n);
        let method = operation
            .and_then(|x| x["plan"]["method"].as_str())
            .unwrap_or({
                if plane {
                    "plane"
                } else if copper_area > 0. && tracks.is_empty() {
                    "local_pour"
                } else if copper_area > 0. {
                    "hybrid"
                } else {
                    "trace"
                }
            });
        let (case, result, peak) = worst_case(policy, sim, n);
        let metric = &result["metrics"][0];
        if settings.min_vias.is_some_and(|min| vias < min as usize) {
            issues.push(format!("{n} 过孔数 {vias} 低于设定下限"));
        }
        if let Some(limit) = settings.max_current_density_a_mm2
            && peak.is_none_or(|a| a > limit)
        {
            issues.push(format!("{n} 峰值电流密度超出 {limit} A/mm² 或无法核实"));
        }
        if let (Some(limit), Some(w)) = (settings.min_neck_mm, smallest)
            && w <= limit
        {
            issues.push(format!("{n} 铜区在 {w} mm 尺度分裂或消失，需复核铜颈"));
        }
        rails.push(json!({"net":n,"method":method,"layers":layers,"area_mm2":copper_area/1e12,
            "islands":islands,"via_count":vias,"peak_a_mm2":peak,"neck_mm":smallest,
            "min_width_mm":tracks.iter().filter_map(|o|o["width"].as_i64()).min().map(|v|v as f64/1e6),
            "case":case["name"],"status":result["status"],"model":result["model"],"pitch_mm":result["pitch_mm"],
            "drop_mv":metric["value"],"limit_mv":metric.get("limit").or_else(||case["params"].get("max_drop_mv")).cloned().unwrap_or(json!(20.)),
            "target_mv":metric["target"]}));
    }
    json!({"rails":rails,"ground":gnd,"reference_gap_nm":gaps,"issues":issues,"complexity":complexity,"above_preferred":nonpreferred})
}

pub(in crate::design::workflow) fn regressions(base: &Value, next: &Value) -> Vec<String> {
    let mut out = vec![];
    for a in rows(&base["ground"]) {
        let b = rows(&next["ground"]).find(|b| a["layer"] == b["layer"] && a["net"] == b["net"]);
        let Some(b) = b else {
            out.push(format!("{} 缺少原地铜", a["layer"]));
            continue;
        };
        if b["islands"].as_u64() > a["islands"].as_u64() || b["islands"] == 0 && a["islands"] != 0 {
            out.push(format!(
                "{} 地铜分裂或整层失去连接",
                a["layer"].as_str().unwrap_or("")
            ));
        }
        if a["dedicated"] == true
            && a["coverage"].as_f64().unwrap_or(0.)
                > b["coverage"].as_f64().unwrap_or_default() + 1e-9
        {
            out.push(format!("{} 专用地层覆盖下降", a["layer"]));
        }
    }
    for (k, v) in next["reference_gap_nm"].as_object().into_iter().flatten() {
        if v.as_i64().unwrap_or_default()
            > base["reference_gap_nm"][k].as_i64().unwrap_or_default() + 2
        {
            out.push(format!("{k} 新增参考铜缺口"));
        }
    }
    out
}
