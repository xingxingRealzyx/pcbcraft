//! Resolve copper displaced by dragging an existing segment. Reserve the swept
//! copper as well as the destination so a fast mouse movement cannot jump a line.
mod chain;

use super::{Route, anchors, error, movable, objects, point, relocate, replacements, upsert};
use crate::design::geometry;
use pcb_route::Style;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};

type Issues = Vec<Value>;
type Xy = [i64; 2];

fn endpoints(track: &Value) -> Option<[Xy; 2]> {
    Some([
        [track["x"].as_i64()?, track["y"].as_i64()?],
        [track["x2"].as_i64()?, track["y2"].as_i64()?],
    ])
}

// Beveled leads can shorten the final straight, but the pointer still
// sweeps the full original segment past fixed copper. Include both the
// requested translation and the finished geometry in this reservation.
fn drag_envelope(old: &Value, new: &Value, delta: Xy) -> Option<Value> {
    let [a, b] = endpoints(old)?;
    let [c, d] = endpoints(new)?;
    let axis = usize::from(a[0] == b[0]);
    let normal = 1 - axis;
    if delta[axis] != 0
        || delta[normal] == 0
        || a[normal] != b[normal]
        || c[normal] != d[normal]
        || (a[axis] == c[axis] && b[axis] == d[axis])
    {
        return None;
    }
    let mut envelope = new.clone();
    let (start, end) = if axis == 0 { ("x", "x2") } else { ("y", "y2") };
    if a[axis] < b[axis] {
        envelope[start] = a[axis].min(c[axis]).into();
        envelope[end] = b[axis].max(d[axis]).into();
    } else {
        envelope[start] = a[axis].max(c[axis]).into();
        envelope[end] = b[axis].min(d[axis]).into();
    }
    Some(envelope)
}

// A translating straight segment sweeps a parallelogram; an endpoint drag
// sweeps a triangle. The polygon is the interior, its stroked edges include the
// track radius. This also works for collinear and zero-area sweeps.
pub(in crate::design::routing) fn swept(track: &Value, after: &Value, prefix: &str) -> Vec<Value> {
    let (Some([a, b]), Some([c, d])) = (endpoints(track), endpoints(after)) else {
        return Vec::new();
    };
    let mut corners = vec![a, b, d, c];
    corners.dedup();
    if corners.first() == corners.last() {
        corners.pop();
    }
    let mut pieces = Vec::new();
    if corners.len() >= 3 {
        pieces.push(
            json!({"type":"zone","id":format!("{prefix}/face"),"locked":true,
            "net":track["net"],"layer":track["layer"],"x":a[0],"y":a[1],"points":corners}),
        );
    }
    for (index, (start, end)) in corners
        .iter()
        .zip(corners.iter().cycle().skip(1))
        .enumerate()
    {
        pieces.push(json!({"type":"track","id":format!("{prefix}/{index}"),"locked":true,
            "net":track["net"],"layer":track["layer"],"width":track["width"].as_i64().unwrap_or(250_000),
            "x":start[0],"y":start[1],"x2":end[0],"y2":end[1]}));
    }
    pieces
}

fn fixed_obstacle(item: &Value, reservation_prefix: &str) -> Option<Value> {
    let kind = match item["type"].as_str()? {
        "via" => "过孔",
        "pad" => "焊盘",
        "zone" => "覆铜",
        "keepout" => "禁布区",
        "track" if item["locked"] == true => "锁定走线",
        "track" if movable(item) || chain::is_arc(item) => return None,
        "track" => "固定走线",
        "outline" => "板边",
        _ => return None,
    };
    let net = item["net"]
        .as_str()
        .filter(|net| !net.starts_with(reservation_prefix))
        .unwrap_or("");
    let label = format!("{net} {kind}");
    Some(error(
        "SHOVE_FIXED",
        &format!("{}限制了走线移动", label.trim()),
        item["id"].as_str(),
    ))
}

fn free_end_blocked(
    original: &Value,
    pin_start: bool,
    reservations: &[Value],
    clearance: i64,
) -> bool {
    let mut endpoint = original.clone();
    let [x, y] = if pin_start { ["x2", "y2"] } else { ["x", "y"] };
    for key in ["x", "x2"] {
        endpoint[key] = original[x].clone();
    }
    for key in ["y", "y2"] {
        endpoint[key] = original[y].clone();
    }
    endpoint.as_object_mut().expect("track").remove("pts");
    let occupied = json!({"objects":reservations});
    !geometry::route_blockers(&occupied, &[endpoint], &HashSet::new(), clearance).is_empty()
}

