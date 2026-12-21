//! Build signal trees against the actual copper. Rip up all selected networks
//! together, then reconnect their islands in a deterministic order. Frozen
//! nets stay in the scene as obstacles, including power and ground.
use super::{Policy, Result, engineering};
use crate::design::{connectivity, geometry, routing, stackup};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

#[derive(Default)]
struct Network {
    pads: Vec<[i64; 2]>,
    widths: BTreeSet<i64>,
    remove: Vec<String>,
    vias: Vec<String>,
    via_sizes: BTreeSet<(i64, i64)>,
    frozen: bool,
}

impl Network {
    fn add(&mut self, o: &Value) {
        match o["type"].as_str() {
            Some("pad") => self
                .pads
                .push([o["x"].as_i64().unwrap_or(0), o["y"].as_i64().unwrap_or(0)]),
            Some("track" | "via") if engineering::replaceable_copper(o) => {
                let id = o["id"].as_str().unwrap_or_default().to_owned();
                if o["type"] == "track" {
                    self.widths.insert(o["width"].as_i64().unwrap_or(250_000));
                    self.remove.push(id);
                } else {
                    if o["via_type"].as_str().is_some_and(|kind| kind != "through") {
                        self.frozen = true;
                    }
                    if let (Some(diameter), Some(drill)) =
                        (o["diameter"].as_i64(), o["drill"].as_i64())
                    {
                        self.via_sizes.insert((diameter, drill));
                    }
                    self.vias.push(id);
                }
            }
            Some("zone") if engineering::is_teardrop(o) => {}
            Some("zone" | "track" | "via") => self.frozen = true,
            _ => {}
        }
    }
    fn span(&self) -> i64 {
        let range = |k: usize| {
            let axis = self.pads.iter().map(|p| p[k]);
            axis.clone()
                .max()
                .unwrap_or(0)
                .saturating_sub(axis.min().unwrap_or(0))
        };
        range(0).saturating_add(range(1))
    }
}

pub(super) struct Index {
    nets: BTreeMap<String, Network>,
    pub ranked: Vec<String>,
    pub focus: BTreeSet<String>,
    pub simulation_focus: BTreeSet<String>,
    pub mandatory: BTreeSet<String>,
    pub pairs: BTreeSet<String>,
    monitored: Vec<Value>,
    min_drill: Option<i64>,
    pub frozen: Vec<String>,
}

impl Index {
    pub fn new(data: &Value, policy: &Policy, report: &Value, pairs: &[Value]) -> Self {
        let mut nets = BTreeMap::<String, Network>::new();
        for o in rows(&data["objects"]) {
            let Some(net) = o["net"].as_str().filter(|s| !s.is_empty()) else {
                continue;
            };
            if policy.nets.as_ref().is_none_or(|set| set.contains(net)) {
                nets.entry(net.to_owned()).or_default().add(o);
            }
        }
        let mut frozen = Vec::new();
        nets.retain(|net, n| {
            if n.pads.len() < 2 || engineering::is_power_or_ground(data, net) {
                return false;
            }
            if n.frozen || n.widths.len() > 1 || n.via_sizes.len() > 1 || n.pads.len() > 256 {
                if frozen.len() < 12 {
                    frozen.push(net.clone());
                }
                return false;
            }
            true
        });
        let simulation_focus: BTreeSet<_> = rows(&report["hotspots"])
            .filter(|h| h["action"] == "review_simulation")
            .flat_map(|h| rows(&h["nets"]))
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let mut focus = BTreeSet::new();
        let mut mandatory = BTreeSet::new();
        for hotspot in rows(&report["hotspots"]) {
            for net in rows(&hotspot["nets"])
                .filter_map(Value::as_str)
                .filter(|net| nets.contains_key(*net))
            {
                focus.insert(net.to_owned());
                if matches!(
                    hotspot["action"].as_str(),
                    Some("restore_connectivity" | "repair_drc")
                ) {
                    mandatory.insert(net.to_owned());
                }
            }
        }
        // The task can add pairs discovered from copper or SI endpoints.
        // Keep the merged declarations even for nets outside the editable set.
        let monitored = pairs.to_vec();
        let pairs: BTreeSet<_> = pairs
            .iter()
            .flat_map(|p| [&p["positive"], &p["negative"]])
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect();
        let lengths = engineering::track_lengths(data);
        let mut ranked: Vec<_> = nets.keys().cloned().collect();
        ranked.sort_by_key(|net| {
            let tree = &nets[net];
            let length = lengths.get(net.as_str()).copied().unwrap_or_default() as i64;
            let score = length
                .saturating_sub(tree.span())
                .saturating_add(
                    i64::try_from(tree.vias.len())
                        .unwrap_or_default()
                        .saturating_mul(1_000_000),
                )
                .saturating_add(
                    i64::try_from(tree.remove.len())
                        .unwrap_or_default()
                        .saturating_mul(100_000),
                );
            (
                !mandatory.contains(net),
                pairs.contains(net),
                !simulation_focus.contains(net),
                !focus.contains(net),
                std::cmp::Reverse(score),
            )
        });
        Self {
            nets,
            ranked,
            focus,
            simulation_focus,
            mandatory,
            pairs,
            monitored,
            min_drill: policy
                .brief
                .as_ref()
                .filter(|b| b["items"]["manufacturing"]["state"] == "required")
                .and_then(|b| b["items"]["manufacturing"]["min_via_mm"].as_f64())
                .map(|mm| (mm * 1e6).round() as i64),
            frozen,
        }
    }

