//! A supply trial is a small recipe, not an arbitrary zone edit. Rebuild it
//! from the original board on resume and adoption, including all permissions.
mod evidence;
mod shape;

use super::{Policy, Result, engineering};
use crate::design::{geometry, stackup};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

pub(super) use evidence::{inspect, regressions};
pub(super) use shape::preserve;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    #[default]
    Compare,
    Auto,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Settings {
    mode: Mode,
    #[serde(skip_serializing_if = "Option::is_none")]
    nets: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    layers: Option<BTreeSet<String>>,
    allow_plane: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_current_density_a_mm2: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_neck_mm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    min_vias: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Method {
    WideTrace,
    LocalPour,
    Hybrid,
    Plane,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Step {
    net: String,
    layer: String,
    method: Method,
    #[serde(default)]
    variant: u8,
}

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}
fn face(o: &Value) -> &str {
    geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
}
fn objects(data: &Value) -> impl Iterator<Item = &Value> {
    rows(&data["objects"])
}
fn role<'a>(data: &'a Value, l: &str) -> &'a str {
    rows(&data["layers"])
        .find(|r| r["name"].as_str().map(geometry::layer_name) == Some(l))
        .and_then(|r| r["role"].as_str())
        .unwrap_or("signal")
}
fn eligible(layer: &str, net: &str, d: &Value) -> bool {
    role(d, layer) != "ground"
        && engineering::allowed_layer(&d["rules"], net, layer)
        && !objects(d).any(|o| {
            engineering::is_plane(o)
                && face(o) == layer
                && (o["locked"] == true || (o["net"] == net && !shape::managed(o)))
        })
}

pub(super) fn can_create(data: &Value, p: &Policy, n: &str, l: &str) -> bool {
    p.power_distribution.as_ref().is_some_and(|s| {
        selected(p).contains(n)
            && s.layers.as_ref().is_none_or(|ls| ls.contains(l))
            && eligible(l, n, data)
    })
}

pub(super) fn compare_only(p: &Policy) -> bool {
    p.power_distribution
        .as_ref()
        .is_some_and(|s| s.mode == Mode::Compare)
}
fn cases(p: &Policy) -> impl Iterator<Item = (&str, &Value)> {
    p.simulations.iter().filter_map(|c| {
        let v = &c["params"];
        (v["mode"] == "pi").then_some((v["net"].as_str()?, v))
    })
}
pub(super) fn selected(p: &Policy) -> BTreeSet<&str> {
    cases(p)
        .map(|(n, _)| n)
        .filter(|n| {
            p.power_distribution
                .as_ref()
                .and_then(|s| s.nets.as_ref())
                .is_none_or(|ns| ns.contains(*n))
        })
        .collect()
}
fn reserved(data: &Value, n: &str) -> bool {
    let rules = &data["rules"];
    engineering::is_ground(data, n)
        || rows(&rules["clock_nets"]).any(|v| v == n)
        || rows(&rules["routing_groups"]).any(|g| rows(&g["nets"]).any(|v| v == n))
        || rows(&rules["net_classes"]).any(|c| {
            matches!(
                c["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_uppercase()
                    .as_str(),
                "CLOCK" | "CLK" | "时钟" | "GND" | "GROUND" | "地"
            ) && rows(&c["nets"]).any(|v| v == n)
        })
}
pub(super) fn validate(p: &Policy, data: Option<&Value>) -> Result<()> {
    let Some(s) = &p.power_distribution else {
        return Ok(());
    };
    let nets = selected(p);
    if nets.is_empty() || s.nets.as_ref().is_some_and(|ns| ns.len() != nets.len()) {
        return Err("电源规划需要为每个目标网络提供显式 pi 工况".into());
    }
    if s.min_neck_mm.is_some_and(|v| v <= 0. || v > 100.)
        || s.max_current_density_a_mm2.is_some_and(|v| v <= 0.)
    {
        return Err("电源铜颈宽度应在 (0,100] mm，电流密度上限必须为正值".into());
    }
    if let Some(ls) = &s.layers
        && (ls.is_empty()
            || ls.iter().any(|l| {
                !stackup::is_copper(l)
                    || geometry::layer_name(l) != l
                    || data
                        .is_some_and(|d| !stackup::names(d).contains(l) || role(d, l) == "ground")
            }))
    {
        return Err("电源规划层必须是板上存在的非地铜层".into());
    }
    for n in nets {
        let key = n.to_ascii_uppercase();
        let mut tokens = key.split(|c: char| !c.is_ascii_alphanumeric());
        if tokens.any(|k| {
            matches!(
                k,
                "GND" | "DGND" | "PGND" | "AGND" | "VSS" | "0V" | "SW" | "LX" | "PHASE"
            ) || ["SW", "LX"].iter().any(|a| {
                k.strip_prefix(a)
                    .is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit()))
            })
        }) || p
            .differential_pairs
            .iter()
            .chain(
                data.into_iter()
                    .flat_map(|d| rows(&d["rules"]["differential_pairs"])),
            )
            .any(|pair| {
                ["positive", "negative", "reference_net"]
                    .iter()
                    .any(|k| pair[k] == n)
            })
            || p.simulations.iter().any(|c| {
                ["signal_net", "negative_net", "ground_net"]
                    .iter()
                    .any(|k| c["params"][k] == n)
            })
            || data.is_some_and(|d| {
                reserved(d, n) || !objects(d).any(|o| o["type"] == "pad" && o["net"] == n)
            })
        {
            return Err(format!(
                "{n} 不是可规划的直流电源，禁止编辑地、信号、时钟、参考网络和开关节点"
            ));
        }
    }
    Ok(())
}