fn shift(original: &Value, delta: Xy, steps: u64) -> Option<Value> {
    let length = delta[0].unsigned_abs().max(delta[1].unsigned_abs());
    if length == 0 {
        return None;
    }
    let [dx, dy] = delta.map(|n| i128::from(n) * i128::from(steps) / i128::from(length));
    let mut target = original.clone();
    let fields = target.as_object_mut()?;
    fields.remove("bounds_nm");
    let translated =
        |field: &Value, offset: i128| i64::try_from(i128::from(field.as_i64()?) + offset).ok();
    for (key, offset) in [("x", dx), ("x2", dx), ("y", dy), ("y2", dy)] {
        fields.insert(key.to_owned(), json!(translated(&original[key], offset)?));
    }
    if chain::is_arc(original) {
        fields.insert("mid_x".into(), json!(translated(&original["mid_x"], dx)?));
        fields.insert("mid_y".into(), json!(translated(&original["mid_y"], dy)?));
        for point in fields.get_mut("pts")?.as_array_mut()? {
            point[0] = json!(translated(&point[0], dx)?);
            point[1] = json!(translated(&point[1], dy)?);
        }
    } else {
        fields.remove("pts");
    }
    Some(target)
}

fn minimum_shift(
    originals: &[Value],
    reservations: &[Value],
    delta: Xy,
    clearance: i64,
) -> Option<Vec<Value>> {
    let occupied = json!({"objects":reservations});
    let ignored = HashSet::new();
    let legal = geometry::route_check(&occupied, &ignored, clearance);
    let fits = |steps| {
        let targets = originals
            .iter()
            .map(|track| shift(track, delta, steps))
            .collect::<Option<Vec<_>>>()?;
        legal(&targets).then_some(targets)
    };
    let mut low = 0_u64;
    let mut high = 1_u64;
    while fits(high).is_none() {
        low = high;
        high = high.checked_mul(2)?;
    }
    while high - low > 1 {
        let mid = low + (high - low) / 2;
        if fits(mid).is_some() {
            high = mid;
        } else {
            low = mid;
        }
    }
    fits(high)
}

struct DragShove<'a> {
    remaining: &'a mut usize,
    board: Value,
    changes: BTreeMap<String, Value>,
    delta: Xy,
    style: Style,
    clearance: i64,
    prefix: String,
    sequence: usize,
    unnamed_board: Value,
}