    fn via_size(&self, data: &Value, net: &str) -> Option<(i64, i64)> {
        let original = self.nets[net].via_sizes.first().copied();
        let Some(min) = self.min_drill else {
            return original;
        };
        let rule = |key: &str| data["rules"][key].as_i64().unwrap_or(0);
        let (diameter, drill) = original.unwrap_or((600_000, 300_000));
        let selected = drill.max(min).max(rule("min_drill"));
        let ring = rule("min_annular_ring").saturating_mul(2).max(1);
        Some((
            diameter
                .max(rule("min_via_diameter"))
                .max(selected.saturating_add(ring)),
            selected,
        ))
    }

    pub fn incident(&self, data: &Value, updates: &[Value]) -> Option<Vec<String>> {
        let ids: BTreeSet<_> = updates.iter().filter_map(|u| u["id"].as_str()).collect();
        let mut nets = self.mandatory.clone();
        for pad in rows(&data["objects"]).filter(|o| {
            o["type"] == "pad" && o["parent"].as_str().is_some_and(|id| ids.contains(id))
        }) {
            if let Some(net) = pad["net"].as_str().filter(|n| !n.is_empty()) {
                if super::trial::poured_ground(data, pad) {
                    continue;
                }
                if !self.nets.contains_key(net) || self.pairs.contains(net) {
                    return None;
                }
                nets.insert(net.to_owned());
            }
        }
        Some(
            self.ranked
                .iter()
                .filter(|n| nets.contains(*n))
                .cloned()
                .collect(),
        )
    }

    pub fn route(&self, data: &Value, plan: &Plan) -> Result<Value> {
        let mut remove = BTreeSet::new();
        for net in &plan.nets {
            let tree = &self.nets[net];
            remove.extend(tree.remove.iter().cloned());
            if plan.fresh_vias {
                remove.extend(tree.vias.iter().cloned());
            }
        }
        let mut updates = plan.updates.clone();
        let mut add = Vec::new();
        if let Some(pair) = &plan.paired {
            updates.extend(rows(&pair["updates"]).cloned());
            add.extend(rows(&pair["add"]).cloned());
            remove.extend(
                rows(&pair["remove_ids"])
                    .filter_map(Value::as_str)
                    .map(str::to_owned),
            );
        }
        let mut scene = engineering::routing_scene(data);
        if !self.monitored.is_empty() {
            scene["rules"]["differential_pairs"] = json!(self.monitored);
        }
        scene["objects"]
            .as_array_mut()
            .ok_or("缺少图元")?
            .retain(|o| !o["id"].as_str().is_some_and(|s| remove.contains(s)));
        scene["objects"]
            .as_array_mut()
            .unwrap()
            .extend(add.iter().cloned());
        if !updates.is_empty() {
            geometry::edit(
                "pcb",
                &mut scene,
                "object.update_many",
                &json!({"updates":updates}),
            )?;
        }

        let mut quota = 128usize;
        for net in &plan.nets {
            let width = self.nets[net].widths.first().copied();
            let wires = airwires(&scene, net)?;
            if wires.is_empty() {
                continue;
            }
            quota = quota
                .checked_sub(wires.len())
                .ok_or("本轮连接树超过搜索上限")?;
            let start = scene["objects"].as_array().unwrap().len();
            let parts = if !plan.grid
                && let Some(lines) = walk(&mut scene, net, width, &wires, plan.variant)
            {
                lines
            } else {
                scene["objects"].as_array_mut().unwrap().truncate(start);
                grid(
                    &mut scene,
                    net,
                    width,
                    plan.variant,
                    self.via_size(data, net),
                )?
            };
            add.extend(parts);
        }
        // The grid router uses session IDs. Assign reproducible IDs to the
        // finished patch so replay and comparison survive a fresh process.
        let mut used: BTreeSet<_> = rows(&data["objects"])
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        for (i, line) in add.iter_mut().enumerate() {
            line.as_object_mut().ok_or("生成的走线无效")?.remove("id");
            let mut seed = format!("routing-task/{i}/{line}");
            // A board reopened after adoption can contain this exact geometry.
            // The trial protocol forbids reusing even a removed object's ID.
            loop {
                let id = Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.as_bytes()).to_string();
                if used.insert(id.clone()) {
                    line["id"] = json!(id);
                    break;
                }
                seed.push('/');
            }
        }
        Ok(json!({"name":plan.name,"updates":updates,"remove_ids":remove,"add":add}))
    }
}

#[derive(serde::Serialize, Clone, Debug)]
pub(super) struct Plan {
    pub name: String,
    pub updates: Vec<Value>,
    pub nets: Vec<String>,
    pub variant: usize,
    pub fresh_vias: bool,
    pub grid: bool,
    pub paired: Option<Value>,
}

