//! Shove while dragging existing copper. The selected segments keep their
//! identity and the requested displacement; extra segments keep stationary
//! terminals attached. Only a fully checked candidate enters document history.
use super::{Document, geometry, route_segments, strategy, upsert_objects};
use crate::design::{board, engineering};
use pcb_ir::Point;
use pcb_route::{Router, Style};
use serde_json::{Value, json};
use std::collections::HashSet;

type Refusal = Vec<Value>;

fn refused(code: &str, message: &str, object: Option<&Value>) -> Refusal {
    vec![super::issue(code, message, object)]
}

#[derive(Clone, Copy, PartialEq)]
enum Handle {
    Body,
    Start,
    End,
    Mid,
}

struct Drag<'a> {
    ids: HashSet<&'a str>,
    delta: [i64; 2],
    style: Style,
    handle: Handle,
    preview: bool,
    allow_partial: bool,
    clearance: i64,
    can_refill: bool,
}

impl<'a> Drag<'a> {
    fn parse(p: &'a Value, doc: &Document) -> Result<Self, String> {
        let requested = p["ids"]
            .as_array()
            .filter(|a| !a.is_empty())
            .ok_or("请选择要移动的走线")?;
        let mut ids = HashSet::new();
        for id in requested {
            let id = id
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("走线 ID 必须是非空字符串")?;
            ids.insert(id);
        }
        let delta = [
            p["dx"].as_i64().ok_or("dx 必须是纳米整数")?,
            p["dy"].as_i64().ok_or("dy 必须是纳米整数")?,
        ];
        let style = match p.get("style").map(Value::as_str) {
            None | Some(Some("45")) => Style::FortyFive,
            Some(Some("orthogonal")) => Style::Orthogonal,
            _ => return Err("走线角度应为 45 或 orthogonal".into()),
        };
        let handle = match p.get("handle").map(Value::as_str) {
            None => Handle::Body,
            Some(Some("start")) => Handle::Start,
            Some(Some("end")) => Handle::End,
            Some(Some("mid")) => Handle::Mid,
            _ => return Err("无效的走线控制点".into()),
        };
        if handle != Handle::Body && ids.len() != 1 {
            return Err("拖动端点需要选择一条走线".into());
        }
        let preview = p
            .get("preview")
            .map_or(Ok(false), |v| v.as_bool().ok_or("preview 必须是布尔值"))?;
        let allow_partial = p.get("allow_partial").map_or(Ok(false), |v| {
            v.as_bool().ok_or("allow_partial 必须是布尔值")
        })?;
        if allow_partial && !preview {
            return Err("部分位移仅支持预览，请使用预览返回的实际位移提交".into());
        }
        let minimum = board::project_clearance(doc)?;
        Ok(Self {
            ids,
            delta,
            style,
            handle,
            preview,
            allow_partial,
            clearance: drag_clearance(doc).max(minimum.unwrap_or_default()),
            can_refill: minimum.is_some_and(|n| n > 0),
        })
    }
}

/// Shift one or both ends, dropping cached geometry. `KiCad` regenerates that
/// projection from the losslessly patched source on commit.
fn move_geometry(
    track: &Value,
    handle: Handle,
    delta: [i64; 2],
) -> Result<(Value, [Point; 2], [Point; 2]), Refusal> {
    let mut moved = track.clone();
    let mut ends = [Point::new(0, 0); 2];
    let mut targets = ends;
    for (i, (x, y, end_handle)) in [("x", "y", Handle::Start), ("x2", "y2", Handle::End)]
        .into_iter()
        .enumerate()
    {
        let end = super::xy(track, x, y).map_err(|m| refused("INVALID_TRACK", &m, Some(track)))?;
        ends[i] = end;
        targets[i] = end;
        if handle == Handle::Body || handle == end_handle {
            let checked = |a: i64, offset| {
                a.checked_add(offset).ok_or_else(|| {
                    refused(
                        "COORDINATE_RANGE",
                        "拖动后的坐标超出纳米整数范围",
                        Some(track),
                    )
                })
            };
            targets[i] = Point::new(
                checked(end.x.raw(), delta[0])?,
                checked(end.y.raw(), delta[1])?,
            );
            moved[x] = json!(targets[i].x.raw());
            moved[y] = json!(targets[i].y.raw());
        }
    }
    if targets[0] == targets[1] {
        return Err(refused("ZERO_LENGTH", "走线两端不能重合", Some(track)));
    }
    let obj = moved.as_object_mut().expect("track object");
    obj.remove("pts");
    obj.remove("bounds_nm");
    Ok((moved, ends, targets))
}