// Use the same sheet network for every selected supply on both sides. The
// frozen task policy still retains the original currents, endpoints and limits.
pub(super) fn scenarios(p: &Policy) -> Vec<Value> {
    let mut cases = p.simulations.clone();
    if p.power_distribution.is_some() {
        let nets = selected(p);
        for c in &mut cases {
            let v = &mut c["params"];
            if matches!(v["mode"].as_str(), Some("pi" | "thermal"))
                && v.get("loads").is_some()
                && v["net"].as_str().is_some_and(|n| nets.contains(n))
            {
                v["pi_model"] = json!("sheet");
            }
        }
    }
    cases
}
fn span(o: &Value) -> Option<(clipper2_rust::Path64, i64)> {
    let pos = |k: &str| o[k].as_i64().filter(|a| a.unsigned_abs() <= 2_000_000_000);
    let a = clipper2_rust::Point64::new(pos("x")?, pos("y")?);
    let b = clipper2_rust::Point64::new(pos("x2")?, pos("y2")?);
    let w = pos("width")?;
    (a != b && w > 0).then(|| (vec![a, b], w))
}
fn editable(data: &Value, net: &str, l: &str) -> Vec<String> {
    let linked: BTreeSet<_> = objects(data)
        .flat_map(|o| {
            ["parent", "track_id"]
                .into_iter()
                .filter_map(move |k| o[k].as_str())
        })
        .collect();
    objects(data)
        .filter(|o| {
            o["net"] == net
                && o["type"] == "track"
                && face(o) == l
                && engineering::replaceable_copper(o)
                && span(o).is_some()
        })
        .filter_map(|o| o["id"].as_str())
        .filter(|id| !linked.contains(id))
        .map(str::to_owned)
        .collect()
}
fn options(d: &Value, p: &Policy) -> Vec<Step> {
    let Some(s) = &p.power_distribution else {
        return vec![];
    };
    let mut groups = vec![];
    let layers = stackup::names(d);
    for n in selected(p) {
        let amps = cases(p)
            .filter(|(k, _)| *k == n)
            .map(|(_, v)| {
                rows(&v["loads"])
                    .filter_map(|r| r["current_a"].as_f64())
                    .sum::<f64>()
            })
            .fold(0., f64::max);
        for l in &layers {
            if s.layers.as_ref().is_some_and(|ls| !ls.contains(l)) || !eligible(l, n, d) {
                continue;
            }
            let ids = editable(d, n, l);
            let land_count = objects(d)
                .filter(|o| {
                    o["net"] == n
                        && matches!(o["type"].as_str(), Some("pad" | "via"))
                        && crate::design::routing::on_layer(o, l)
                })
                .count();
            if ids.is_empty() && land_count < 2 {
                continue;
            }
            let power = role(d, l) == "power";
            if objects(d).any(|o| engineering::is_plane(o) && o["net"] == n && face(o) == l) {
                let variants = [7, 8, 9, 10].map(|variant| Step {
                    net: n.to_owned(),
                    layer: l.clone(),
                    method: Method::Hybrid,
                    variant,
                });
                groups.push((power, amps, ids.len(), variants.to_vec()));
                continue;
            }
            let mut picks = vec![];
            let mut push = |method, variant| {
                picks.push(Step {
                    net: n.to_owned(),
                    layer: l.clone(),
                    method,
                    variant,
                });
            };
            if ids.is_empty() {
                push(Method::Hybrid, 0);
            } else {
                push(Method::LocalPour, 0);
                push(Method::Hybrid, 1);
                push(Method::WideTrace, 0);
            }
            if power && s.allow_plane {
                push(Method::Plane, 0);
            }
            if ids.is_empty() {
                push(Method::Hybrid, 1);
            } else {
                push(Method::LocalPour, 1);
                push(Method::Hybrid, 0);
                push(Method::WideTrace, 1);
                push(Method::LocalPour, 2);
                for variant in 3..=6 {
                    push(Method::Hybrid, variant);
                }
            }
            groups.push((power, amps, ids.len(), picks));
        }
    }
    groups.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.total_cmp(&a.1))
            .then_with(|| b.2.cmp(&a.2))
    });
    let mut out = vec![];
    for i in 0..12 {
        for (_, _, _, plans) in &groups {
            if let Some(step) = plans.get(i) {
                out.push(step.clone());
            }
        }
    }
    out
}
pub(super) fn proposals(data: &Value, policy: &Policy, baseline: &Value) -> Vec<Value> {
    let mut plans = options(data, policy);
    let over = |step: &Step| {
        rows(&baseline["power_distribution"]["rails"])
            .any(|r| r["net"] == step.net && r["status"] != "satisfied")
    };
    plans.sort_by_key(|s| !over(s));
    plans
        .into_iter()
        .filter(|s| s.variant < 3 || s.variant >= 7)
        .map(|s| {
            let label = if s.variant >= 7 {
                if s.variant % 2 == 0 {
                    "收缩补强区"
                } else {
                    "扩展补强区"
                }
            } else {
                match s.method {
                    Method::LocalPour => "局部覆铜",
                    Method::Hybrid => "混合供电",
                    Method::WideTrace => "加宽主干",
                    Method::Plane => "专用电源面",
                }
            };
            json!({"name":format!("{} · {} · {label} {}",s.net,s.layer,s.variant+1),"pdn":[s]})
        })
        .collect()
}

