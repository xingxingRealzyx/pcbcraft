//! Validated, bounded walkaround and topology-preserving track shove.
mod drag_shove;
pub(super) use drag_shove::{shove_drag, swept};

use super::{channels, geometry, on_layer as same_layer};
use crate::design::engineering::{self, channel::ChannelMap};
use pcb_ir::Point;
use pcb_route::{Router, Style, walkaround};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use uuid::Uuid;

pub(super) struct RouteSolution {
    pub(super) points: Vec<Point>,
    /// Upserts: the original segment ID remains the first replacement segment.
    pub(super) moved_objects: Vec<Value>,
}

fn error(code: &str, message: &str, id: Option<&str>) -> Value {
    json!({"code":code,"severity":"error","message":message,"object_id":id,"related_id":id})
}
fn objects(board: &Value) -> &[Value] {
    board["objects"].as_array().map_or(&[], Vec::as_slice)
}
fn point(o: &Value, x: &str, y: &str) -> Option<Point> {
    Some(Point::new(o[x].as_i64()?, o[y].as_i64()?))
}
// Imported zone islands are drawing primitives, not editable objects. Include
// their filled copper in route validation without ever publishing fake objects.
pub(super) fn checked_board(board: &Value) -> Value {
    // Geometry queries need the editable objects and board cuts. Rendering,
    // library and document metadata can be large on imported boards.
    // Exclude stale native fills *before* copying. A pour can hold tens
    // of thousands of triangles and it is refreshed on publication.
    let mut checked = json!({"layers":board["layers"],"rules":board["rules"],"edge_paths_nm":board["edge_paths_nm"]});
    checked["objects"] = Value::Array(
        objects(board)
            .iter()
            .filter(|o| {
                board["imported_kicad"] == true
                    || o["type"] != "zone"
                    || !o["filled_polygons"].is_array()
            })
            .cloned()
            .collect(),
    );
    let mut islands = Vec::new();
    for (index, shape) in board["drawing"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
    {
        if shape["role"] != "zone" || shape["fill"] != true {
            continue;
        }
        let Some(points) = shape["pts"].as_array().filter(|p| p.len() >= 3) else {
            continue;
        };
        islands.push(json!({"type":"zone","id":format!("__zone_island_{index}"),
            "x":points[0][0],"y":points[0][1],"points":points,
            "net":shape["net"].as_str().unwrap_or(""),"layer":shape["layer"],"locked":true}));
    }
    if let Some(xs) = checked["objects"].as_array_mut() {
        xs.extend(islands);
    }
    checked
}

pub(super) fn track_gap(rules: &Value, track: &Value, obstacle: &Value) -> i64 {
    engineering::pair_clearance(
        rules,
        track["net"].as_str().unwrap_or(""),
        "track",
        obstacle["net"].as_str().unwrap_or(""),
        obstacle["type"].as_str().unwrap_or(""),
        track["layer"].as_str().unwrap_or("Top Layer"),
    )
}

/// Attach the spacing required by the incoming net(s) to the private
/// obstacle snapshot, so both the detour search and shove see the matrix.
pub(in crate::design) fn set_obstacle_gaps(board: &mut Value, tracks: &[Value]) {
    let rules = board["rules"].clone();
    if rules.is_null() {
        return;
    }
    let mut seen = BTreeSet::new();
    let queries: Vec<_> = tracks
        .iter()
        .filter(|o| {
            seen.insert((
                o["net"].as_str().unwrap_or(""),
                o["layer"].as_str().unwrap_or("Top Layer"),
            ))
        })
        .collect();
    for o in board["objects"].as_array_mut().into_iter().flatten() {
        if !matches!(o["type"].as_str(), Some("track" | "pad" | "via" | "zone")) {
            continue;
        }
        let gap = queries
            .iter()
            .filter(|q| same_layer(o, q["layer"].as_str().unwrap_or("Top Layer")))
            .map(|q| track_gap(&rules, q, o))
            .max()
            .unwrap_or(0);
        if gap > 0 {
            o["routing_clearance"] = json!(gap);
        }
    }
}

pub(super) fn blockers(
    board: &Value,
    segments: &[Value],
    adopted: &HashSet<String>,
    clearance: i64,
) -> Vec<Value> {
    geometry::route_blockers(&checked_board(board), segments, adopted, clearance)
}

struct Route<'a> {
    start: Point,
    end: Point,
    net: &'a str,
    layer: &'a str,
    width: i64,
    clearance: i64,
    style: Style,
}
impl Route<'_> {
    fn segments(&self, points: &[Point]) -> Vec<Value> {
        points
            .windows(2)
            .enumerate()
            .map(|(i, w)| {
                json!({"type":"track","id":format!("__route_candidate_{i}"),"net":self.net,
                "layer":self.layer,"width":self.width,"x":w[0].x.raw(),"y":w[0].y.raw(),
                "x2":w[1].x.raw(),"y2":w[1].y.raw()})
            })
            .collect()
    }
    fn violations(&self, board: &Value, path: &[Point], adopted: &HashSet<String>) -> Vec<Value> {
        geometry::route_blockers(board, &self.segments(path), adopted, self.clearance)
    }
    fn walk(
        &self,
        board: &Value,
        adopted: &HashSet<String>,
        remaining: &mut usize,
    ) -> Option<Vec<Point>> {
        self.walk_in(board, adopted, remaining, &ChannelMap::new(board, self.net))
    }

    fn walk_in(
        &self,
        board: &Value,
        adopted: &HashSet<String>,
        remaining: &mut usize,
        map: &ChannelMap,
    ) -> Option<Vec<Point>> {
        let legal = geometry::route_check(board, adopted, self.clearance);
        let extra = |points: &[Point]| channels::penalty(map, self.layer, self.width, points);
        let mut direct = None;
        for path in Router::candidates(self.start, self.end, self.style) {
            if let Some(penalty) = extra(&path)
                && legal(&self.segments(&path))
            {
                if penalty == 0 {
                    return Some(path);
                }
                if direct.as_ref().is_none_or(|(best, _)| penalty < *best) {
                    direct = Some((penalty, path));
                }
            }
        }
        // A blocked terminal invalidates every possible detour. Test the
        // round end caps before expanding a graph from the other end.
        if [self.start, self.end]
            .into_iter()
            .any(|p| !legal(&self.segments(&[p, p])))
        {
            return None;
        }
        let boxes = obstacle_bounds(board, self, adopted, map);
        let detour = walkaround::search_with_penalty(
            self.start,
            self.end,
            self.style,
            &boxes,
            remaining,
            |p| {
                let penalty = extra(p)?;
                legal(&self.segments(p)).then_some(penalty)
            },
        );
        // A direct legal route must remain available even when the graph
        // exhausts its budget or the endpoints lie inside a soft band.
        direct
            .map(|(_, path)| path)
            .into_iter()
            .chain(detour)
            .min_by_key(|points| channels::length(points) + extra(points).unwrap_or_default())
    }
}