struct Change {
    selected: Vec<Value>,
    displaced: Vec<Value>,
    removed_ids: Vec<String>,
    refill: bool,
}

// A second drag should stretch an existing straight or beveled link. Only
// move a simple joint: all other contacts must be at the stationary end.
fn take_link(
    board: &mut Value,
    track: &Value,
    joint: Point,
    target: Point,
    inward: Option<[i64; 2]>,
) -> Option<(Value, Handle, Point)> {
    let net = track["net"].as_str().filter(|n| !n.is_empty())?;
    let (index, handle, far) =
        board["objects"]
            .as_array()?
            .iter()
            .enumerate()
            .find_map(|(index, link)| {
                if link["net"] != net
                    || !super::on_layer(link, track["layer"].as_str().unwrap_or("Top Layer"))
                    || link["width"] != track["width"]
                    || !strategy::movable(link)
                {
                    return None;
                }
                let a = super::xy(link, "x", "y").ok()?;
                let b = super::xy(link, "x2", "y2").ok()?;
                let (end, handle, far) = if joint == a {
                    (0, Handle::Start, b)
                } else if joint == b {
                    (1, Handle::End, a)
                } else {
                    return None;
                };
                let offset = |p: Point| {
                    [
                        i128::from(p.x.raw()) - i128::from(joint.x.raw()),
                        i128::from(p.y.raw()) - i128::from(joint.y.raw()),
                    ]
                };
                let [x, y] = offset(far);
                let [dx, dy] = offset(target);
                let bevel = inward.is_some_and(|[u, v]| {
                    x.abs() == y.abs() && x * i128::from(u) + y * i128::from(v) < 0
                });
                if (!bevel && x * dy != y * dx) || strategy::anchors(board, link)?[end] {
                    return None;
                }
                Some((index, handle, far))
            })?;
    Some((board["objects"].as_array_mut()?.remove(index), handle, far))
}

// For a perpendicular drag of one straight, slide its ends along the new
// centerline. Preserve the far terminal and leave room for the other end.
// A large drag uses a normal lead and a 45° entry into the shortened body.
fn beveled_link(
    base: Point,
    target: Point,
    other: Point,
    inward: [i64; 2],
    width: i64,
) -> Vec<Point> {
    let along = usize::from(inward[0] == 0);
    let normal = 1 - along;
    let coords = |point: Point| [point.x.raw(), point.y.raw()];
    let anchor = coords(base);
    let mut tip = coords(target);
    let length = (coords(other)[along] - tip[along]).abs();
    let previous = (tip[along] - anchor[along]).abs();
    let rise = tip[normal].saturating_sub(anchor[normal]);
    let trim = rise
        .saturating_abs()
        .min(previous + (length - width).max(0) / 2);
    let mut knee = anchor;
    knee[normal] = tip[normal] - rise.signum() * trim;
    tip[along] = anchor[along] + inward[along] * trim;
    let mut path = vec![
        base,
        Point::new(knee[0], knee[1]),
        Point::new(tip[0], tip[1]),
    ];
    path.dedup();
    path
}

fn drag_clearance(doc: &Document) -> i64 {
    let clearance = doc.file.data["rules"]["clearance"].as_i64().unwrap_or(0);
    // Imported arcs are checked using their rendering polylines. Allow for
    // chord error on both shapes, even on boards without a project rule file.
    if doc.file.data["imported_kicad"] == true {
        clearance.max(2 * pcb_render::build::ARC_TOLERANCE_NM)
    } else {
        clearance
    }
}

