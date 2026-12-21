//! Freeze a radiator during ordinary layout search. Never edit board locks,
//! fabricate clearance distances, or widen an explicitly limited search.
use super::{BTreeMap, BTreeSet, Names, Value, json, rows, text};
use crate::design::{engineering, geometry};
use clipper2_rust::{self as clip, FillRule, Paths64, Point64};
use std::collections::HashSet;

#[derive(Debug)]
pub(in crate::design) struct AntennaProtection {
    nets: Names,
    anchors: Names,
    exclusions: Value,
    pub implicit_scope: bool,
}

impl AntennaProtection {
    pub fn from_board(
        scope: &mut Value,
        data: &Value,
        implicit_scope: bool,
    ) -> Result<Option<Self>, String> {
        let nets: Names = rows(&scope["inferred_antenna_nets"])
            .iter()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        let objects = rows(&data["objects"]);
        // The exported antenna track carries a board-coordinate, all-layer
        // exclusion. Never add it to the live board: it allows the radiator
        // itself, whereas a native keepout forbids every net.
        let mut areas = vec![];
        let mut bounds = vec![];
        for item in objects
            .iter()
            .filter(|o| o["type"] == "track" && o.get("antenna_keepout_nm").is_some())
        {
            let net = text(item, "net");
            let invalid = || format!("天线走线 {} 的网络或 antenna_keepout_nm 无效", item["id"]);
            let [x, y, u, v]: [i64; 4] = serde_json::from_value(item["antenna_keepout_nm"].clone())
                .map_err(|_| invalid())?;
            if x >= u
                || y >= v
                || !nets.contains(net)
                || [x, y, u, v]
                    .iter()
                    .any(|n| n.unsigned_abs() > 2_000_000_000)
            {
                return Err(invalid());
            }
            bounds.push(json!({"net":net,"bounds_nm":[x,y,u,v]}));
            areas.push(json!({"id":item["id"],"type":"keepout","x":x,"y":y,
                "points":[[x,y],[u,y],[u,v],[x,v]]}));
        }
        if nets.is_empty() {
            return Ok(None);
        }
        let parents: BTreeSet<_> = objects
            .iter()
            .filter(|o| nets.contains(text(o, "net")))
            .filter_map(|o| o["parent"].as_str())
            .collect();
        let anchors: Names = objects
            .iter()
            .filter(|o| o["type"] == "footprint" && parents.contains(text(o, "id")))
            .map(|o| text(o, "name").to_owned())
            .collect();
        scope["antenna_protection"] = json!({"nets":nets,"fixed_references":anchors,
            "all_layer_keepouts":bounds,
            "native_keepouts":objects.iter().filter(|o| o["type"]=="keepout").count()});
        Ok(Some(Self {
            nets,
            anchors,
            exclusions: json!({"objects":areas}),
            implicit_scope,
        }))
    }

    pub fn restrict(
        &self,
        data: &Value,
        movable: &mut Names,
        allowed: &mut Option<Names>,
        supplies: &Names,
    ) -> Result<(), String> {
        movable.retain(|name| !self.anchors.contains(name));
        if let Some(requested) = allowed {
            requested.retain(|net| !self.nets.contains(net));
            if requested.is_empty() {
                return Err(
                    "指定的网络均为已保护的印制天线，请先通过 project.antenna 重新设计".into(),
                );
            }
        } else {
            let mut signals: Names = rows(&data["objects"])
                .iter()
                .filter_map(|o| o["net"].as_str())
                .filter(|n| !n.is_empty() && !self.nets.contains(*n) && !supplies.contains(*n))
                .map(String::from)
                .collect();
            signals.retain(|n| !engineering::is_power_or_ground(data, n));
            *allowed = Some(signals);
        }
        Ok(())
    }

    // A power trial or zone refill can change copper outside the set of
    // directly edited signals. Compare the prepared board on every replay.
    fn geometry<'a>(&self, data: &'a Value) -> BTreeMap<&'a str, &'a Value> {
        rows(&data["objects"])
            .iter()
            .filter(|o| {
                self.nets.contains(text(o, "net"))
                    || o["type"] == "keepout"
                    || o["type"] == "footprint" && self.anchors.contains(text(o, "name"))
            })
            .map(|o| (text(o, "id"), o))
            .collect()
    }

    pub fn verify(&self, before: &Value, after: &Value) -> Result<(), String> {
        if self.geometry(before) != self.geometry(after) {
            return Err("候选改变了印制天线、馈点器件或原生禁布区，请重新核对前置设计条件".into());
        }
        if rows(&self.exclusions["objects"]).is_empty() {
            return Ok(());
        }
        let original: BTreeMap<_, _> = rows(&before["objects"])
            .iter()
            .map(|o| (text(o, "id"), o))
            .collect();
        let skip = HashSet::new();
        let clear = geometry::route_check(&self.exclusions, &skip, 0);
        for o in rows(&after["objects"]) {
            let previous = original.get(text(o, "id")).copied();
            if previous == Some(o) {
                continue;
            }
            let blocked = match text(o, "type") {
                "track" | "via" | "pad" => !clear(std::slice::from_ref(o)),
                "footprint" => {
                    let mut body = o.clone();
                    body["type"] = json!("pad");
                    body["shape"] = json!("rect");
                    !clear(&[body])
                }
                "zone" => self.new_fill(o, previous)?,
                _ => false,
            };
            if blocked {
                return Err(format!("候选图元 {} 侵入天线跨层净空", o["id"]));
            }
        }
        Ok(())
    }

    // Refilling a large plane can retriangulate the entire plane. Compare
    // copper areas inside the reserved space, not triangle identities.
    fn new_fill(&self, zone: &Value, previous: Option<&Value>) -> Result<bool, String> {
        fn paths(polygons: &[Value]) -> Result<Paths64, String> {
            polygons
                .iter()
                .map(|ring| {
                    rows(ring)
                        .iter()
                        .map(|p| {
                            let err = "无法核对天线净空内的覆铜";
                            Ok(Point64::new(
                                p[0].as_i64().ok_or(err)?,
                                p[1].as_i64().ok_or(err)?,
                            ))
                        })
                        .collect()
                })
                .collect()
        }
        let windows: Vec<_> = rows(&self.exclusions["objects"])
            .iter()
            .map(|o| o["points"].clone())
            .collect();
        let keepouts = paths(&windows)?;
        let occupied = |z: &Value| -> Result<Paths64, String> {
            let fill = paths(rows(&z["filled_polygons"]))?;
            Ok(clip::intersect_64(&fill, &keepouts, FillRule::NonZero))
        };
        let now = occupied(zone)?;
        if now.is_empty() {
            return Ok(false);
        }
        let Some(old) = previous.filter(|o| {
            o["type"] == "zone" && o["net"] == zone["net"] && o["layer"] == zone["layer"]
        }) else {
            return Ok(true);
        };
        Ok(!clip::difference_64(&now, &occupied(old)?, FillRule::NonZero).is_empty())
    }
}