// Compute the MST on the affected net only. Other copper is retained in the
// routing scene for collision checks, not as terminals to visit.
fn airwires(data: &Value, net: &str) -> Result<Vec<Value>> {
    let subset = json!({"layers":data["layers"],"objects":rows(&data["objects"]).filter(|o|o["net"]==net).collect::<Vec<_>>()});
    let mut report = connectivity::inspect(&subset);
    if report["complete"] != true {
        return Err(format!("{net} 导体形状不支持完整检查"));
    }
    Ok(report["airwires"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default())
}

fn walk(
    scene: &mut Value,
    net: &str,
    width: Option<i64>,
    wires: &[Value],
    variant: usize,
) -> Option<Vec<Value>> {
    let layers = stackup::names(scene);
    let mut added = Vec::new();
    for wire in wires {
        let layer = {
            let terminal =
                |end: &str| rows(&scene["objects"]).find(|o| o["id"] == wire[end]["object_id"]);
            let from = terminal("from")?;
            let to = terminal("to")?;
            layers
                .iter()
                .filter(|l| {
                    engineering::automatic_layer(scene, net, l)
                        && routing::on_layer(from, l)
                        && routing::on_layer(to, l)
                })
                .min_by_key(|l| (*l != &wire["from"]["layer"], *l != &wire["to"]["layer"]))?
        };
        let width =
            width.unwrap_or_else(|| routing::default_width(&scene["rules"], net, layer, 200_000));
        let parts = routing::search_path(scene, wire, layer, width, variant)?;
        scene["objects"]
            .as_array_mut()?
            .extend(parts.iter().cloned());
        added.extend(parts);
    }
    Some(added)
}

fn grid(
    scene: &mut Value,
    net: &str,
    width: Option<i64>,
    variant: usize,
    via: Option<(i64, i64)>,
) -> Result<Vec<Value>> {
    let mut params = json!({"nets":[net],"limit":128,"grid_nm":(if variant==0 {100_000} else {50_000}).min(width.unwrap_or(200_000))});
    if let Some(width) = width {
        params["width"] = json!(width);
    }
    if let Some((diameter, drill)) = via {
        params["via_diameter"] = json!(diameter);
        params["via_drill"] = json!(drill);
    }
    let mut report = engineering::route_grid(scene, &params)?;
    if report["attempted"] != report["connected"] || report["budget_exhausted"] == true {
        let reason = report["failed"][0]["reason"]["message"]
            .as_str()
            .unwrap_or("寻路预算不足");
        return Err(format!("{net} 未能完成重布，{reason}"));
    }
    Ok(report["segments"]
        .as_array_mut()
        .map(std::mem::take)
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use engineering::channel::{ChannelMap, Hit};

    #[test]
    fn task_only_pair_survives_rip_up_and_walk_shortcuts() {
        // The board has no declared pair or recognizable suffixes. Only the
        // task supplies polarity. Neither side of that pair is editable.
        let mut data = json!({"rules":{"clearance":100_000,"max_vias":0},"objects":[
            {"id":"edge","type":"outline","x":0,"y":0,"w":16_000_000,"h":10_000_000},
            {"id":"left","type":"pad","net":"signal","layer":"F.Cu","x":-6_000_000,"y":0,"w":500_000,"h":500_000},
            {"id":"right","type":"pad","net":"signal","layer":"F.Cu","x":6_000_000,"y":0,"w":500_000,"h":500_000}
        ]});
        for (net, reach, y) in [
            ("one", 4_000_000, -500_000),
            ("two", 4_000_000, 500_000),
            ("signal", 6_000_000, 0),
        ] {
            data["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"id":net,"net":net,
            "type":"track","layer":"F.Cu","width":200_000,"x":-reach,"x2":reach,"y":y,"y2":y}));
        }
        let pair = json!({"name":"critical","positive":"one","negative":"two"});
        let index = Index::new(
            &data,
            &Policy::default(),
            &json!({}),
            std::slice::from_ref(&pair),
        );
        let mut monitored = data.clone();
        monitored["rules"]["differential_pairs"] = json!([pair]);
        let map = ChannelMap::new(&monitored, "signal");
        assert!(!map.is_empty());
        for grid in [false, true] {
            let plan = Plan {
                name: "detour".into(),
                updates: vec![],
                nets: vec!["signal".into()],
                variant: 0,
                fresh_vias: true,
                grid,
                paired: None,
            };
            let patch = index.route(&data, &plan).unwrap();
            assert_eq!(patch["remove_ids"], json!(["signal"]));
            assert!(rows(&patch["add"]).count() > 1);
            for o in rows(&patch["add"]) {
                let pt = |x: &str, y: &str| [o[x].as_i64().unwrap(), o[y].as_i64().unwrap()];
                assert_eq!(o["width"], 200_000);
                assert_eq!(o["net"], "signal");
                assert_ne!(
                    map.evaluate("F.Cu", pt("x", "y"), pt("x2", "y2"), 200_000),
                    Hit::Forbidden
                );
            }
        }
        assert!(data["rules"].get("differential_pairs").is_none());
    }
}
