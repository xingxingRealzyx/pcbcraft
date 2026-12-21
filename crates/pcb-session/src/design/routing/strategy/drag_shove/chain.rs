//! A rounded corner and its incident tracks share movable joints. Move the
//! colliding portion as one rigid chain and reconnect only external contacts.
use super::{
    DragShove, Issues, Route, anchors, endpoints, error, geometry, minimum_shift, movable, objects,
    swept, upsert,
};
use crate::design::routing::route_segments;
use pcb_ir::Point;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};

pub(super) fn is_arc(item: &Value) -> bool {
    item["type"] == "track"
        && item["locked"] != true
        && endpoints(item).is_some()
        && item["mid_x"].is_i64()
        && item["mid_y"].is_i64()
        && item["pts"].as_array().is_some_and(|pts| pts.len() >= 3)
}

pub(super) fn colliding_chain(
    board: &Value,
    seed: &Value,
    collisions: &BTreeSet<&str>,
) -> Vec<Value> {
    let mut chain = vec![seed.clone()];
    // A short drag may catch only the straight between two fillets. Carry
    // those bends too, or the old endpoint would pin the straight in place.
    let mut candidates: Vec<_> = objects(board)
        .iter()
        .filter(|item| {
            item["id"] != seed["id"]
                && item["net"] == seed["net"]
                && crate::design::routing::on_layer(
                    item,
                    seed["layer"].as_str().unwrap_or("Top Layer"),
                )
                && (is_arc(item)
                    || movable(item)
                        && item["id"]
                            .as_str()
                            .is_some_and(|id| collisions.contains(id)))
        })
        .collect();
    let mut index = 0;
    while index < chain.len() && chain.len() <= 32 {
        let joints = endpoints(&chain[index]).expect("track endpoints");
        candidates.retain(|item| {
            if endpoints(item).is_some_and(|pair| pair.iter().any(|p| joints.contains(p))) {
                chain.push((*item).clone());
                false
            } else {
                true
            }
        });
        index += 1;
    }
    chain
}

// Use the same tessellation as copper clearance for every piece of the
// translated arc. Its chord alone would miss obstacles inside the bend.
fn track_sweep(track: &Value, target: &Value, prefix: &str) -> Vec<Value> {
    let (Some(start), Some(end)) = (track["pts"].as_array(), target["pts"].as_array()) else {
        return swept(track, target, prefix);
    };
    let chord = |pair: &[Value]| {
        json!({"net":track["net"],"layer":track["layer"],"width":track["width"],
          "x":pair[0][0],"y":pair[0][1],"x2":pair[1][0],"y2":pair[1][1]})
    };
    start
        .windows(2)
        .zip(end.windows(2))
        .enumerate()
        .flat_map(|(index, (old, new))| {
            swept(&chord(old), &chord(new), &format!("{prefix}/{index}"))
        })
        .collect()
}

impl DragShove<'_> {
    fn reconnect(
        &mut self,
        track: &Value,
        target: &Value,
        outside: &Value,
    ) -> Result<Vec<Value>, Issues> {
        let id = track["id"].as_str().expect("track id");
        let pinned = anchors(outside, track).ok_or_else(|| {
            vec![error(
                "SHOVE_FIXED",
                "邻线中间有固定连接，无法推挤",
                Some(id),
            )]
        })?;
        let old = endpoints(track).expect("track endpoints");
        let new = endpoints(target).expect("translated endpoints");
        let mut links = Vec::new();
        for i in 0..2 {
            if !pinned[i] {
                continue;
            }
            let route = Route {
                start: Point::new(old[i][0], old[i][1]),
                end: Point::new(new[i][0], new[i][1]),
                net: track["net"].as_str().unwrap_or(""),
                layer: track["layer"].as_str().unwrap_or("Top Layer"),
                width: track["width"].as_i64().unwrap_or(250_000),
                clearance: self.clearance,
                style: self.style,
            };
            let path = route
                .walk(&self.board, &HashSet::new(), self.remaining)
                .ok_or_else(|| {
                    vec![error(
                        "SHOVE_BLOCKED",
                        "无法保留邻线端点的原有连接",
                        Some(id),
                    )]
                })?;
            links.extend(route_segments(
                id,
                0,
                &path,
                route.net,
                route.layer,
                route.width,
            ));
        }
        Ok(links)
    }

    pub(super) fn move_chain(
        &mut self,
        chain: &[Value],
        ignored: &HashSet<String>,
        depth: usize,
    ) -> Result<(), Issues> {
        if chain.len() > 32 {
            return Err(vec![error("SHOVE_LIMIT", "推挤超过搜索预算", None)]);
        }
        let ids: HashSet<_> = chain
            .iter()
            .map(|item| item["id"].as_str().expect("track id").to_owned())
            .collect();
        let reserved: Vec<_> = objects(&self.board)
            .iter()
            .filter(|o| o["id"].as_str().is_some_and(|id| ignored.contains(id)))
            .cloned()
            .collect();
        let mut translated = minimum_shift(chain, &reserved, self.delta, self.clearance)
            .ok_or_else(|| {
                vec![error(
                    "SHOVE_BLOCKED",
                    "没有足够空间推开邻线",
                    chain[0]["id"].as_str(),
                )]
            })?;
        let outside = json!({"objects": objects(&self.board).iter().filter(|o|
            o["net"] == chain[0]["net"] && !ids.contains(o["id"].as_str().unwrap_or("")))
            .collect::<Vec<_>>()});
        let mut sweep = Vec::new();
        let mut links = Vec::new();
        for (track, target) in chain.iter().zip(&translated) {
            let prefix = format!("{}/{}", self.prefix, self.sequence);
            self.sequence += 1;
            sweep.extend(track_sweep(track, target, &prefix));
            links.extend(self.reconnect(track, target, &outside)?);
        }
        let mut skip = ignored.clone();
        skip.extend(ids.iter().cloned());
        self.displace(&sweep, &skip, depth + 1)?;
        translated.extend(links);
        let conflicts = geometry::route_blockers(&self.board, &translated, &ids, self.clearance);
        if !conflicts.is_empty() {
            return Err(conflicts);
        }
        upsert(&mut self.board, &translated);
        for item in translated {
            self.changes
                .insert(item["id"].as_str().expect("track id").into(), item);
        }
        Ok(())
    }
}