impl DragShove<'_> {
    fn clear_position(
        &self,
        original: &Value,
        id: &str,
        ignored: &HashSet<String>,
    ) -> Result<Value, Issues> {
        let all_reserved: Vec<_> = objects(&self.board)
            .iter()
            .filter(|o| ignored.contains(o["id"].as_str().unwrap_or("")) && o["id"] != id)
            .cloned()
            .collect();
        minimum_shift(
            std::slice::from_ref(original),
            &all_reserved,
            self.delta,
            self.clearance,
        )
        .and_then(|mut tracks| tracks.pop())
        .ok_or_else(|| vec![error("SHOVE_BLOCKED", "没有足够空间移动相邻走线", Some(id))])
    }

    // A fixed-endpoint detour cannot work when its free end lies inside the
    // sweep. Find a clear destination for that end, then reconnect the same
    // anchor to it using the existing exact-clearance router.
    fn shift_free_end(
        &mut self,
        original: &Value,
        id: &str,
        ignored: &HashSet<String>,
        pin_start: bool,
    ) -> Result<(), Issues> {
        let target = self.clear_position(original, id, ignored)?;
        let (start, end) = if pin_start {
            (point(original, "x", "y"), point(&target, "x2", "y2"))
        } else {
            (point(&target, "x", "y"), point(original, "x2", "y2"))
        };
        let route = Route {
            start: start.expect("checked track"),
            end: end.expect("checked track"),
            net: original["net"].as_str().unwrap_or(""),
            layer: original["layer"].as_str().unwrap_or("Top Layer"),
            width: original["width"].as_i64().unwrap_or(250_000),
            clearance: self.clearance,
            style: self.style,
        };
        let path = route
            .walk(&self.board, &HashSet::from([id.to_owned()]), self.remaining)
            .ok_or_else(|| {
                vec![error(
                    "SHOVE_BLOCKED",
                    "无法在保留连接端点的同时推开走线",
                    Some(id),
                )]
            })?;
        let pieces = replacements(original, &route, &path);
        upsert(&mut self.board, &pieces);
        for piece in pieces {
            self.changes
                .insert(piece["id"].as_str().expect("track id").into(), piece);
        }
        Ok(())
    }

    fn shift_free_track(
        &mut self,
        original: &Value,
        id: &str,
        ignored: &HashSet<String>,
        depth: usize,
    ) -> Result<(), Issues> {
        let target = self.clear_position(original, id, ignored)?;
        let prefix = format!("{}/{}", self.prefix, self.sequence);
        self.sequence += 1;
        let sweep = swept(original, &target, &prefix);
        let mut skip = ignored.clone();
        skip.insert(id.to_owned());
        self.displace(&sweep, &skip, depth + 1)?;
        let ignore_self = HashSet::from([id.to_owned()]);
        let final_check = geometry::route_blockers(
            &self.board,
            std::slice::from_ref(&target),
            &ignore_self,
            self.clearance,
        );
        if !final_check.is_empty() {
            return Err(final_check);
        }
        upsert(&mut self.board, std::slice::from_ref(&target));
        self.changes.insert(id.to_owned(), target);
        Ok(())
    }

    // All shape checks remain against the actual copper. When looking for new
    // obstacles, ignore the reservations from which the current track is
    // escaping. Its final location must still clear every one of them.
    fn displace(
        &mut self,
        reservations: &[Value],
        exclude: &HashSet<String>,
        depth: usize,
    ) -> Result<(), Issues> {
        let diagnostics =
            geometry::route_blockers(&self.board, reservations, exclude, self.clearance);
        if diagnostics.is_empty() {
            return Ok(());
        }
        if depth >= 5 || self.changes.len() >= 32 {
            return Err(vec![error("SHOVE_LIMIT", "推挤超过搜索预算", None)]);
        }
        let ids = diagnostics
            .iter()
            .map(|e| e["object_id"].as_str().ok_or_else(|| vec![e.clone()]))
            .collect::<Result<BTreeSet<_>, _>>()?;
        // A fixed object in the sweep prevents the whole drag. Report it
        // directly instead of trying to detour a track ending on that object.
        if let Some(issue) = objects(&self.board)
            .iter()
            .filter(|item| item["id"].as_str().is_some_and(|id| ids.contains(id)))
            .find_map(|item| fixed_obstacle(item, &self.prefix))
        {
            return Err(vec![issue]);
        }
        let mut locked = reservations.to_vec();
        for item in &mut locked {
            item["locked"] = true.into();
        }
        upsert(&mut self.board, &locked);
        let reserve_ids: HashSet<_> = locked
            .iter()
            .filter_map(|v| v["id"].as_str().map(str::to_owned))
            .collect();
        let mut ignored = exclude.clone();
        ignored.extend(reserve_ids.iter().cloned());
        for &id in &ids {
            let Some(original) = objects(&self.board).iter().find(|o| o["id"] == id).cloned()
            else {
                return Err(diagnostics.clone());
            };
            // Another branch of this same shove may already have cleared it.
            let obstacle_board = json!({"objects":[original]});
            if geometry::route_blockers(
                &obstacle_board,
                reservations,
                &HashSet::new(),
                self.clearance,
            )
            .is_empty()
                && original["type"] == "track"
            {
                continue;
            }
            if let Some(unnamed) = objects(&self.unnamed_board).iter().find(|o| o["id"] == id)
                && anchors(&self.unnamed_board, unnamed) != Some([false, false])
            {
                return Err(vec![error(
                    "SHOVE_FIXED",
                    "相连的未分配网络走线无法安全推挤",
                    Some(id),
                )]);
            }
            let group = chain::colliding_chain(&self.board, &original, &ids);
            if group.len() > 1 || chain::is_arc(&original) {
                self.move_chain(&group, &ignored, depth)?;
            } else {
                match anchors(&self.board, &original) {
                    Some([false, false]) => {
                        self.shift_free_track(&original, id, &ignored, depth)?;
                    }
                    Some(pins)
                        if pins[0] != pins[1]
                            && free_end_blocked(
                                &original,
                                pins[0],
                                reservations,
                                self.clearance,
                            ) =>
                    {
                        self.shift_free_end(&original, id, &ignored, pins[0])?;
                    }
                    _ => relocate(
                        &mut self.board,
                        id,
                        &mut self.changes,
                        self.clearance,
                        self.style,
                        depth,
                        self.remaining,
                    )?,
                }
            }
            if self.changes.len() > 32 {
                return Err(vec![error("SHOVE_LIMIT", "推挤超过搜索预算", Some(id))]);
            }
        }
        super::remove(&mut self.board, &reserve_ids);
        let unresolved =
            geometry::route_blockers(&self.board, reservations, exclude, self.clearance);
        if unresolved.is_empty() {
            Ok(())
        } else {
            Err(unresolved)
        }
    }
}