// Search against the obstacle that actually stopped the sweep. Re-running
// the entire shove solver at every nanometre-scale subdivision is expensive
// on a dense board. The shortened drag must still pass a full plan below.
fn stop_before_obstacle(doc: &Document, drag: &mut Drag<'_>, issue: &Value) -> bool {
    let objects = doc.file.data["objects"]
        .as_array()
        .expect("validated board");
    let Some(obstacle) = objects.iter().find(|o| o["id"] == issue["object_id"]) else {
        return false;
    };
    if obstacle["locked"] != true
        && !matches!(
            obstacle["type"].as_str(),
            Some("via" | "pad" | "keepout" | "zone" | "outline")
        )
    {
        return false;
    }
    let selected: Vec<_> = objects
        .iter()
        .filter(|o| o["id"].as_str().is_some_and(|id| drag.ids.contains(id)))
        .collect();
    let mut local = json!({"layers":doc.file.data["layers"],"objects":[obstacle]});
    // Unassigned copper has no implied electrical connection to the selection.
    if obstacle["net"].as_str().unwrap_or("").is_empty() {
        local["objects"][0]["net"] = json!("__drag_fixed_obstacle");
    }
    let clearance = selected
        .iter()
        .map(|track| strategy::track_gap(&doc.file.data["rules"], track, obstacle))
        .fold(drag.clearance, i64::max);
    let requested = drag.delta;
    let distance = requested[0].unsigned_abs().max(requested[1].unsigned_abs());
    if distance < 2 {
        return false;
    }
    let at = |step: u64| {
        requested.map(|d| (i128::from(d) * i128::from(step) / i128::from(distance)) as i64)
    };
    let ignored = HashSet::new();
    let legal = geometry::route_check(&local, &ignored, clearance);
    let clear = |step| {
        selected.iter().all(|track| {
            let Ok((moved, _, _)) = move_geometry(track, drag.handle, at(step)) else {
                return false;
            };
            let sweep = strategy::swept(track, &moved, "__drag_limit");
            legal(&sweep)
        })
    };
    // A displaced neighbour can hit an obstacle outside the selected sweep.
    // In that case bisecting this sweep would only trim one nanometre per retry.
    if clear(distance) {
        return false;
    }
    let (mut low, mut high) = (0, distance);
    while high - low > 1 {
        let step = low + (high - low) / 2;
        if clear(step) {
            low = step;
        } else {
            high = step;
        }
    }
    drag.delta = at(low);
    low > 0
}

fn selection(remaining: &mut Value, drag: &Drag<'_>) -> Result<Vec<Value>, Refusal> {
    let items = remaining["objects"]
        .as_array_mut()
        .ok_or_else(|| refused("INVALID_BOARD", "无效的板对象列表", None))?;
    let mut selected = Vec::new();
    items.retain(|item| {
        if item["id"].as_str().is_some_and(|id| drag.ids.contains(id)) {
            selected.push(item.clone());
            false
        } else {
            true
        }
    });
    if selected.len() != drag.ids.len() {
        return Err(refused(
            "MISSING_TRACK",
            "部分走线已不存在，请重新选择",
            None,
        ));
    }
    for track in &selected {
        if track["type"] != "track" {
            return Err(refused(
                "DRAG_SELECTION",
                "选择中含有其他类型的图元，推挤拖动需要只选择走线",
                Some(track),
            ));
        }
        if track["locked"] == true {
            return Err(refused("DRAG_FIXED", "选中的走线已锁定", Some(track)));
        }
        if !strategy::movable(track) || drag.handle == Handle::Mid {
            return Err(refused(
                "DRAG_GEOMETRY",
                "推挤拖动仅支持直线段，圆弧及其中点不能推挤拖动",
                Some(track),
            ));
        }
    }
    Ok(selected)
}

fn reserve_drag(
    doc: &Document,
    drag: &Drag<'_>,
    remaining: &mut Value,
    selected: &[Value],
) -> Result<(Vec<Value>, Vec<String>), Refusal> {
    // A group translates rigidly: only contacts outside the group need links.
    let mut reservations = Vec::new();
    let mut removed_ids = Vec::new();
    for track in selected {
        let anchors = strategy::anchors(remaining, track).ok_or_else(|| {
            refused(
                "DRAG_BRANCH",
                "线段中间存在固定连接，不能推挤拖动",
                Some(track),
            )
        })?;
        let (moved, ends, targets) = move_geometry(track, drag.handle, drag.delta)?;
        let body = reservations.len();
        reservations.push(moved);
        for i in 0..2 {
            if anchors[i] && ends[i] != targets[i] {
                let other = targets[1 - i];
                let inward = (doc.kicad_source.is_none()
                    && selected.len() == 1
                    && drag.style == Style::FortyFive
                    && drag.handle == Handle::Body)
                    .then_some([
                        (other.x.raw() - targets[i].x.raw()).signum(),
                        (other.y.raw() - targets[i].y.raw()).signum(),
                    ])
                    .filter(|&[u, v]| {
                        (u == 0 && drag.delta[1] == 0) || (v == 0 && drag.delta[0] == 0)
                    });
                let previous = if selected.len() == 1 {
                    take_link(remaining, track, ends[i], targets[i], inward)
                } else {
                    None
                };
                let net = track["net"].as_str().unwrap_or("");
                let layer = track["layer"].as_str().unwrap_or("Top Layer");
                let width = track["width"].as_i64().unwrap_or(250_000);
                let path = if let Some(direction) = inward {
                    let base = previous.as_ref().map_or(ends[i], |(_, _, p)| *p);
                    let path = beveled_link(base, targets[i], other, direction, width);
                    let tip = path.last().unwrap();
                    let (x, y) = if i == 0 { ("x", "y") } else { ("x2", "y2") };
                    reservations[body][x] = json!(tip.x.raw());
                    reservations[body][y] = json!(tip.y.raw());
                    path
                } else if let Some((_, _, far)) = &previous {
                    let mut path = vec![*far, targets[i]];
                    path.dedup();
                    path
                } else {
                    Router::candidates(ends[i], targets[i], drag.style).remove(0)
                };
                let mut links =
                    route_segments(&doc.id, doc.file.revision, &path, net, layer, width);
                if let Some((link, handle, _)) = previous {
                    if links.is_empty() {
                        removed_ids.push(link["id"].as_str().expect("track id").to_owned());
                    } else {
                        let delta = [
                            path[1].x.raw() - ends[i].x.raw(),
                            path[1].y.raw() - ends[i].y.raw(),
                        ];
                        links[0] = move_geometry(&link, handle, delta)?.0;
                    }
                }
                upsert_objects(&mut reservations, &links);
            }
        }
    }
    Ok((reservations, removed_ids))
}

