//! Evidence is calculated only on the freshly refilled preview. A saved mesh
//! participates in the freshness check, never in the coverage calculation.
use super::{Policy, Result, connectivity::PourContacts, engineering};
use crate::design::{geometry, stackup};
use clipper2_rust::{self as clip, FillRule, Paths64, Point64, PointInPolygonResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Layer {
    net: String,
    min_coverage: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
// Independent user-selected guards in a versioned JSON contract.
#[allow(clippy::struct_excessive_bools)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Requirements {
    pub required: bool,
    layers: BTreeMap<String, Layer>,
    remove_islands: bool,
    max_floating_islands: u64,
    require_ground_stitching: bool,
    require_reference_continuity: bool,
    refill_after_routing: bool,
}

impl Default for Requirements {
    fn default() -> Self {
        Self {
            required: true,
            layers: BTreeMap::new(),
            remove_islands: true,
            max_floating_islands: 0,
            require_ground_stitching: false,
            require_reference_continuity: false,
            refill_after_routing: true,
        }
    }
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}

pub(super) fn passes(policy: &Policy, report: &Value) -> bool {
    policy.copper_pour.as_ref().is_none_or(|p| !p.required)
        || report["copper_pour"]["passed"] == true
}

impl Requirements {
    pub(super) fn validate(&self, data: Option<&Value>) -> Result<()> {
        if !self.required {
            return Ok(());
        }
        if self.layers.is_empty() {
            return Err("覆铜策略至少需要一个铜层".into());
        }
        if !self.refill_after_routing {
            return Err("覆铜策略必须在布线后重铺".into());
        }
        let stack = data.map(stackup::names);
        for (layer, rule) in &self.layers {
            if !stackup::is_copper(layer)
                || geometry::layer_name(layer) != layer
                || stack.as_ref().is_some_and(|ls| !ls.contains(layer))
            {
                return Err(format!("覆铜策略包含无效铜层：{layer}"));
            }
            let net = rule.net.as_str();
            if net.trim().is_empty()
                || net.trim() != net
                || data.is_some_and(|d| {
                    !rows(&d["objects"]).iter().any(|o| {
                        o["net"] == net
                            && matches!(o["type"].as_str(), Some("via" | "pad" | "zone" | "track"))
                    })
                })
            {
                return Err(format!("覆铜网络不存在：{net}"));
            }
            if !(rule.min_coverage > 0. && rule.min_coverage <= 1.) {
                return Err(format!("{layer} 的 min_coverage 必须大于 0 且不超过 1"));
            }
        }
        Ok(())
    }
}

fn triangles(v: &Value) -> Option<Vec<[[i64; 2]; 3]>> {
    let mut result = Vec::new();
    for poly in v.as_array()? {
        let [a, b, c] = poly.as_array()?.as_slice() else {
            return None;
        };
        let point = |p: &Value| Some([p[0].as_i64()?, p[1].as_i64()?]);
        let mut triangle = [point(a)?, point(b)?, point(c)?];
        triangle.sort_unstable();
        result.push(triangle);
    }
    result.sort_unstable();
    Some(result)
}

fn current(zone: &Value, cached: &Value) -> bool {
    let (new, old) = (&zone["filled_polygons"], &cached["filled_polygons"]);
    cached["filled"] == true
        && cached["removed_islands"] == zone["removed_islands"]
        && cached["area_mm2"]
            .as_f64()
            .zip(zone["area_mm2"].as_f64())
            .is_some_and(|(a, b)| (a - b).abs() <= 1e-12 * b.max(1.))
        && (old == new || triangles(old).is_some_and(|t| Some(t) == triangles(new)))
}

pub(super) fn mesh(zone: &Value) -> Paths64 {
    // The native refill has already triangulated and verified these points.
    rows(&zone["filled_polygons"])
        .iter()
        .map(|poly| {
            rows(poly)
                .iter()
                .map(|p| Point64::new(p[0].as_i64().unwrap(), p[1].as_i64().unwrap()))
                .collect()
        })
        .collect()
}

fn area(zones: usize, paths: &Paths64) -> f64 {
    // Each individual refill is non-overlapping, but two authored zones of
    // the same net can overlap or even have identical boundaries.
    if zones > 1 {
        clip::area_paths(&clip::union_subjects_64(paths, FillRule::NonZero))
    } else {
        clip::area_paths(paths)
    }
}

// Sample the plated annulus, never the empty centre of a hole. A via that
// belongs to a connected ground net may still miss a specific plane.
fn touches(paths: &Paths64, via: &Value) -> bool {
    let (Some(x), Some(y), Some(diameter), Some(drill)) = (
        via["x"].as_i64(),
        via["y"].as_i64(),
        via["diameter"].as_i64(),
        via["drill"].as_i64(),
    ) else {
        return false;
    };
    if drill <= 0 || drill >= diameter || diameter > 2_000_000_000 || via["plated"] == false {
        return false;
    }
    let radius = (drill + diameter) / 4;
    let probes = [
        [x - radius, y],
        [x + radius, y],
        [x, y - radius],
        [x, y + radius],
    ];
    paths.iter().any(|tri| {
        if tri.iter().all(|p| p.x < x - radius)
            || tri.iter().all(|p| p.x > x + radius)
            || tri.iter().all(|p| p.y < y - radius)
            || tri.iter().all(|p| p.y > y + radius)
        {
            return false;
        }
        probes.iter().any(|&[x, y]| {
            clip::point_in_polygon(Point64::new(x, y), tri) != PointInPolygonResult::IsOutside
        })
    })
}

fn references(report: &Value, pairs: &[Value]) -> (usize, Vec<String>) {
    let mut checks = 0;
    let mut failed = vec![];
    for pair in pairs {
        let name = pair["name"].as_str().unwrap_or_default();
        if !pair["reference_net"].is_string() {
            failed.push(format!("{name} 缺少 reference_net，无法验证参考连续性"));
            continue;
        }
        checks += 1;
        let valid = rows(&report["pair_analysis"])
            .iter()
            .find(|p| p["name"] == name)
            .is_some_and(|p| {
                p["complete"] == true
                    && rows(&p["nets"]).len() == 2
                    && rows(&p["nets"]).iter().all(|n| {
                        let t = &n["return_topology"];
                        t["complete"] == true
                            && t["reference_net"] == pair["reference_net"]
                            && [
                                "unknown_count",
                                "unknown_gap_nm",
                                "unbridged_count",
                                "plane_gap_nm",
                            ]
                            .iter()
                            .all(|k| t[k] == 0)
                    })
            });
        if !valid {
            failed.push(format!("{name} 参考平面不连续或缺少有效回流证据"));
        }
    }
    (checks, failed)
}

// A task can omit per-layer thresholds for a split power plane. Its stored
// mesh still participates in DRC, connectivity and return-path analysis.
fn stale_zones<'a>(data: &'a Value, original: Option<&Value>) -> BTreeSet<&'a str> {
    let Some(source) = original else {
        return BTreeSet::new();
    };
    let previous: HashMap<_, _> = rows(&source["objects"])
        .iter()
        .filter(|o| o["type"] == "zone")
        .filter_map(|z| Some((z["id"].as_str()?, z)))
        .collect();
    rows(&data["objects"])
        .iter()
        .filter(|o| o["type"] == "zone")
        .filter_map(|z| {
            let id = z["id"].as_str()?;
            previous
                .get(id)
                .is_none_or(|old| !current(z, old))
                .then_some(id)
        })
        .collect()
}