pub(super) fn follow_up(task: &super::Task) -> Vec<Value> {
    let Some(last) = task.candidates.last() else {
        return vec![];
    };
    let [s] = last.patch.pdn.as_slice() else {
        return vec![];
    };
    let mut out = vec![];
    let eval = &last.summary["evaluation"];
    if (s.method == Method::LocalPour && s.variant == 0
        || s.method == Method::Hybrid && s.variant == 1)
        && (eval["acceptance"]["physical"] == false
            || rows(&eval["power_distribution"]["rails"])
                .any(|r| r["net"] == s.net && r["status"] != "satisfied"))
    {
        for variant in 3..=6 {
            let step = Step {
                method: Method::Hybrid,
                variant,
                ..s.clone()
            };
            out.push(json!({"name":format!("{} · {} · 主干单侧补强 {}",s.net,s.layer,variant-2),"pdn":[step]}));
        }
    }
    // Accumulate verified repairs on independent rails if more than one
    // rail misses its budget. Always re-evaluate the composite from scratch.
    let mut repairs = vec![];
    for rail in
        rows(&task.baseline["power_distribution"]["rails"]).filter(|r| r["status"] != "satisfied")
    {
        if let Some(step) = task.candidates.iter().find_map(|candidate| {
            let [step] = candidate.patch.pdn.as_slice() else {
                return None;
            };
            let e = &candidate.summary["evaluation"];
            (rail["net"] == step.net
                && e["acceptance"]["physical"] == true
                && rows(&e["power_distribution"]["rails"])
                    .any(|r| r["net"] == step.net && r["status"] == "satisfied"))
            .then_some(step)
        }) {
            repairs.push(step);
        }
    }
    if repairs.len() > 1 {
        out.push(json!({"name":"多路电源联合规划","pdn":repairs}));
    }
    out
}

pub(super) fn apply(data: &mut Value, policy: &Policy, steps: &[Step]) -> Result<Value> {
    let mut allowed = BTreeSet::new();
    for plan in options(data, policy) {
        allowed.insert(super::digest(&plan)?);
    }
    let mut layers = BTreeSet::new();
    let mut nets = BTreeSet::new();
    let mut changes = vec![];
    for step in steps {
        if !allowed.contains(&super::digest(step)?) || !layers.insert((&step.net, &step.layer)) {
            return Err("电源方案超出工况、层或允许操作范围，或重复编辑同一网络和层".into());
        }
        nets.insert(&step.net);
        changes.push(shape::apply(data, step, policy)?);
    }
    Ok(json!({"placements":[],"nets":nets,"power":changes,
        "added":changes.iter().filter(|v|v["zone_id"].is_string() && v["previous_id"].is_null()).count(),
        "updated":changes.iter().filter_map(|v|v["updated"].as_u64()).sum::<u64>(),
        "removed":changes.iter().filter_map(|v|v["removed"].as_u64()).sum::<u64>()}))
}

pub(super) fn signature(data: &Value) -> Result<String> {
    let mut traces = BTreeMap::new();
    let mut zones = vec![];
    for o in objects(data) {
        if engineering::is_plane(o) {
            zones.push((
                &o["net"],
                face(o),
                &o["points"],
                &o["min_thickness"],
                &o["priority"],
            ));
        } else if o["type"] == "track" {
            traces.insert(o["id"].as_str().unwrap_or(""), &o["width"]);
        }
    }
    super::digest(&(zones, traces))
}