fn plan(doc: &Document, drag: &Drag<'_>, remaining_checks: &mut usize) -> Result<Change, Refusal> {
    let mut remaining = strategy::checked_board(&doc.file.data);
    let selected = selection(&mut remaining, drag)?;
    if doc.kicad_source.is_none() {
        strategy::set_obstacle_gaps(&mut remaining, &selected);
    }
    let (reservations, removed_ids) = reserve_drag(doc, drag, &mut remaining, &selected)?;
    let pours = if drag.can_refill {
        let items = remaining["objects"].as_array_mut().expect("checked board");
        let (cached, fixed) = std::mem::take(items).into_iter().partition(|item| {
            item["type"] == "zone"
                && item["id"]
                    .as_str()
                    .is_some_and(|id| id.starts_with("__zone_island_"))
        });
        *items = fixed;
        cached
    } else {
        Vec::new()
    };
    let displaced = strategy::shove_drag(
        remaining,
        &selected,
        &reservations,
        drag.delta,
        drag.style,
        drag.clearance,
        remaining_checks,
    )
    .map_err(|issues| {
        if *remaining_checks == 0 {
            refused("SHOVE_LIMIT", "周围走线过密，请缩短拖动距离", None)
        } else {
            issues
        }
    })?;
    // Only cached KiCad fill polygons can yield. No such edit may be
    // published without regenerating and checking the actual filled copper.
    let refill = !pours.is_empty() && {
        let cached = json!({"objects":pours});
        [&reservations, &displaced].iter().any(|parts| {
            !geometry::route_blockers(&cached, parts, &HashSet::new(), drag.clearance).is_empty()
        })
    };
    Ok(Change {
        selected: reservations,
        displaced,
        removed_ids,
        refill,
    })
}

// Allow an unlocked via to yield on native boards. Replan the
// original drag against a private candidate, including all linked layers.
// Keep the normal limited-motion fallback if the full drag is still blocked.
fn yield_via(doc: &Document, drag: &Drag<'_>, issue: &Value, budget: &mut usize) -> Option<Change> {
    if doc.kicad_source.is_some()
        || drag.handle != Handle::Body
        || issue["code"] != "SHOVE_FIXED"
        || *budget == 0
    {
        return None;
    }
    let source = doc.file.data["objects"].as_array()?;
    let via = source
        .iter()
        .find(|o| o["type"] == "via" && o["id"] == issue["object_id"] && o["locked"] != true)?;
    if via["net"].as_str()?.is_empty() {
        return None;
    }
    // Retain the same displacement as the dragged segments. This preserves
    // their initial separation and avoids teleports beyond the pointer.
    let mut candidate = doc.preview_copy();
    // The normal native commit re-fills zones. Keep preview searches bounded,
    // and never infer an attachment through a stale plane.
    candidate.file.data["objects"]
        .as_array_mut()?
        .retain(|o| o["type"] != "zone");
    let args = json!({"id":via["id"],"dx":drag.delta[0],"dy":drag.delta[1]});
    let moved = crate::design::engineering::move_via(&mut candidate.file.data, &args).ok()?;
    let mut changes = plan(&candidate, drag, budget).ok()?;
    let mut linked = moved["moved_objects"].as_array()?.clone();
    upsert_objects(&mut linked, &changes.displaced);
    changes.displaced = linked;
    Some(changes)
}