pub(in crate::design) fn expanded_bounds(o: &Value, margin: i128) -> Option<walkaround::Bounds> {
    let mut points = Vec::new();
    if o["type"] == "pad" && o["shape"] == "polygon" {
        points.extend(
            geometry::pad_polygon(o)?
                .into_iter()
                .map(|[x, y]| (i128::from(x), i128::from(y))),
        );
    }
    for key in ["pts", "points"] {
        for p in o[key].as_array().into_iter().flatten() {
            points.push((i128::from(p[0].as_i64()?), i128::from(p[1].as_i64()?)));
        }
    }
    for ring in o["contours"].as_array().into_iter().flatten() {
        for p in ring.as_array()? {
            points.push((i128::from(p[0].as_i64()?), i128::from(p[1].as_i64()?)));
        }
    }
    if let Some(bounds) = o["bounds_nm"].as_array().filter(|b| b.len() == 4) {
        points.push((
            i128::from(bounds[0].as_i64()?),
            i128::from(bounds[1].as_i64()?),
        ));
        points.push((
            i128::from(bounds[2].as_i64()?),
            i128::from(bounds[3].as_i64()?),
        ));
    }
    let mut radius = if o["type"] == "track" {
        (i128::from(o["width"].as_i64().unwrap_or(250_000)) + 1) / 2
    } else {
        0
    };
    if points.is_empty() {
        let x = i128::from(o["x"].as_i64()?);
        let y = i128::from(o["y"].as_i64()?);
        if o["type"] == "track" {
            points.extend([
                (x, y),
                (i128::from(o["x2"].as_i64()?), i128::from(o["y2"].as_i64()?)),
            ]);
        } else if o["type"] == "via" {
            radius = (i128::from(o["diameter"].as_i64().unwrap_or(600_000)) + 1) / 2;
            points.push((x, y));
        } else {
            let mut width = i128::from(o["w"].as_i64().unwrap_or(1_800_000));
            let mut height = i128::from(o["h"].as_i64().unwrap_or(650_000));
            let angle = o["rotation"].as_i64().unwrap_or(0).rem_euclid(180);
            if angle == 90 {
                std::mem::swap(&mut width, &mut height);
            } else if angle != 0 {
                let diameter = width + height;
                width = diameter;
                height = diameter;
            }
            points.extend([
                (x - (width + 1) / 2, y - (height + 1) / 2),
                (x + (width + 1) / 2, y + (height + 1) / 2),
            ]);
        }
    }
    let left = points.iter().map(|p| p.0).min()? - margin - radius;
    let right = points.iter().map(|p| p.0).max()? + margin + radius;
    let bottom = points.iter().map(|p| p.1).min()? - margin - radius;
    let top = points.iter().map(|p| p.1).max()? + margin + radius;
    Some(
        [left, bottom, right, top]
            .map(|v| v.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64),
    )
}
fn obstacle_bounds(
    board: &Value,
    route: &Route<'_>,
    adopted: &HashSet<String>,
    channels: &ChannelMap,
) -> Vec<walkaround::Bounds> {
    let mut bounds: Vec<_> = objects(board)
        .iter()
        .filter(|o| {
            matches!(
                o["type"].as_str(),
                Some("track" | "pad" | "via" | "keepout" | "zone")
            ) && same_layer(o, route.layer)
                && (o["type"] == "keepout" || o["net"].as_str().unwrap_or("") != route.net)
                && !o["id"].as_str().is_some_and(|id| adopted.contains(id))
        })
        .filter_map(|o| {
            let gap = route
                .clearance
                .max(o["routing_clearance"].as_i64().unwrap_or(0));
            expanded_bounds(o, i128::from(gap) + (i128::from(route.width) + 1) / 2 + 1)
        })
        .collect();
    // Offer the edges of the preference bands as well as physical copper.
    // The precise channel geometry still decides each diagonal edge.
    bounds.extend(channels.bounds(route.layer, route.width));
    // Remote obstacles do not need graph coordinates. They still participate in
    // every exact edge check, so this bounded subset can only reject a route.
    bounds.sort_by_key(|b| {
        let x = i128::from(route.start.x.raw()).min(i128::from(route.end.x.raw()));
        let xx = i128::from(route.start.x.raw()).max(i128::from(route.end.x.raw()));
        let y = i128::from(route.start.y.raw()).min(i128::from(route.end.y.raw()));
        let yy = i128::from(route.start.y.raw()).max(i128::from(route.end.y.raw()));
        (x - i128::from(b[2])).max(0)
            + (i128::from(b[0]) - xx).max(0)
            + (y - i128::from(b[3])).max(0)
            + (i128::from(b[1]) - yy).max(0)
    });
    bounds.truncate(48);
    bounds
}