struct Stitch<'a> {
    net: &'a str,
    span: (usize, usize),
    via: &'a Value,
    anchored: bool,
    planes: usize,
    touches: usize,
}

fn ground_vias<'a>(data: &'a Value, stack: &[String], contacts: &PourContacts) -> Vec<Stitch<'a>> {
    rows(&data["objects"])
        .iter()
        .filter(|o| o["type"] == "via")
        .filter_map(|via| {
            let net = via["net"].as_str()?;
            if !engineering::is_ground(data, net) || stackup::check_via(via, stack).is_err() {
                return None;
            }
            Some(Stitch {
                net,
                via,
                span: stackup::span(via, stack)?,
                anchored: contacts.anchored_vias.contains(via["id"].as_str()?),
                planes: 0,
                touches: 0,
            })
        })
        .collect()
}

struct Evidence<'a> {
    outline: f64,
    contacts: &'a PourContacts,
    stale: BTreeSet<&'a str>,
    vias: Vec<Stitch<'a>>,
    blockers: Vec<String>,
    needs_setup: bool,
}

impl Evidence<'_> {
    fn measure(
        &mut self,
        data: &Value,
        i: usize,
        layer: &str,
        rule: &Layer,
        policy: &Requirements,
        task: &Policy,
    ) -> Value {
        let net = rule.net.as_str();
        let start = self.blockers.len();
        let zones: Vec<_> = rows(&data["objects"])
            .iter()
            .filter(|o| {
                engineering::is_plane(o)
                    && o["net"] == net
                    && o["layer"].as_str().map(geometry::layer_name) == Some(layer)
            })
            .collect();
        let filled = zones
            .iter()
            .filter(|o| o["filled"] == true && !rows(&o["filled_polygons"]).is_empty())
            .count();
        let removed: u64 = zones
            .iter()
            .filter_map(|o| o["removed_islands"].as_u64())
            .sum();
        let ids: Vec<_> = zones.iter().filter_map(|z| z["id"].as_str()).collect();
        let floating: BTreeSet<_> = ids
            .iter()
            .filter_map(|id| self.contacts.floating_by_zone.get(*id))
            .flatten()
            .collect();
        let paths: Paths64 = zones.iter().flat_map(|z| mesh(z)).collect();
        let area = area(zones.len(), &paths);
        let coverage = if self.outline > 0. {
            area / self.outline
        } else {
            0.
        };
        if zones.is_empty() {
            self.needs_setup |= !super::distribution::can_create(data, task, net, layer);
            self.blockers.push(format!("{layer} · {net} 缺少覆铜区"));
        } else if filled < zones.len() || area <= 0. {
            self.blockers.push(format!("{layer} · {net} 存在空铜区"));
        } else if coverage < rule.min_coverage {
            self.blockers
                .push(format!("{layer} · {net} 覆铜率低于目标"));
        }
        if policy.remove_islands && zones.iter().any(|z| z["remove_islands"] != true) {
            self.needs_setup = true;
            self.blockers
                .push(format!("{layer} · {net} 未启用孤岛移除"));
        }
        let cache_current = ids.iter().all(|id| !self.stale.contains(id));
        for via in &mut self.vias {
            let (from, to) = via.span;
            if via.net == net && (from..=to).contains(&i) {
                via.planes += 1;
                if via.anchored && via.touches < 2 && touches(&paths, via.via) {
                    via.touches += 1;
                }
            }
        }
        json!({"layer":layer,"net":net,"min_coverage":rule.min_coverage,"coverage":coverage,
            "area_mm2":area / 1e12,"zones":zones.len(),"filled":filled,"removed_islands":removed,
            "floating_islands":floating.len(),"cache_current":cache_current,
            "passed":cache_current && start == self.blockers.len() && floating.len() as u64 <= policy.max_floating_islands})
    }
}