fn publish_drag(doc: &mut Document, board: Value, changes: &Change) -> Result<(), String> {
    if changes.refill {
        return board::refill_after_drag(doc, &board);
    }
    super::publish(doc, board, true)
}

pub(in crate::design) fn request(doc: &mut Document, p: &Value) -> Result<Value, String> {
    doc.writable()?;
    if doc.file.kind != "pcb" {
        return Err("推挤拖动需要 PCB 文档".into());
    }
    let mut drag = Drag::parse(p, doc)?;
    let requested_delta = drag.delta;
    let mut response = json!({"document_id":doc.id,"revision":doc.file.revision,"routed":false,
        "committed":false,"limited":false,"segments":[],"moved_objects":[],"removed_ids":[],
        "clearance":drag.clearance,"diagnostics":[]});
    // The same allowance covers all displaced chains and partial retries.
    // Preview and commit must make identical decisions regardless of CPU load.
    let mut remaining_checks = 768;
    let mut result = plan(doc, &drag, &mut remaining_checks);
    if p.get("shove_vias").is_some_and(|v| !v.is_boolean()) {
        return Err("shove_vias 必须是布尔值".into());
    }
    if p["shove_vias"] == true
        && let Err(issues) = &result
        && let Some(issue) = issues.first()
        && let Some(change) = yield_via(doc, &drag, issue, &mut remaining_checks)
    {
        result = Ok(change);
    }
    if drag.allow_partial {
        // A large pointer jump can cross several fixed objects. Each retry
        // shortens the requested sweep and revalidates all copper.
        for _ in 0..4 {
            let Err(errors) = &result else { break };
            let Some(issue) = errors.first() else { break };
            if !matches!(
                issue["code"].as_str(),
                Some("SHOVE_FIXED" | "KEEPOUT" | "BOARD_EDGE")
            ) || !stop_before_obstacle(doc, &mut drag, issue)
            {
                break;
            }
            response["diagnostics"] = json!(errors);
            result = plan(doc, &drag, &mut remaining_checks);
        }
    }
    let mut changes = match result {
        Ok(changes) => changes,
        Err(errors) => {
            response["diagnostics"] = json!(errors);
            return Ok(response);
        }
    };
    for o in changes.selected.iter_mut().chain(&mut changes.displaced) {
        o.as_object_mut()
            .expect("native geometry")
            .remove("routing_clearance");
    }
    response["limited"] = json!(drag.delta != requested_delta);
    response["refill_zones"] = json!(changes.refill);
    response["applied_delta"] = json!({"dx":drag.delta[0],"dy":drag.delta[1]});
    if drag.delta != [0, 0] {
        let mut board = doc.file.data.clone();
        let items = board["objects"].as_array_mut().ok_or("无效的板对象列表")?;
        if !changes.removed_ids.is_empty() {
            items.retain(|o| !changes.removed_ids.iter().any(|id| o["id"] == *id));
        }
        upsert_objects(items, &changes.selected);
        upsert_objects(items, &changes.displaced);
        geometry::check_storage("pcb", &board)?;
        if let Some(violation) = engineering::route_violation(&doc.file.data, &board) {
            response["diagnostics"] = json!([violation]);
            response["applied_delta"] = json!({"dx":0,"dy":0});
            return Ok(response);
        }
        if !drag.preview {
            if doc.kicad_source.is_some() {
                // The arc polyline is a rendering/clearance projection. KiCad
                // persists only the start, middle and end control points.
                let moved_arcs: HashSet<_> = changes
                    .displaced
                    .iter()
                    .filter(|o| o.get("mid_x").is_some())
                    .filter_map(|o| o["id"].as_str())
                    .collect();
                for item in board["objects"].as_array_mut().expect("validated board") {
                    if item["id"]
                        .as_str()
                        .is_some_and(|id| moved_arcs.contains(id))
                    {
                        let fields = item.as_object_mut().expect("track");
                        fields.remove("pts");
                        fields.remove("bounds_nm");
                    }
                }
            }
            let previous = doc.file.revision;
            publish_drag(doc, board, &changes)?;
            response["revision"] = json!(doc.file.revision);
            response["committed"] = json!(previous != doc.file.revision);
        }
    }
    response["segments"] = json!(changes.selected);
    response["removed_ids"] = json!(changes.removed_ids);
    response["moved_objects"] = json!(changes.displaced);
    response["routed"] = Value::Bool(true);
    Ok(response)
}