pub(super) fn movable(o: &Value) -> bool {
    o["type"] == "track"
        && o["locked"] != true
        && o.get("mid_x").is_none()
        && point(o, "x", "y").is_some()
        && point(o, "x2", "y2").is_some()
        && o["pts"].as_array().is_none_or(|p| p.len() == 2)
}
fn upsert(board: &mut Value, changes: &[Value]) {
    let xs = board["objects"].as_array_mut().expect("board objects");
    for change in changes {
        if let Some(existing) = xs.iter_mut().find(|o| o["id"] == change["id"]) {
            *existing = change.clone();
        } else {
            xs.push(change.clone());
        }
    }
}
fn remove(board: &mut Value, ids: &HashSet<String>) {
    board["objects"]
        .as_array_mut()
        .expect("board objects")
        .retain(|o| !o["id"].as_str().is_some_and(|id| ids.contains(id)));
}
fn replacements(original: &Value, route: &Route<'_>, path: &[Point]) -> Vec<Value> {
    let id = original["id"].as_str().expect("track id");
    let mut segments = route.segments(path);
    for (index, segment) in segments.iter_mut().enumerate() {
        segment["id"] = if index == 0 {
            original["id"].clone()
        } else {
            let seed = format!(
                "shove/{id}/{index}/{}/{}/{}/{}",
                segment["x"], segment["y"], segment["x2"], segment["y2"]
            );
            json!(Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.as_bytes()).to_string())
        };
        if index == 0 {
            let primitive = segment.as_object().expect("track");
            let mut retained = original.clone();
            let fields = retained.as_object_mut().expect("original track");
            for derived in ["pts", "bounds_nm", "mid_x", "mid_y"] {
                fields.remove(derived);
            }
            fields.extend(primitive.clone());
            *segment = retained;
        }
    }
    segments
}

// Every prior same-net contact must remain attached at an unchanged endpoint.
// An interior T junction, pad, via or zone contact makes this segment fixed.
pub(super) fn anchors(board: &Value, original: &Value) -> Option<[bool; 2]> {
    let mut pinned = [false; 2];
    let mut contacts = json!({"objects": objects(board)
        .iter()
        .filter(|o| o["id"] != original["id"]
            && o["net"].as_str().unwrap_or("") == original["net"].as_str().unwrap_or("")
            && matches!(o["type"].as_str(), Some("pad" | "via" | "track" | "zone"))
            && same_layer(o, original["layer"].as_str().unwrap_or("Top Layer")))
        .collect::<Vec<_>>()});
    let mut probe = original.clone();
    // Expansion for different-net routing must not create false physical
    // same-net junctions when testing whether a segment is anchored.
    probe.as_object_mut()?.remove("routing_clearance");
    for contact in contacts["objects"].as_array_mut()? {
        contact.as_object_mut()?.remove("routing_clearance");
    }
    let mut probe_net = "__shove_contact_probe".to_owned();
    while objects(board).iter().any(|o| o["net"] == probe_net) {
        probe_net.push('_');
    }
    probe["net"] = json!(probe_net);
    let empty = HashSet::new();
    let endpoints = [("x", "y"), ("x2", "y2")].map(|(x, y)| {
        let mut endpoint = probe.clone();
        endpoint["x"] = original[x].clone();
        endpoint["y"] = original[y].clone();
        endpoint["x2"] = original[x].clone();
        endpoint["y2"] = original[y].clone();
        endpoint.as_object_mut().expect("track").remove("pts");
        endpoint
    });
    let contacts = geometry::route_blockers(&contacts, std::slice::from_ref(&probe), &empty, 0);
    let touches = |board: &Value, segment: &Value| {
        !geometry::route_blockers(board, std::slice::from_ref(segment), &empty, 0).is_empty()
    };
    let mut pin = |neighbor: &Value| {
        let ends = endpoints.each_ref().map(|e| touches(neighbor, e));
        pinned[0] |= ends[0];
        pinned[1] |= ends[1];
        ends.contains(&true)
    };
    for contact in contacts {
        let Some(other) = objects(board)
            .iter()
            .find(|o| o["id"] == contact["object_id"])
        else {
            continue;
        };
        // A custom pad may consist of separate islands. Require an anchor on
        // each island that touched the original, including interior branches.
        let mut neighbor = json!({"objects":[other]});
        neighbor["objects"][0]
            .as_object_mut()?
            .remove("routing_clearance");
        if let Some(rings) = other["contours"].as_array().filter(|r| r.len() > 1) {
            for ring in rings {
                neighbor["objects"][0]["contours"] = json!([ring]);
                if touches(&neighbor, &probe) && !pin(&neighbor) {
                    return None;
                }
            }
        } else if !pin(&neighbor) {
            return None;
        }
    }
    Some(pinned)
}