pub(in crate::design::routing) fn shove_drag(
    mut board: Value,
    originals: &[Value],
    selected: &[Value],
    delta: Xy,
    style: Style,
    clearance: i64,
    remaining: &mut usize,
) -> Result<Vec<Value>, Issues> {
    let mut prefix = "__drag_reservation".to_owned();
    while objects(&board).iter().chain(selected).any(|o| {
        ["id", "net"]
            .iter()
            .any(|k| o[*k].as_str().is_some_and(|s| s.starts_with(&prefix)))
    }) {
        prefix.push('_');
    }
    let mut anonymous_nets = BTreeMap::new();
    // Equal empty strings are not evidence of continuity between an incoming
    // selection and other copper. Give each unassigned obstacle a private net
    // for clearance checks, but determine its existing connections on demand
    // against the original board before attempting to displace it.
    let unnamed_geometry = objects(&board)
        .iter()
        .filter(|item| {
            item["net"].as_str().unwrap_or("").is_empty()
                && matches!(
                    item["type"].as_str(),
                    Some("track" | "pad" | "via" | "zone")
                )
        })
        .collect::<Vec<_>>();
    let unnamed_board = json!({"objects":unnamed_geometry});
    for item in board["objects"].as_array_mut().expect("board objects") {
        if item["net"].as_str().unwrap_or("").is_empty() {
            let net = format!("{prefix}/unnamed/{}", item["id"]);
            anonymous_nets.insert(net.clone(), item.get("net").cloned());
            item["net"] = net.into();
        }
    }
    let mut reservations = selected.to_vec();
    let mut sweeps = Vec::new();
    for (i, new) in reservations.iter_mut().enumerate() {
        let old = originals.iter().find(|o| o["id"] == new["id"]);
        if new["net"].as_str().unwrap_or("").is_empty() {
            new["net"] = json!(format!("{prefix}/selected"));
        }
        if let Some(old) = old {
            let mut from = old.clone();
            from["net"] = new["net"].clone();
            let envelope = drag_envelope(old, new, delta);
            let end = envelope.as_ref().unwrap_or(new);
            sweeps.extend(swept(&from, end, &format!("{prefix}/initial/{i}")));
        }
    }
    let selected_copper = reservations.clone();
    reservations.extend(sweeps);
    let mut solver = DragShove {
        remaining,
        board,
        changes: BTreeMap::new(),
        delta,
        style,
        clearance,
        prefix,
        sequence: 0,
        unnamed_board,
    };
    // A pre-existing spacing violation at the *start* belongs to the sweep
    // even when the user is moving away from it. Permit escape only when
    // there is no copper contact anywhere along the path and the destination
    // clears that obstacle. The full final check below has no exclusions.
    let mut escape = HashSet::new();
    if clearance > 0 {
        for issue in geometry::route_blockers(&solver.board, originals, &HashSet::new(), clearance)
        {
            if issue["code"] != "COPPER_CLEARANCE" {
                continue;
            }
            let Some(item) = objects(&solver.board)
                .iter()
                .find(|o| o["id"] == issue["object_id"])
            else {
                continue;
            };
            let local = json!({"objects":[item]});
            if geometry::route_blockers(&local, &reservations, &HashSet::new(), 0).is_empty()
                && geometry::route_blockers(&local, &selected_copper, &HashSet::new(), clearance)
                    .is_empty()
            {
                escape.insert(item["id"].as_str().expect("obstacle id").to_owned());
            }
        }
    }
    solver.displace(&reservations, &escape, 0)?;
    // Re-check all installed edit pieces against one another, including
    // different selected nets and the links back to their original terminals.
    let mut changes: Vec<_> = solver.changes.into_values().collect();
    upsert(&mut solver.board, &selected_copper);
    let edited_copper: Vec<_> = selected_copper
        .into_iter()
        .chain(changes.iter().cloned())
        .collect();
    let diagnostics =
        geometry::route_blockers(&solver.board, &edited_copper, &HashSet::new(), clearance);
    if !diagnostics.is_empty() {
        return Err(diagnostics);
    }
    for item in &mut changes {
        if let Some(old_net) = item["net"].as_str().and_then(|n| anonymous_nets.get(n)) {
            if let Some(value) = old_net {
                item["net"] = value.clone();
            } else {
                item.as_object_mut().expect("track").remove("net");
            }
        }
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn track(id: &str, net: &str, y: i64) -> Value {
        json!({"id":id,"type":"track","net":net,"layer":"F.Cu","x":0,"x2":10_000_000,
               "y":y,"y2":y,"width":200_000})
    }
    #[test]
    fn drag_parallel_tracks_reserves_swept_copper_and_moves_free_ends_in_a_cascade() {
        let selected = track("source", "A", 0);
        let target = track("source", "A", 2_000_000);
        let board = json!({"objects":[track("middle","B",500_000),track("outer","C",2_400_000)]});
        let moved = shove_drag(
            board,
            &[selected],
            &[target],
            [0, 2_000_000],
            Style::FortyFive,
            200_000,
            &mut 1024,
        )
        .unwrap();
        assert_eq!(moved.len(), 2);
        for (id, expected) in [("middle", 2_400_000), ("outer", 2_800_000)] {
            let o = moved.iter().find(|o| o["id"] == id).unwrap();
            assert_eq!(o["y"], expected);
            assert_eq!(o["y2"], expected);
            assert_eq!(o["x"], 0);
            assert_eq!(o["x2"], 10_000_000);
        }
    }
    #[test]
    fn a_partially_anchored_obstacle_keeps_its_pad_and_moves_its_captured_free_end() {
        let source = track("selected", "A", 0);
        let target = track("selected", "A", 2_000_000);
        let mut obstacle = track("neighbor", "B", 500_000);
        obstacle["x"] = json!(-2_000_000);
        obstacle["x2"] = json!(4_000_000);
        let board = json!({"objects":[obstacle,
            {"type":"pad","id":"anchor","net":"B","layer":"F.Cu","x":-2_000_000,"y":500_000,
             "w":200_000,"h":200_000}]});
        let moved = shove_drag(
            board,
            &[source],
            &[target],
            [0, 2_000_000],
            Style::Orthogonal,
            200_000,
            &mut 1024,
        )
        .unwrap();
        assert!(
            moved
                .iter()
                .any(|t| t["id"] == "neighbor" && t["x"] == -2_000_000 && t["y"] == 500_000)
        );
        assert!(
            moved
                .iter()
                .any(|t| t["x2"] == 4_000_000 && t["y2"] == 2_400_000)
        );
    }

    #[test]
    fn cannot_drag_past_a_locked_track_or_a_pad() {
        let source = track("A", "A", 0);
        let target = track("A", "A", 2_000_000);
        let mut locked = track("B", "B", 500_000);
        locked["locked"] = true.into();
        for fixed in [
            locked,
            json!({"type":"pad","id":"pad","x":3_000_000,"y":500_000,
               "w":200_000,"h":200_000,"layer":"F.Cu","net":"B"}),
        ] {
            let board = json!({"objects":[fixed]});
            assert!(
                shove_drag(
                    board,
                    std::slice::from_ref(&source),
                    std::slice::from_ref(&target),
                    [0, 2_000_000],
                    Style::FortyFive,
                    100_000,
                    &mut 1024,
                )
                .is_err()
            );
        }
    }

    #[test]
    fn pushing_an_arc_checks_the_entire_bend_against_fixed_copper() {
        let source = track("a", "A", 0);
        let target = track("a", "A", 2_000_000);
        let arc = json!({"id":"bend","type":"track","net":"B","layer":"F.Cu","width":200_000,
            "x":3_000_000,"y":1_000_000,"x2":7_000_000,"y2":1_000_000,
            "mid_x":5_000_000,"mid_y":2_000_000,
            "pts":[[3_000_000,1_000_000],[5_000_000,2_000_000],[7_000_000,1_000_000]]});
        let push = |board| {
            shove_drag(
                board,
                std::slice::from_ref(&source),
                std::slice::from_ref(&target),
                [0, 2_000_000],
                Style::FortyFive,
                200_000,
                &mut 1024,
            )
        };
        let moved = push(json!({"objects":[arc]})).unwrap();
        assert_eq!(moved[0]["mid_y"], 3_400_000);
        assert_eq!(moved[0]["pts"][1][1], 3_400_000);
        // The pad lies between the old and new bulges, clear of the chord
        // sweep and both the old and final positions of the arc.
        let pad = json!({"id":"pin","type":"pad","net":"P","layer":"F.Cu",
            "x":5_000_000,"y":2_800_000,"w":200_000,"h":200_000});
        let error = push(json!({"objects":[arc,pad]})).unwrap_err();
        assert_eq!(error[0]["object_id"], "pin");
        let mut locked = arc;
        locked["locked"] = true.into();
        let error = push(json!({"objects":[locked]})).unwrap_err();
        assert_eq!(error[0]["object_id"], "bend");
    }
}