impl Requirements {
    pub(super) fn inspect(
        &self,
        data: &Value,
        original: Option<&Value>,
        contacts: &PourContacts,
        report: &Value,
        task: &Policy,
    ) -> Value {
        let outline = engineering::board_outline(data).map_or(0., |path| clip::area(&path));
        let stack = stackup::names(data);
        let mut evidence = Evidence {
            outline,
            contacts,
            stale: stale_zones(data, original),
            vias: ground_vias(data, &stack, contacts),
            blockers: vec![],
            needs_setup: outline <= 0.,
        };
        if evidence.needs_setup {
            evidence
                .blockers
                .push("缺少封闭板框，无法计算覆铜率".into());
        }
        for zone in rows(&data["objects"]).iter().filter(|z| {
            z["type"] == "zone"
                && z["id"]
                    .as_str()
                    .is_some_and(|id| evidence.stale.contains(id))
        }) {
            let layer = geometry::layer_name(zone["layer"].as_str().unwrap_or_default());
            let net = zone["net"].as_str().unwrap_or_default();
            evidence.needs_setup = true;
            evidence
                .blockers
                .push(format!("{layer} · {net} 覆铜缓存已过期，请重铺"));
        }
        let layers: Vec<_> = stack
            .iter()
            .enumerate()
            .filter_map(|(i, layer)| {
                self.layers
                    .get(layer)
                    .map(|rule| evidence.measure(data, i, layer, rule, self, task))
            })
            .collect();
        let islands: BTreeSet<_> = contacts.floating_by_zone.values().flatten().collect();
        let mut blockers = evidence.blockers;
        let mut needs_setup = evidence.needs_setup;
        if islands.len() as u64 > self.max_floating_islands {
            blockers.push("悬浮铜岛数量超过上限".into());
        }
        let stitching_vias = evidence.vias.iter().filter(|v| v.touches >= 2).count();
        if self.require_ground_stitching && stitching_vias == 0 {
            needs_setup |= !evidence.vias.iter().any(|v| v.planes >= 2);
            blockers.push("缺少连接两个地铜层的有效缝合过孔".into());
        }
        let pairs = rows(&data["rules"]["differential_pairs"]);
        let (checks, failures) = references(report, pairs);
        let reference_passed = checks > 0 && failures.is_empty();
        if self.require_reference_continuity {
            needs_setup |= pairs.is_empty() || checks != pairs.len();
            if pairs.is_empty() {
                blockers.push("缺少指定 reference_net 的差分对，无法验证参考连续性".into());
            }
            blockers.extend(failures);
        }
        json!({"passed":blockers.is_empty(),"needs_setup":needs_setup,"layers":layers,"board_area_mm2":outline / 1e12,
               "cache_current":evidence.stale.is_empty(),"floating_islands":islands.len(),"stitching_vias":stitching_vias,
               "reference_checks":checks,"reference_passed":reference_passed,"blockers":blockers})
    }
}