fn relocate(
    board: &mut Value,
    id: &str,
    changes: &mut BTreeMap<String, Value>,
    clearance: i64,
    style: Style,
    depth: usize,
    remaining: &mut usize,
) -> Result<(), Vec<Value>> {
    if depth > 4 || changes.len() > 32 {
        return Err(vec![error("SHOVE_LIMIT", "推挤超过搜索预算", Some(id))]);
    }
    let Some(original) = objects(board).iter().find(|o| o["id"] == id).cloned() else {
        return Ok(());
    };
    if !movable(&original) || anchors(board, &original).is_none() {
        return Err(vec![error(
            "SHOVE_FIXED",
            "锁定图元、圆弧及内部连接支点不能推挤",
            Some(id),
        )]);
    }
    let net = original["net"].as_str().unwrap_or("");
    let layer = original["layer"].as_str().unwrap_or("Top Layer");
    let route = Route {
        start: point(&original, "x", "y").expect("checked"),
        end: point(&original, "x2", "y2").expect("checked"),
        net,
        layer,
        width: original["width"].as_i64().unwrap_or(250_000),
        clearance,
        style,
    };
    let mut candidate_board = board.clone();
    remove(&mut candidate_board, &HashSet::from([id.to_owned()]));
    let empty = HashSet::new();
    let path = if let Some(path) = route.walk(&candidate_board, &empty, remaining) {
        path
    } else {
        // Try a candidate that ignores movable secondary tracks, then move those
        // tracks around a fixed reservation. Reservations prevent recursion cycles.
        let mut relaxed = candidate_board.clone();
        relaxed["objects"]
            .as_array_mut()
            .expect("board")
            .retain(|o| !movable(o));
        let path = route.walk(&relaxed, &empty, remaining).ok_or_else(|| {
            vec![error(
                "SHOVE_BLOCKED",
                "固定障碍间没有可用的推挤路径",
                Some(id),
            )]
        })?;
        let obstacles = route.violations(&candidate_board, &path, &empty);
        let reserved = replacements(&original, &route, &path);
        let reservation_ids: HashSet<_> = reserved
            .iter()
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        let locked: Vec<_> = reserved
            .iter()
            .map(|o| {
                let mut o = o.clone();
                o["locked"] = json!(true);
                o
            })
            .collect();
        upsert(&mut candidate_board, &locked);
        for obstacle in obstacles {
            let other = obstacle["object_id"]
                .as_str()
                .ok_or_else(|| vec![obstacle.clone()])?;
            relocate(
                &mut candidate_board,
                other,
                changes,
                clearance,
                style,
                depth + 1,
                remaining,
            )?;
        }
        remove(&mut candidate_board, &reservation_ids);
        if !route.violations(&candidate_board, &path, &empty).is_empty() {
            return Err(vec![error(
                "SHOVE_BLOCKED",
                "推挤后的路径仍不满足间距",
                Some(id),
            )]);
        }
        path
    };
    // A visibility-graph detour can still have square corners. Check the
    // bevels against the final reservations, including secondary shoves.
    let path = if style == Style::FortyFive && path.len() >= 3 {
        let clear = geometry::route_check(&candidate_board, &empty, clearance);
        super::simplify::chamfer(&path, &|p| clear(&route.segments(p)), route.width)
    } else {
        path
    };
    let replacement = replacements(&original, &route, &path);
    if changes.len() + replacement.len() > 32 {
        return Err(vec![error("SHOVE_LIMIT", "推挤超过搜索预算", Some(id))]);
    }
    upsert(&mut candidate_board, &replacement);
    for segment in replacement {
        changes.insert(segment["id"].as_str().expect("id").into(), segment);
    }
    *board = candidate_board;
    Ok(())
}

fn try_shove(
    route: &Route<'_>,
    board: &Value,
    candidates: &[Vec<Point>],
    adopted: &HashSet<String>,
    remaining: &mut usize,
    reasons: &mut Vec<Value>,
) -> Option<RouteSolution> {
    for path in candidates {
        let conflicts = route.violations(board, path, adopted);
        let mut moved_board = board.clone();
        let mut reserved = route.segments(path);
        for segment in &mut reserved {
            segment["locked"] = json!(true);
        }
        upsert(&mut moved_board, &reserved);
        let mut changes = BTreeMap::new();
        let mut failed = false;
        for conflict in conflicts {
            let Some(id) = conflict["object_id"].as_str() else {
                failed = true;
                break;
            };
            if let Err(errors) = relocate(
                &mut moved_board,
                id,
                &mut changes,
                route.clearance,
                route.style,
                0,
                remaining,
            ) {
                reasons.extend(errors);
                failed = true;
                break;
            }
        }
        if !failed && route.violations(&moved_board, path, adopted).is_empty() {
            let upserts: Vec<_> = changes.into_values().collect();
            if geometry::route_blockers(&moved_board, &upserts, &HashSet::new(), route.clearance)
                .is_empty()
            {
                return Some(RouteSolution {
                    points: path.clone(),
                    moved_objects: upserts,
                });
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn preferred_walk(
    board: &Value,
    start: Point,
    end: Point,
    net: &str,
    layer: &str,
    width: i64,
    clearance: i64,
    extra: i64,
    style: Style,
    adopted: &HashSet<String>,
) -> Option<RouteSolution> {
    let mut board = checked_board(board);
    let rules = board["rules"].clone();
    let track = json!({"type":"track","net":net,"layer":layer});
    for obstacle in board["objects"].as_array_mut().into_iter().flatten() {
        if matches!(
            obstacle["type"].as_str(),
            Some("track" | "pad" | "via" | "zone")
        ) && same_layer(obstacle, layer)
        {
            // Keep pair-specific rules in addition to the selected net's rule.
            // This is an internal snapshot and is never published as artwork.
            let gap = clearance.max(track_gap(&rules, &track, obstacle));
            let existing = obstacle["routing_clearance"].as_i64().unwrap_or(0);
            obstacle["routing_clearance"] = json!(existing.max(gap.saturating_add(extra)));
        }
    }
    let route = Route {
        start,
        end,
        net,
        layer,
        width,
        clearance,
        style,
    };
    let mut remaining = usize::MAX;
    let points = route.walk(&board, adopted, &mut remaining)?;
    Some(RouteSolution {
        points,
        moved_objects: Vec::new(),
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn solve(
    board: &Value,
    start: Point,
    end: Point,
    net: &str,
    layer: &str,
    width: i64,
    clearance: i64,
    style: Style,
    mode: &str,
    adopted: &HashSet<String>,
) -> Result<RouteSolution, Vec<Value>> {
    let mut board = checked_board(board);
    set_obstacle_gaps(&mut board, &[json!({"net":net,"layer":layer})]);
    let route = Route {
        start,
        end,
        net,
        layer,
        width,
        clearance,
        style,
    };
    let channels = ChannelMap::new(&board, net);
    let mut candidates = Router::candidates(start, end, style);
    let mut reasons = Vec::new();
    let extra = |path: &[Point]| channels::penalty(&channels, layer, width, path);
    if !channels.is_empty() {
        candidates.retain(|p| extra(p).is_some());
        candidates.sort_by_cached_key(|p| extra(p));
        if candidates.is_empty() {
            reasons.push(channels::issue(net, layer));
        }
    }
    let mut remaining = usize::MAX;
    for path in &candidates {
        let diagnostics = route.violations(&board, path, adopted);
        if diagnostics.is_empty() {
            let points = if mode != "direct" && extra(path) != Some(0) {
                route
                    .walk_in(&board, adopted, &mut remaining, &channels)
                    .unwrap_or_else(|| path.clone())
            } else {
                path.clone()
            };
            return Ok(RouteSolution {
                points,
                moved_objects: vec![],
            });
        }
        reasons.extend(diagnostics);
    }
    if mode == "walkaround" {
        if let Some(points) = route.walk_in(&board, adopted, &mut remaining, &channels) {
            return Ok(RouteSolution {
                points,
                moved_objects: vec![],
            });
        }
        reasons.push(error(
            "ROUTE_BLOCKED",
            "搜索范围内没有满足规则的绕障路径",
            None,
        ));
    } else if mode == "shove" {
        if let Some(solution) = try_shove(
            &route,
            &board,
            &candidates,
            adopted,
            &mut remaining,
            &mut reasons,
        ) {
            return Ok(solution);
        }
        // Fixed copper and anchored branches cannot be pushed. If none of the
        // direct candidates can be shoved safely, route around the original
        // obstacles instead of rejecting an otherwise legal path. Failed shove
        // attempts only touched private copies, so no partial changes escape.
        if let Some(points) = route.walk_in(&board, adopted, &mut remaining, &channels) {
            return Ok(RouteSolution {
                points,
                moved_objects: vec![],
            });
        }
        reasons.push(error(
            "SHOVE_BLOCKED",
            "不能在保留连接的前提下推挤此路径",
            None,
        ));
    }
    if reasons.is_empty() {
        reasons.push(error("ROUTE_BLOCKED", "起终点之间没有可用路径", None));
    }
    if let Some(problem) = reasons
        .first_mut()
        .filter(|v| v["code"] == "COPPER_CLEARANCE")
        && let Some(path) = candidates.first()
    {
        geometry::measure_clearance(&board, &route.segments(path), clearance, problem);
    }
    Err(reasons)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(id: &str, net: &str, start: [i64; 2], end: [i64; 2]) -> Value {
        json!({"id":id,"type":"track","net":net,"layer":"Top Layer","width":200_000,
            "x":start[0],"y":start[1],"x2":end[0],"y2":end[1]})
    }
    fn solve_board(board: &Value, mode: &str) -> Result<RouteSolution, Vec<Value>> {
        solve(
            board,
            Point::new(0, 0),
            Point::new(10_000_000, 0),
            "A",
            "Top Layer",
            200_000,
            200_000,
            Style::Orthogonal,
            mode,
            &HashSet::new(),
        )
    }
    fn route_segments(solution: &RouteSolution) -> Vec<Value> {
        Route {
            start: solution.points[0],
            end: *solution.points.last().unwrap(),
            net: "A",
            layer: "Top Layer",
            width: 200_000,
            clearance: 200_000,
            style: Style::Orthogonal,
        }
        .segments(&solution.points)
    }
    #[test]
    fn walkaround_avoids_copper_and_multiple_elbows_without_mutating_the_board() {
        let board = json!({"objects":[{"id":"pad","type":"pad","x":5_000_000,"y":0,
            "w":2_000_000,"h":4_000_000,"net":"B","layer":"Top Layer"}]});
        let before = board.clone();
        assert!(solve_board(&board, "direct").is_err());
        for style in [Style::Orthogonal, Style::FortyFive] {
            let solution = solve(
                &board,
                Point::new(0, 0),
                Point::new(10_000_000, 0),
                "A",
                "Top Layer",
                200_000,
                200_000,
                style,
                "walkaround",
                &HashSet::new(),
            )
            .unwrap();
            assert!(solution.points.len() >= 4);
            assert!(solution.moved_objects.is_empty());
            assert!(
                blockers(&board, &route_segments(&solution), &HashSet::new(), 200_000).is_empty()
            );
        }
        assert_eq!(board, before);
    }
    #[test]
    fn shove_walks_around_a_fixed_pad_without_moving_it() {
        let board = json!({"objects":[{"id":"pad","type":"pad","x":5_000_000,"y":0,
            "w":2_000_000,"h":4_000_000,"net":"B","layer":"Top Layer"}]});
        let before = board.clone();
        let solution = solve_board(&board, "shove").unwrap();
        assert!(solution.points.len() >= 4);
        assert!(solution.moved_objects.is_empty());
        assert!(blockers(&board, &route_segments(&solution), &HashSet::new(), 200_000).is_empty());
        assert_eq!(board, before);
    }
    #[test]
    fn a_wall_at_the_board_edges_has_no_legal_escape() {
        let board = json!({"objects":[
            {"id":"outline","type":"outline","x":5_000_000,"y":0,"w":14_000_000,"h":6_000_000},
            {"id":"wall","type":"keepout","x":5_000_000,"y":0,"w":1_000_000,"h":8_000_000,"layer":"Top Layer"}
        ]});
        let before = board.clone();
        assert!(solve_board(&board, "walkaround").is_err());
        assert!(solve_board(&board, "shove").is_err());
        assert_eq!(board, before);
    }
    #[test]
    fn shove_replaces_a_track_by_a_connected_detour_and_keeps_both_terminals() {
        let source = track(
            "obstacle",
            "B",
            [5_000_000, -3_000_000],
            [5_000_000, 3_000_000],
        );
        let board = json!({"objects":[source]});
        let solution = solve_board(&board, "shove").unwrap();
        assert_eq!(
            solution.points,
            vec![Point::new(0, 0), Point::new(10_000_000, 0)]
        );
        assert!(solution.moved_objects.len() >= 3);
        let mut after = board.clone();
        upsert(&mut after, &solution.moved_objects);
        upsert(&mut after, &route_segments(&solution));
        assert!(blockers(&after, &solution.moved_objects, &HashSet::new(), 200_000).is_empty());
        assert!(blockers(&after, &route_segments(&solution), &HashSet::new(), 200_000).is_empty());
        assert!(solution.moved_objects.iter().any(|o| o["id"] == "obstacle"));
        let endpoints: Vec<_> = solution
            .moved_objects
            .iter()
            .flat_map(|o| [point(o, "x", "y").unwrap(), point(o, "x2", "y2").unwrap()])
            .collect();
        for anchor in [
            Point::new(5_000_000, -3_000_000),
            Point::new(5_000_000, 3_000_000),
        ] {
            assert_eq!(endpoints.iter().filter(|&&p| p == anchor).count(), 1);
        }
        for endpoint in &endpoints {
            if endpoint.x.raw() != 5_000_000 || endpoint.y.raw().abs() != 3_000_000 {
                assert_eq!(
                    endpoints.iter().filter(|p| p == &endpoint).count(),
                    2,
                    "every bend must stay connected"
                );
            }
        }
        assert_eq!(board["objects"][0]["x"], 5_000_000);
    }
    #[test]
    fn shove_preserves_locked_tracks_and_interior_branch_connections() {
        let mut source = track(
            "fixed",
            "B",
            [5_000_000, -3_000_000],
            [5_000_000, 3_000_000],
        );
        source["locked"] = json!(true);
        let locked = json!({"objects":[source]});
        let solution = solve_board(&locked, "shove").unwrap();
        assert!(solution.moved_objects.is_empty());
        assert!(
            blockers(
                &locked,
                &route_segments(&solution),
                &HashSet::new(),
                200_000
            )
            .is_empty()
        );
        let branched = json!({"objects":[
            track("stem","B",[5_000_000,-3_000_000],[5_000_000,3_000_000]),
            track("branch","B",[5_000_000,1_000_000],[7_000_000,1_000_000])
        ]});
        let before = branched.clone();
        let solution = solve_board(&branched, "shove").unwrap();
        assert!(solution.moved_objects.is_empty());
        assert!(
            blockers(
                &branched,
                &route_segments(&solution),
                &HashSet::new(),
                200_000
            )
            .is_empty()
        );
        assert_eq!(branched, before);
    }
    #[test]
    fn custom_pad_with_multiple_contours_can_pin_one_end() {
        let stem = track("stem", "B", [0, 0], [5_000_000, 0]);
        let board = json!({"objects":[{"id":"custom","type":"pad","net":"B","layer":"Top Layer",
        "x":0,"y":0,"w":400_000,"h":400_000,"contours":[
            [[-200_000,-200_000],[200_000,-200_000],[200_000,200_000],[-200_000,200_000]],
            [[-200_000,800_000],[200_000,800_000],[200_000,1_200_000],[-200_000,1_200_000]]
        ]}]});
        assert_eq!(anchors(&board, &stem), Some([true, false]));
    }

    #[test]
    fn shove_never_detaches_an_interior_island_of_a_custom_pad() {
        use crate::design::DesignSession;
        let ring = |y: i64| {
            json!([
                [4_800_000, y - 200_000],
                [5_200_000, y - 200_000],
                [5_200_000, y + 200_000],
                [4_800_000, y + 200_000]
            ])
        };
        let mut session = DesignSession::default();
        session
            .request("document.new", json!({"kind":"pcb"}))
            .unwrap();
        session
            .request(
                "object.add_many",
                json!({"objects":[
                    track("stem","B",[5_000_000,-3_000_000],[5_000_000,3_000_000]),
                    {"id":"custom","type":"pad","net":"B","layer":"Top Layer",
                     "x":5_000_000,"y":-3_000_000,"w":400_000,"h":400_000,
                     "contours":[ring(-3_000_000),ring(1_000_000)]}
                ]}),
            )
            .unwrap();
        let before = session.request("document.get", json!({})).unwrap();
        let connectivity = session.request("board.connectivity", json!({})).unwrap();
        assert_eq!(
            connectivity["nets"][0]["component_count"], 1,
            "{connectivity}"
        );
        let outcome = session
            .request(
                "board.route",
                json!({"start":{"x":0,"y":0},
            "end":{"x":10_000_000,"y":0},"net":"A","layer":"Top Layer",
            "mode":"shove","style":"orthogonal","width":200_000,"clearance":200_000}),
            )
            .unwrap();
        assert_eq!(outcome["routed"], true, "{outcome}");
        assert_eq!(outcome["committed"], true);
        assert!(outcome["moved_objects"].as_array().unwrap().is_empty());
        let after = session.request("document.get", json!({})).unwrap();
        let old_objects = before["data"]["objects"].as_array().unwrap();
        let new_objects = after["data"]["objects"].as_array().unwrap();
        for object in old_objects {
            assert!(new_objects.contains(object));
        }
        let after_connectivity = session.request("board.connectivity", json!({})).unwrap();
        let b_net = after_connectivity["nets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|net| net["name"] == "B")
            .unwrap();
        assert_eq!(b_net["component_count"], 1, "{after_connectivity}");
    }

    #[test]
    fn imported_filled_zones_block_every_route_mode() {
        let board = json!({"objects":[],"drawing":[{"role":"zone","type":"polygon","fill":true,
            "layer":"Top Layer","net":"GND","pts":[[4_000_000,-1_000_000],[6_000_000,-1_000_000],[6_000_000,1_000_000],[4_000_000,1_000_000]]}]});
        assert!(solve_board(&board, "direct").is_err());
        let solution = solve_board(&board, "shove").unwrap();
        assert!(solution.moved_objects.is_empty());
        let solution = solve_board(&board, "walkaround").unwrap();
        assert!(blockers(&board, &route_segments(&solution), &HashSet::new(), 200_000).is_empty());
    }
    #[test]
    fn nearby_routes_still_work_with_many_remote_obstacles() {
        let mut items = vec![json!({"id":"near","type":"pad","x":5_000_000,"y":0,
            "w":2_000_000,"h":4_000_000,"net":"B","layer":"Top Layer"})];
        for index in 0..300 {
            items.push(
                json!({"id":format!("far-{index}"),"type":"pad","x":100_000_000 + index * 2_000_000,
                "y":100_000_000,"w":500_000,"h":500_000,"net":"GND","layer":"Top Layer"}),
            );
        }
        let board = json!({"objects":items});
        let solution = solve_board(&board, "walkaround").unwrap();
        assert!(blockers(&board, &route_segments(&solution), &HashSet::new(), 200_000).is_empty());
    }

    #[test]
    fn kicad_shove_preserves_pad_connections_and_survives_save_undo_and_reopen() {
        use crate::design::DesignSession;
        use std::fs;
        let source = r#"(kicad_pcb (version 20241229) (generator pcbnew)
            (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
            (net 0 "") (net 1 "A") (net 2 "B")
            (footprint "U1" (layer "F.Cu") (at 0 0) (uuid 30000000-0000-4000-8000-000000000001)
              (pad "1" smd rect (at 0 0) (size .6 .6) (layers "F.Cu") (net 1 "A") (uuid 30000000-0000-4000-8000-000000000002)))
            (footprint "U2" (layer "F.Cu") (at 10 0) (uuid 30000000-0000-4000-8000-000000000003)
              (pad "1" smd rect (at 0 0) (size .6 .6) (layers "F.Cu") (net 1 "A") (uuid 30000000-0000-4000-8000-000000000004)))
            (footprint "U3" (layer "F.Cu") (at 5 -3) (uuid 30000000-0000-4000-8000-000000000005)
              (pad "1" smd rect (at 0 0) (size .6 .6) (layers "F.Cu") (net 2 "B") (uuid 30000000-0000-4000-8000-000000000006)))
            (footprint "U4" (layer "F.Cu") (at 5 3) (uuid 30000000-0000-4000-8000-000000000007)
              (pad "1" smd rect (at 0 0) (size .6 .6) (layers "F.Cu") (net 2 "B") (uuid 30000000-0000-4000-8000-000000000008)))
            (segment (start 5 -3) (end 5 3) (width .2) (layer "F.Cu") (net 2) (uuid 30000000-0000-4000-8000-000000000009))
            (gr_rect (start -2 -4) (end 12 4) (stroke (width .05) (type solid)) (fill none) (layer "Edge.Cuts"))
            (unknown_future_field "preserve")
        )"#;
        let directory = tempfile::tempdir().unwrap();
        let original = directory.path().join("Original.kicad_pcb");
        let saved = directory.path().join("Shoved.kicad_pcb");
        fs::write(&original, source).unwrap();
        let mut session = DesignSession::default();
        session
            .request("document.open", json!({"path":original}))
            .unwrap();
        let before = session.request("document.get", json!({})).unwrap();
        let mut params = json!({"start":"30000000-0000-4000-8000-000000000002",
            "end":"30000000-0000-4000-8000-000000000004","layer":"F.Cu",
            "width":200_000,"clearance":200_000,"mode":"shove","preview":true});
        let preview = session.request("board.route", params.clone()).unwrap();
        assert_eq!(preview["routed"], true, "{preview}");
        assert!(preview["moved_objects"].as_array().unwrap().len() >= 3);
        assert_eq!(session.request("document.get", json!({})).unwrap(), before);
        params["preview"] = json!(false);
        let committed = session.request("board.route", params).unwrap();
        assert_eq!(committed["committed"], true, "{committed}");
        let after = session.request("document.get", json!({})).unwrap();
        assert_eq!(
            session.request("document.validate", json!({})).unwrap()["valid"],
            true
        );
        let connectivity = session.request("board.connectivity", json!({})).unwrap();
        assert_eq!(connectivity["unconnected_count"], 0, "{connectivity}");
        session.request("document.undo", json!({})).unwrap();
        assert_eq!(
            session.request("document.get", json!({})).unwrap()["data"],
            before["data"]
        );
        session.request("document.redo", json!({})).unwrap();
        assert_eq!(
            session.request("document.get", json!({})).unwrap()["data"],
            after["data"]
        );
        session
            .request("document.save_as", json!({"path":saved}))
            .unwrap();
        assert!(
            fs::read_to_string(&saved)
                .unwrap()
                .contains("(unknown_future_field \"preserve\")")
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), source);
        let mut reopened = DesignSession::default();
        reopened
            .request("document.open", json!({"path":saved}))
            .unwrap();
        assert_eq!(
            reopened.request("document.get", json!({})).unwrap()["data"]["objects"],
            after["data"]["objects"]
        );
        assert_eq!(
            reopened.request("board.connectivity", json!({})).unwrap()["unconnected_count"],
            0
        );
        assert_installed_kicad_drc(source, &fs::read_to_string(&saved).unwrap());
    }
    fn assert_installed_kicad_drc(original: &str, routed: &str) {
        use crate::design::DesignSession;
        use std::{fs, process::Command};
        if !Command::new(crate::design::board::program())
            .arg("version")
            .output()
            .is_ok_and(|r| r.status.success())
        {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let run = |name: &str, text: &str| {
            let path = dir.path().join(format!("{name}.kicad_pcb"));
            // Unknown fields exercise our lossless editor above. KiCad itself
            // deliberately rejects them, so the oracle receives its own copy.
            let text = text.replace("(unknown_future_field \"preserve\")", "");
            fs::write(&path, text).unwrap();
            fs::write(path.with_extension("kicad_pro"), "{}").unwrap();
            fs::write(
                path.with_extension("kicad_dru"),
                "(version 1)\n(rule \"Routing clearance\" (constraint clearance (min 0.2mm)))\n",
            )
            .unwrap();
            let mut session = DesignSession::default();
            session
                .request("document.open", json!({"path":path}))
                .unwrap();
            session.request("board.drc", json!({})).unwrap()
        };
        let before = run("Before", original);
        let after = run("After", routed);
        let remaining =
            |report: &Value| report["raw"]["unconnected_items"].as_array().unwrap().len();
        assert_eq!(
            remaining(&before),
            1,
            "Only net A is initially unconnected: {before}"
        );
        assert_eq!(
            remaining(&after),
            0,
            "Both A and B must stay connected in KiCad: {after}"
        );
        for report in [&before, &after] {
            let electrical: Vec<_> = report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|d| {
                    let code = d["code"].as_str().unwrap_or("");
                    code.contains("clearance")
                        || code.contains("short")
                        || code.contains("crossing")
                })
                .collect();
            assert!(
                electrical.is_empty(),
                "KiCad found copper violations: {electrical:?}"
            );
        }
    }
}
