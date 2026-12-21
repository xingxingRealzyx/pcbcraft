//! Route against an immutable board snapshot. Update terminal nets and append
//! checked segments together only after a complete candidate has succeeded.
use super::{
    Document, connectivity, connectivity::copper_layers, engineering, geometry,
    geometry::layer_name, stackup,
};
use pcb_ir::Point;
use pcb_route::Style;
pub(super) mod channels;
pub(super) mod drag;
mod neck;
mod simplify;
mod strategy;
pub(super) use strategy::{expanded_bounds, set_obstacle_gaps};
#[cfg(test)]
mod tests;
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

fn xy(o: &Value, x: &str, y: &str) -> Result<Point, String> {
    Ok(Point::new(
        o[x].as_i64().ok_or_else(|| format!("需要整数 {x}"))?,
        o[y].as_i64().ok_or_else(|| format!("需要整数 {y}"))?,
    ))
}

fn conductive(o: &Value) -> bool {
    matches!(o["type"].as_str(), Some("track" | "via" | "pad"))
}
fn plated(o: &Value) -> bool {
    o["type"] == "via"
        || o["type"] == "pad"
            && o["plated"]
                .as_bool()
                .unwrap_or_else(|| o["drill"].as_i64().unwrap_or(0) > 0)
}
pub(super) fn on_layer(o: &Value, layer: &str) -> bool {
    if o["type"] == "via" {
        // A barrel spans every copper layer between its two ends, even
        // when only its endpoints were stored by a file importer.
        static ALL: std::sync::LazyLock<Vec<String>> =
            std::sync::LazyLock::new(|| stackup::canonical(stackup::MAX_COPPER));
        return stackup::span(o, &ALL)
            .zip(stackup::ordinal(layer))
            .is_some_and(|((a, b), i)| (a..=b).contains(&i));
    }
    if let Some(layers) = o["layers"].as_array().filter(|ls| !ls.is_empty()) {
        return layers.iter().any(|l| {
            l == "*.Cu"
                || (l == "F&B.Cu" && matches!(layer_name(layer), "F.Cu" | "B.Cu"))
                || l.as_str()
                    .is_some_and(|name| layer_name(name) == layer_name(layer))
        });
    }
    if o["type"] == "pad" && (plated(o) || o["drill"].as_i64().unwrap_or(0) > 0) {
        if let Some(end) = o["end_layer"].as_str() {
            let start = o["layer"].as_str().unwrap_or("F.Cu");
            return match (
                stackup::ordinal(start),
                stackup::ordinal(end),
                stackup::ordinal(layer),
            ) {
                (Some(a), Some(b), Some(i)) => (a.min(b)..=a.max(b)).contains(&i),
                _ => false,
            };
        }
        return true;
    }
    if o["type"] == "keepout" && o["layer"].is_null() {
        return true;
    }
    layer_name(o["layer"].as_str().unwrap_or("Top Layer")) == layer_name(layer)
}
#[derive(Clone, Copy)]
struct Terminal<'a> {
    point: Point,
    direct: Option<&'a Value>,
}
fn terminal<'a>(params: &Value, objects: &'a [Value]) -> Result<Terminal<'a>, String> {
    let key = params.as_str().or_else(|| params["id"].as_str());
    if let Some(id) = key {
        let object = objects
            .iter()
            .find(|o| o["id"] == id)
            .ok_or_else(|| format!("未找到布线端点 {id}"))?;
        if !conductive(object) {
            return Err(format!("{id} 不是焊盘、过孔或走线端点"));
        }
        let point = match params["endpoint"].as_str().unwrap_or("start") {
            "start" => xy(object, "x", "y")?,
            "end" if object["type"] == "track" => xy(object, "x2", "y2")?,
            _ => return Err("endpoint 应为 start，或已有走线的 end".into()),
        };
        Ok(Terminal {
            point,
            direct: Some(object),
        })
    } else {
        Ok(Terminal {
            point: xy(params, "x", "y")?,
            direct: None,
        })
    }
}
fn issue(code: &str, message: impl Into<String>, object: Option<&Value>) -> Value {
    json!({"severity":"error","code":code,"message":message.into(),"object_id":object.map(|o|&o["id"]),"related_id":object.map(|o|&o["id"])})
}
pub(super) fn replaceable(data: &Value, o: &Value) -> bool {
    strategy::movable(o) && strategy::anchors(&strategy::checked_board(data), o).is_some()
}
fn at_terminal(object: &Value, point: Point) -> bool {
    if !conductive(object) {
        return false;
    }
    if xy(object, "x", "y").ok() == Some(point)
        || object["type"] == "track" && xy(object, "x2", "y2").ok() == Some(point)
    {
        return true;
    }
    if object["type"] != "track" {
        return false;
    }
    // The canvas rounds a projected anchor to integer nanometres. Permit that
    // sub-nanometre rounding error without adopting nearby, unrelated copper.
    let on_segment = |a: (i64, i64), b: (i64, i64)| {
        let dx = (i128::from(b.0) - i128::from(a.0)) as f64;
        let dy = (i128::from(b.1) - i128::from(a.1)) as f64;
        let px = (i128::from(point.x.raw()) - i128::from(a.0)) as f64;
        let py = (i128::from(point.y.raw()) - i128::from(a.1)) as f64;
        let length = dx * dx + dy * dy;
        if length == 0.0 {
            return false;
        }
        let t = ((px * dx + py * dy) / length).clamp(0.0, 1.0);
        (px - t * dx).hypot(py - t * dy) <= 1.0
    };
    if let Some(pts) = object["pts"].as_array() {
        return pts.windows(2).any(|w| {
            let p = |v: &Value| Some((v[0].as_i64()?, v[1].as_i64()?));
            p(&w[0])
                .zip(p(&w[1]))
                .is_some_and(|(a, b)| on_segment(a, b))
        });
    }
    let endpoints = xy(object, "x", "y").ok().zip(xy(object, "x2", "y2").ok());
    endpoints.is_some_and(|(a, b)| on_segment((a.x.raw(), a.y.raw()), (b.x.raw(), b.y.raw())))
}

fn infer_layer(
    board: &Value,
    terminals: &[Terminal<'_>; 2],
    objects: &[Value],
    net: Option<&str>,
) -> String {
    let hits = terminals.each_ref().map(|term| {
        if let Some(o) = term.direct {
            vec![o]
        } else {
            objects
                .iter()
                .filter(|o| at_terminal(o, term.point))
                .collect::<Vec<_>>()
        }
    });
    let inferred = net
        .or_else(|| hits.iter().flatten().find_map(|o| o["net"].as_str()))
        .unwrap_or_default();
    copper_layers(board)
        .into_iter()
        .find(|layer| {
            engineering::allowed_layer(&board["rules"], inferred, layer)
                && hits
                    .iter()
                    .all(|rows| rows.is_empty() || rows.iter().any(|o| on_layer(o, layer)))
        })
        .unwrap_or_else(|| "Top Layer".into())
}

fn route_net(
    objects: &[Value],
    terminals: &[(Terminal<'_>, String, bool)],
    specified: Option<&str>,
) -> Result<(String, HashSet<String>), Value> {
    let mut names = BTreeSet::new();
    if let Some(name) = specified {
        names.insert(name.to_string());
    }
    let mut adopted = HashSet::new();
    for (terminal, layer, required) in terminals {
        if let Some(o) = terminal.direct {
            if *required && !on_layer(o, layer) {
                return Err(issue(
                    "LAYER_MISMATCH",
                    format!("端点不在 {layer}"),
                    Some(o),
                ));
            }
        }
        let hits: Vec<_> = objects
            .iter()
            .filter(|o| at_terminal(o, terminal.point))
            .collect();
        // A coordinate with an explicit net can begin underneath unrelated
        // copper. A selected object or inferred net must belong to this foil.
        if *required
            && specified.is_none()
            && !hits.is_empty()
            && !hits.iter().any(|o| on_layer(o, layer))
        {
            return Err(issue(
                "LAYER_MISMATCH",
                format!("端点不在 {layer}"),
                hits.first().copied(),
            ));
        }
        for o in hits.into_iter().filter(|o| on_layer(o, layer)) {
            let name = o["net"].as_str().unwrap_or("");
            if name.is_empty() {
                if o["intentional_nc"] == true
                    || o["mount"] == "np_thru_hole"
                    || o["plated"] == false && o["drill"].as_i64().unwrap_or(0) > 0
                {
                    return Err(issue(
                        "NON_ROUTABLE",
                        "空脚标记或非金属孔不能作为布线端点",
                        Some(o),
                    ));
                }
                if o["locked"] == true {
                    return Err(issue("LOCKED_TERMINAL", "不能更改锁定端点的网络", Some(o)));
                }
                adopted.insert(o["id"].as_str().unwrap_or_default().to_owned());
            } else {
                names.insert(name.to_owned());
                if names.len() > 1 {
                    return Err(issue(
                        "NET_MISMATCH",
                        format!(
                            "两端网络不一致：{}",
                            names.into_iter().collect::<Vec<_>>().join(" / ")
                        ),
                        Some(o),
                    ));
                }
            }
        }
    }
    let net = names.into_iter().next().unwrap_or_else(|| {
        (1..=objects.len() + 1)
            .map(|i| format!("N${i}"))
            .find(|k| !objects.iter().any(|o| o["net"] == *k))
            .unwrap_or_else(|| "N$1".into())
    });
    Ok((net, adopted))
}

pub(super) fn valid_layer(board: &Value, layer: &str) -> bool {
    copper_layers(board)
        .iter()
        .any(|name| layer_name(name) == layer_name(layer))
}

fn dim(params: &Value, field: &str, default: i64) -> Result<i64, String> {
    params.get(field).map_or(Ok(default), |v| {
        v.as_i64().ok_or_else(|| format!("{field} 必须为纳米整数"))
    })
}
fn point_record(p: &Point) -> Value {
    json!({"x":p.x.raw(),"y":p.y.raw()})
}

fn existing_track(a: &Value, b: &Value) -> bool {
    a["type"] == "track"
        && a.get("mid_x").is_none()
        && a["net"] == b["net"]
        && a["width"].as_i64().unwrap_or(250_000) == b["width"].as_i64().unwrap_or(0)
        && layer_name(a["layer"].as_str().unwrap_or("Top Layer"))
            == layer_name(b["layer"].as_str().unwrap_or("Top Layer"))
        && ((a["x"] == b["x"] && a["y"] == b["y"] && a["x2"] == b["x2"] && a["y2"] == b["y2"])
            || (a["x"] == b["x2"] && a["y"] == b["y2"] && a["x2"] == b["x"] && a["y2"] == b["y"]))
}

fn route_segments(
    doc_id: &str,
    revision: u64,
    points: &[Point],
    net: &str,
    layer: &str,
    width: i64,
) -> Vec<Value> {
    let mut segments = Vec::new();
    for edge in points.windows(2) {
        let (from, to) = (edge[0], edge[1]);
        let seed = format!(
            "{}/{}/{net}/{layer}/{width}/{},{}/{},{}",
            doc_id,
            revision,
            from.x.raw(),
            from.y.raw(),
            to.x.raw(),
            to.y.raw()
        );
        let track = json!({"type":"track","id":Uuid::new_v5(&Uuid::NAMESPACE_OID,seed.as_bytes()),"x":from.x.raw(),"y":from.y.raw(),
                "x2":to.x.raw(),"y2":to.y.raw(),"width":width,"layer":layer,"net":net});
        segments.push(track);
    }
    segments
}

/// Connect one edge of a private rip-up plan. Reverse the search direction
/// to try the opposite elbow. Use a separate lane for aligned terminals when
/// exploring the other side of a congested corridor.
pub(super) fn search_path(
    scene: &Value,
    wire: &Value,
    layer: &str,
    width: i64,
    variant: usize,
) -> Option<Vec<Value>> {
    let net = wire["net"].as_str()?;
    let mut start = xy(&wire["from"], "x", "y").ok()?;
    let mut end = xy(&wire["to"], "x", "y").ok()?;
    if variant % 2 == 1 {
        std::mem::swap(&mut start, &mut end);
    }
    let gap = engineering::layer_rule(&scene["rules"], net, layer, "clearance");
    let dx = end.x.raw() - start.x.raw();
    let dy = end.y.raw() - start.y.raw();
    let side = if variant % 2 == 1 { 1 } else { -1 };
    let pitch = width + gap;
    let mut stops = vec![start];
    if variant != 0 && dx.abs().max(dy.abs()) > pitch * 3 {
        if dy == 0 {
            stops.push(Point::new(
                start.x.raw() + pitch * dx.signum(),
                start.y.raw() + side * pitch,
            ));
            stops.push(Point::new(
                end.x.raw() - pitch * dx.signum(),
                end.y.raw() + side * pitch,
            ));
        } else if dx == 0 {
            stops.push(Point::new(
                start.x.raw() + side * pitch,
                start.y.raw() + pitch * dy.signum(),
            ));
            stops.push(Point::new(
                end.x.raw() + side * pitch,
                end.y.raw() - pitch * dy.signum(),
            ));
        } else if variant >= 2 {
            stops.push(Point::new(start.x.raw() + dx / 2, start.y.raw() + dy / 2));
        }
    }
    stops.push(end);
    let mut path = vec![start];
    let adopted = HashSet::new();
    for leg in stops.windows(2) {
        let solved = strategy::solve(
            scene,
            leg[0],
            leg[1],
            net,
            layer,
            width,
            gap,
            Style::FortyFive,
            "walkaround",
            &adopted,
        )
        .ok()?;
        let points = simplify::path(scene, net, layer, width, gap, solved.points);
        path.extend(points.into_iter().skip(1));
    }
    Some(route_segments("task.auto", 0, &path, net, layer, width))
}

pub(super) fn actual_layer(board: &Value, name: &str) -> String {
    copper_layers(board)
        .into_iter()
        .find(|l| layer_name(l) == layer_name(name))
        .unwrap_or_else(|| name.to_owned())
}

fn upsert(board: &mut Value, additions: &[Value]) -> Result<(), String> {
    let items = board["objects"].as_array_mut().ok_or("无效的板图")?;
    upsert_objects(items, additions);
    for item in items {
        if let Some(fields) = item.as_object_mut() {
            fields.remove("routing_clearance");
        }
    }
    Ok(())
}

fn upsert_objects(items: &mut Vec<Value>, additions: &[Value]) {
    for object in additions {
        if let Some(old) = items.iter_mut().find(|o| o["id"] == object["id"]) {
            *old = object.clone();
        } else {
            items.push(object.clone());
        }
    }
}

pub(super) fn via_template(
    board: &Value,
    from: &str,
    to: &str,
    kind: &str,
) -> Result<Value, String> {
    let layers = copper_layers(board);
    let a = stackup::index(from, &layers).ok_or("过孔起始层不存在")?;
    let b = stackup::index(to, &layers).ok_or("过孔终止层不存在")?;
    let (lo, hi) = (a.min(b), a.max(b));
    let mut via = json!({"type":"via","layer":layers[lo],"end_layer":layers[hi],"layers":layers[lo..=hi],"via_type":kind});
    stackup::check_via(&via, &layers)?;
    if kind == "through" {
        via.as_object_mut().unwrap().remove("via_type");
    }
    Ok(via)
}

struct Transition {
    from: String,
    to: String,
    kind: String,
}

fn via_at(
    d: &Document,
    point: Point,
    net: &str,
    p: &Value,
    transition: &Transition,
) -> Result<Value, String> {
    let rules = &d.file.data["rules"];
    let min_drill = rules["min_drill"].as_i64().unwrap_or(0);
    let ring = rules["min_annular_ring"].as_i64().unwrap_or(0);
    let min_diameter = rules["min_via_diameter"].as_i64().unwrap_or(0);
    let drill = dim(p, "via_drill", 300_000.max(min_drill))?;
    let default_size = i64::try_from(i128::from(drill) + 2 * i128::from(ring.max(150_000)))
        .map_err(|_| "过孔外径超出范围")?;
    let diameter = dim(
        p,
        "via_diameter",
        600_000.max(min_diameter).max(default_size),
    )?;
    if drill <= 0
        || drill < min_drill
        || diameter <= drill
        || diameter < min_diameter
        || i128::from(diameter) - i128::from(drill) < 2 * i128::from(ring)
    {
        return Err("过孔孔径、外径或环宽不满足设计规则".into());
    }
    let (from, to) = if transition.kind == "through" {
        ("F.Cu", "B.Cu")
    } else {
        (transition.from.as_str(), transition.to.as_str())
    };
    let mut via = via_template(&d.file.data, from, to, &transition.kind)?;
    let seed = format!(
        "{}/{}/via/{net}/{diameter}/{drill}/{},{}/{from}/{to}",
        d.id,
        d.file.revision,
        point.x.raw(),
        point.y.raw()
    );
    via["id"] = json!(Uuid::new_v5(&Uuid::NAMESPACE_OID, seed.as_bytes()));
    via["x"] = json!(point.x.raw());
    via["y"] = json!(point.y.raw());
    via["net"] = json!(net);
    via["diameter"] = json!(diameter);
    via["drill"] = json!(drill);
    Ok(via)
}

struct Options<'a> {
    width: i64,
    clearance: i64,
    style: Style,
    mode: &'a str,
    preview: bool,
}
impl<'a> Options<'a> {
    fn read(board: &Value, params: &'a Value) -> Result<Self, String> {
        let rules = &board["rules"];
        let width = dim(
            params,
            "width",
            250_000.max(rules["min_track_width"].as_i64().unwrap_or(0)),
        )?;
        let clearance = dim(
            params,
            "clearance",
            rules["clearance"].as_i64().unwrap_or(0),
        )?;
        let style = match params["style"].as_str().unwrap_or("45") {
            "45" => Style::FortyFive,
            "orthogonal" => Style::Orthogonal,
            _ => return Err("布线模式应为 45 或 orthogonal".into()),
        };
        let default_mode = if params["width_source"] == "smart" && params["width_locked"] != true {
            "walkaround"
        } else {
            "direct"
        };
        let mode = params["mode"].as_str().unwrap_or(default_mode);
        if !matches!(mode, "direct" | "walkaround" | "shove") {
            return Err("布线策略应为 direct、walkaround 或 shove".into());
        }
        let preview = params
            .get("preview")
            .map_or(Ok(false), |v| v.as_bool().ok_or("preview 需要布尔值"))?;
        Ok(Self {
            width,
            clearance,
            style,
            mode,
            preview,
        })
    }
}

/// A default can follow the rule on each leg. Never silently resize an
/// explicitly chosen width to make an illegal route appear to succeed.
pub(super) fn default_width(rules: &Value, net: &str, layer: &str, fallback: i64) -> i64 {
    let rule = |key| engineering::layer_rule(rules, net, layer, key);
    let min = rule("min_track_width");
    let max = rule("max_track_width");
    let preferred = rule("preferred_track_width");
    let width = if preferred > 0 { preferred } else { fallback };
    if max > 0 { width.min(max) } else { width }.max(min)
}

/// Interactive previews already checked every changed primitive. A native
/// commit with fills must also preserve connections after re-pouring, including
/// unrelated nets whose reference plane may have been split by the edit.
fn publish(doc: &mut Document, candidate: Value, displaced: bool) -> Result<(), String> {
    if doc.kicad_source.is_some() {
        return doc.replace(candidate);
    }
    let filled = candidate["objects"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|o| o["type"] == "zone");
    if !filled && !displaced {
        return doc.replace(candidate);
    }
    let (next, source) = doc.prepare_change(candidate)?;
    connectivity::preserves_connections(&doc.file.data, &next)?;
    doc.publish_change(next, source)
}
type Leg = (Point, Point, String, Option<Transition>);
struct Itinerary<'a> {
    legs: Vec<Leg>,
    visits: Vec<(Terminal<'a>, String, bool)>,
}
fn itinerary<'a>(
    board: &Value,
    params: &Value,
    objects: &'a [Value],
    endpoints: [Terminal<'a>; 2],
    layer: &str,
    result: &mut Value,
) -> Result<Option<Itinerary<'a>>, String> {
    let waypoints = match params.get("waypoints") {
        None => &[][..],
        Some(value) => value.as_array().ok_or("waypoints 需要数组")?.as_slice(),
    };
    if waypoints.len() > 128 {
        return Err("单次布线最多支持 128 个途经点".into());
    }
    let [start, end] = endpoints;
    let mut legs = Vec::new();
    let mut visits = vec![(start, layer.to_owned(), true)];
    let mut from = start.point;
    let mut current_layer = layer.to_owned();
    for waypoint in waypoints {
        let target = terminal(waypoint, objects)?;
        let next_layer = match waypoint.get("layer") {
            None => current_layer.clone(),
            Some(v) => actual_layer(
                board,
                v.as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("途经点 layer 需要有效铜层名")?,
            ),
        };
        if !valid_layer(board, &next_layer) {
            result["diagnostics"] =
                json!([issue("LAYER_MISMATCH", "途经点不在板上有效铜层", None)]);
            return Ok(None);
        }
        let switched = layer_name(&next_layer) != layer_name(&current_layer);
        let transition = if switched {
            let kind = waypoint
                .get("via_type")
                .or_else(|| params.get("via_type"))
                .map_or(Ok("through"), |v| v.as_str().ok_or("via_type 需要字符串"))?;
            Some(Transition {
                from: current_layer.clone(),
                to: next_layer.clone(),
                kind: kind.into(),
            })
        } else {
            None
        };
        let point = target.point;
        visits.push((target, current_layer.clone(), false));
        if switched {
            visits.push((terminal(waypoint, objects)?, next_layer.clone(), false));
        }
        legs.push((from, point, current_layer.clone(), transition));
        from = point;
        current_layer = next_layer;
    }
    let ends_at_via = legs
        .last()
        .is_some_and(|(_, point, _, switched)| *point == end.point && switched.is_some());
    legs.push((from, end.point, current_layer.clone(), None));
    visits.push((end, current_layer.clone(), !ends_at_via));
    result["end_layer"] = json!(current_layer);
    Ok(Some(Itinerary { legs, visits }))
}

fn via_for_transition(
    d: &Document,
    working: &Value,
    at: Point,
    net: &str,
    params: &Value,
    clearance: i64,
    transition: &Transition,
) -> Result<Option<Value>, Vec<Value>> {
    let via = via_at(d, at, net, params, transition)
        .map_err(|message| vec![issue("VIA_RULE", message, None)])?;
    let coincident = working["objects"].as_array().unwrap().iter().filter(|o| {
        plated(o) && o["x"] == via["x"] && o["y"] == via["y"] && o["net"] == via["net"]
    });
    let existing = coincident
        .clone()
        .find(|o| on_layer(o, &transition.from) && on_layer(o, &transition.to));
    let Some(existing) = existing else {
        if let Some(other) = coincident.into_iter().find(|o| {
            via["layers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| on_layer(o, l.as_str().unwrap()))
        }) {
            return Err(vec![issue(
                "VIA_RULE",
                "换层位置已有重叠的孔，请选择其他位置",
                Some(other),
            )]);
        }
        let diagnostics = strategy::blockers(
            working,
            std::slice::from_ref(&via),
            &HashSet::new(),
            clearance,
        );
        return if diagnostics.is_empty() {
            Ok(Some(via))
        } else {
            Err(diagnostics)
        };
    };
    if existing["type"] == "via" {
        let rules = &d.file.data["rules"];
        let drill = existing["drill"].as_i64().unwrap_or(300_000);
        let diameter = existing["diameter"].as_i64().unwrap_or(600_000);
        if drill <= 0
            || drill < rules["min_drill"].as_i64().unwrap_or(0)
            || diameter <= drill
            || diameter < rules["min_via_diameter"].as_i64().unwrap_or(0)
            || i128::from(diameter) - i128::from(drill)
                < 2 * i128::from(rules["min_annular_ring"].as_i64().unwrap_or(0))
        {
            return Err(vec![issue(
                "VIA_RULE",
                "现有过孔不满足设计规则",
                Some(existing),
            )]);
        }
    }
    Ok(None)
}
struct Plan<'a> {
    itinerary: Itinerary<'a>,
    net: String,
    adopted: HashSet<String>,
    options: Options<'a>,
    policy: Option<engineering::width::Policy>,
    fixed_width: bool,
    power_or_ground: bool,
}
fn assign_nets(board: &mut Value, plan: &Plan<'_>) -> Result<Vec<Value>, String> {
    let mut assigned = Vec::new();
    for object in board["objects"].as_array_mut().ok_or("无效的板图")? {
        if object["id"]
            .as_str()
            .is_some_and(|id| plan.adopted.contains(id))
        {
            object["net"] = json!(plan.net);
            assigned.push(object.clone());
        }
    }
    Ok(assigned)
}
fn leg_dimensions(rules: &Value, plan: &Plan<'_>, layer: &str) -> Result<(i64, i64), Value> {
    let width = if plan.fixed_width {
        plan.options.width
    } else {
        default_width(rules, &plan.net, layer, plan.options.width)
    };
    let gap = plan.options.clearance.max(engineering::layer_rule(
        rules,
        &plan.net,
        layer,
        "clearance",
    ));
    if !engineering::allowed_layer(rules, &plan.net, layer) {
        return Err(issue(
            "ROUTING_LAYER",
            format!("网络 {} 不允许在 {layer} 走线", plan.net),
            None,
        ));
    }
    let max = engineering::layer_rule(rules, &plan.net, layer, "max_track_width");
    if width < engineering::layer_rule(rules, &plan.net, layer, "min_track_width") {
        return Err(issue(
            "NET_CLASS_WIDTH",
            "线宽低于当前网络和图层的下限",
            None,
        ));
    }
    if max > 0 && width > max {
        return Err(issue(
            "MAX_TRACK_WIDTH",
            "线宽超过当前网络和图层的上限",
            None,
        ));
    }

    Ok((width, gap))
}
fn append_tracks(
    d: &Document,
    working: &mut Value,
    points: &[Point],
    net: &str,
    layer: &str,
    width: i64,
    segments: &mut Vec<Value>,
) -> Result<(), String> {
    let mut additions = route_segments(&d.id, d.file.revision, points, net, layer, width);
    additions.retain(|a| {
        !working["objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| existing_track(o, a))
    });
    upsert(working, &additions)?;
    segments.extend(additions);
    Ok(())
}
struct Draft {
    working: Value,
    segments: Vec<Value>,
    points: Vec<Value>,
    moved: Vec<Value>,
}
enum LegSolution {
    Normal(strategy::RouteSolution),
    Tapered(neck::Candidate),
}
fn solve_leg(
    d: &Document,
    working: &Value,
    plan: &Plan<'_>,
    leg: &Leg,
    width: i64,
    gap: i64,
    preferred_extra: i64,
) -> Result<(LegSolution, bool), Vec<Value>> {
    let (start, end, layer, _) = leg;
    if preferred_extra > 0 {
        // A spacious detour is a preference, so it never moves other copper.
        // If it cannot be found, retry the requested mode at the hard rules.
        if let Some(solution) = strategy::preferred_walk(
            working,
            *start,
            *end,
            &plan.net,
            layer,
            width,
            gap,
            preferred_extra,
            plan.options.style,
            &plan.adopted,
        ) {
            return Ok((LegSolution::Normal(solution), false));
        }
    }
    let solve = |mode: &str| {
        strategy::solve(
            working,
            *start,
            *end,
            &plan.net,
            layer,
            width,
            gap,
            plan.options.style,
            mode,
            &plan.adopted,
        )
    };
    let mode = plan.options.mode;
    if plan.policy.is_none() {
        return solve(mode).map(|value| (LegSolution::Normal(value), preferred_extra > 0));
    }
    // Prefer a legal route at the selected width, including the requested
    // detour or shove, before making a narrower direct path. This keeps power
    // and other wide traces uniform when there is room to route around a gap.
    let mut issues = match solve(mode) {
        Ok(value) => return Ok((LegSolution::Normal(value), preferred_extra > 0)),
        Err(issues) => issues,
    };
    match neck::try_path(d, working, plan, leg, width, gap) {
        Ok(Some(candidate)) => return Ok((LegSolution::Tapered(candidate), preferred_extra > 0)),
        Ok(None) => {}
        Err(mut error) => {
            if let Some(problem) = issues
                .iter()
                .find(|d| d["code"] == "COPPER_CLEARANCE" && d["actual_nm"].is_number())
            {
                error["full_width_gap_nm"] = problem["actual_nm"].clone();
                error["required_gap_nm"] = problem["required_nm"].clone();
            }
            issues.insert(0, error);
        }
    }
    Err(issues)
}
fn record_preference(plan: &Plan<'_>, leg: &Leg, extra: i64, relaxed: bool, result: &mut Value) {
    if extra == 0 {
        return;
    }
    let (start, end, layer, _) = leg;
    let record = json!({"net":plan.net,"layer":layer,"from":point_record(start),
        "to":point_record(end),"preferred_extra_nm":extra});
    result["power_clearance_preferred"]
        .as_array_mut()
        .unwrap()
        .push(record.clone());
    if relaxed {
        result["power_clearance_relaxed"]
            .as_array_mut()
            .unwrap()
            .push(record);
    }
}
fn preferred_extra(plan: &Plan<'_>, width: i64) -> i64 {
    if plan.power_or_ground && plan.options.mode != "direct" {
        (width / 2).clamp(200_000, 500_000)
    } else {
        0
    }
}
impl Draft {
    fn build(
        &mut self,
        d: &Document,
        params: &Value,
        plan: &Plan<'_>,
        result: &mut Value,
    ) -> Result<bool, String> {
        let Self {
            working,
            segments,
            points,
            moved,
        } = self;
        let rules = &d.file.data["rules"];
        let clearance = plan.options.clearance;
        let mut any_path = false;
        for leg @ (start, end, layer, switched) in &plan.itinerary.legs {
            if start != end {
                let (width, gap) = match leg_dimensions(rules, plan, layer) {
                    Ok(v) => v,
                    Err(violation) => {
                        result["diagnostics"] = json!([violation]);
                        return Ok(false);
                    }
                };
                if points.is_empty() {
                    result["width"] = json!(width);
                    result["clearance"] = json!(gap);
                }
                let extra = preferred_extra(plan, width);
                let solution = match solve_leg(d, working, plan, leg, width, gap, extra) {
                    Ok((solution, relaxed)) => {
                        record_preference(plan, leg, extra, relaxed, result);
                        solution
                    }
                    Err(issues) => {
                        result["diagnostics"] = json!(issues);
                        return Ok(false);
                    }
                };
                let path = match solution {
                    LegSolution::Tapered(neck) => {
                        let mut coords = vec![*start];
                        for s in &neck.segments {
                            coords.push(xy(s, "x2", "y2")?);
                        }
                        let mut additions = neck.segments;
                        additions.retain(|s| {
                            !working["objects"]
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|o| existing_track(o, s))
                        });
                        upsert(working, &additions)?;
                        segments.extend(additions);
                        result["necks"].as_array_mut().unwrap().extend(neck.necks);
                        coords
                    }
                    LegSolution::Normal(solved) => {
                        upsert(working, &solved.moved_objects)?;
                        upsert_objects(moved, &solved.moved_objects);
                        append_tracks(
                            d,
                            working,
                            &solved.points,
                            &plan.net,
                            layer,
                            width,
                            segments,
                        )?;
                        solved.points
                    }
                };
                for point in path {
                    let record = point_record(&point);
                    if points.last() != Some(&record) {
                        points.push(record);
                    }
                }
                any_path = true;
            }
            if let Some(transition) = switched {
                let via = match via_for_transition(
                    d, working, *end, &plan.net, params, clearance, transition,
                ) {
                    Ok(via) => via,
                    Err(issues) => {
                        result["diagnostics"] = json!(issues);
                        return Ok(false);
                    }
                };
                if let Some(via) = via {
                    upsert(working, std::slice::from_ref(&via))?;
                    segments.push(via);
                }
                any_path = true;
            }
        }
        if !any_path {
            result["diagnostics"] = json!([issue("ZERO_LENGTH", "起点终点重合", None)]);
            return Ok(false);
        }
        Ok(true)
    }
}
fn draft(
    d: &Document,
    params: &Value,
    plan: &Plan<'_>,
    result: &mut Value,
) -> Result<Option<Value>, String> {
    let mut working = d.file.data.clone();
    let assigned = assign_nets(&mut working, plan)?;
    let clearance = plan.options.clearance;
    let assigned_issues = strategy::blockers(&working, &assigned, &plan.adopted, clearance);
    if !assigned_issues.is_empty() {
        result["diagnostics"] = json!(assigned_issues);
        return Ok(None);
    }
    let mut draft = Draft {
        working,
        segments: Vec::new(),
        points: Vec::new(),
        moved: Vec::new(),
    };
    if !draft.build(d, params, plan, result)? {
        return Ok(None);
    }
    let Draft {
        working,
        segments,
        points,
        moved,
    } = draft;
    let changed: Vec<_> = segments
        .iter()
        .chain(&moved)
        .cloned()
        .chain(assigned)
        .collect();
    let diagnostics = strategy::blockers(&working, &changed, &HashSet::new(), clearance);
    if !diagnostics.is_empty() {
        result["diagnostics"] = json!(diagnostics);
        return Ok(None);
    }
    geometry::check_storage("pcb", &working)?;
    if let Some(issue) = engineering::route_violation(&d.file.data, &working) {
        result["diagnostics"] = json!([issue]);
        return Ok(None);
    }
    result["points"] = json!(points);
    result["segments"] = json!(segments);
    result["moved_objects"] = json!(moved);
    result["routed"] = json!(true);
    Ok(Some(working))
}

fn choose_inherited<'a>(
    objects: &'a [Value],
    p: &Value,
    start: Terminal<'_>,
    layer: &str,
    net: &str,
) -> Result<&'a Value, Value> {
    let selected = p["inherit_id"].as_str().or_else(|| {
        start
            .direct
            .filter(|o| o["type"] == "track")
            .and_then(|o| o["id"].as_str())
    });
    let hits: Vec<_> = objects
        .iter()
        .filter(|o| {
            o["type"] == "track"
                && on_layer(o, layer)
                && at_terminal(o, start.point)
                && selected.is_none_or(|id| o["id"] == id)
                && (o["net"].as_str().unwrap_or_default().is_empty() || o["net"] == net)
        })
        .collect();
    let Some(&first) = hits.first() else {
        return Err(issue(
            "WIDTH_NOT_CONNECTED",
            "起点没有可继承的同层走线",
            None,
        ));
    };
    let width = |o: &Value| o["width"].as_i64().unwrap_or(250_000);
    if hits.iter().any(|o| width(o) != width(first)) {
        return Err(
            json!({"code":"WIDTH_AMBIGUOUS","severity":"error","message":"起点有多种线宽，请选择要继承的走线",
            "candidates":hits.iter().map(|o|json!({"id":o["id"],"width":width(o)})).collect::<Vec<_>>() }),
        );
    }
    Ok(first)
}

fn width_options<'a>(
    d: &Document,
    p: &'a Value,
) -> Result<(Options<'a>, &'a str, bool, bool), String> {
    let mut options = Options::read(&d.file.data, p)?;
    let source = p
        .get("width_source")
        .map_or(
            Some(if p.get("width").is_some() {
                "manual"
            } else {
                "rule"
            }),
            Value::as_str,
        )
        .filter(|v| matches!(*v, "rule" | "inherit" | "manual" | "smart"))
        .ok_or("未知线宽来源")?;
    let locked = p
        .get("width_locked")
        .map_or(Some(false), Value::as_bool)
        .ok_or("width_locked 必须为布尔值")?;
    if (locked || source == "manual") && p.get("width").is_none() {
        return Err("手动指定或锁定线宽时需要 width".into());
    }
    if p.get("inherit_id")
        .is_some_and(|id| id.as_str().is_none_or(str::is_empty))
    {
        return Err("继承走线 ID 必须为非空字符串".into());
    }
    let fixed_width = locked || matches!(source, "manual" | "inherit");
    if !locked && source != "manual" {
        options.width = 250_000.max(
            d.file.data["rules"]["min_track_width"]
                .as_i64()
                .unwrap_or(0),
        );
    }
    Ok((options, source, locked, fixed_width))
}
fn width_policy(
    d: &Document,
    source: &str,
    locked: bool,
) -> Result<Option<engineering::width::Policy>, String> {
    if source == "smart" && !locked {
        if d.kicad_source.is_some() {
            return Err("智能缩颈仅适用于原生 PCB 文档".into());
        }
        Ok(Some(engineering::width::Policy::read(
            &d.file.data["rules"],
        )?))
    } else {
        Ok(None)
    }
}
fn request_objects<'a>(d: &'a Document, p: &Value) -> Result<&'a [Value], String> {
    d.writable()?;
    if d.file.kind != "pcb" {
        return Err("布线需要可编辑的 PCB 文档".into());
    }
    let objects = d.file.data["objects"].as_array().ok_or("无效的板图")?;
    for field in ["style", "layer", "net", "mode"] {
        if p.get(field)
            .is_some_and(|v| v.as_str().is_none_or(|s| s.trim().is_empty()))
        {
            return Err(format!("{field} 应为非空字符串"));
        }
    }
    Ok(objects)
}
pub(super) fn request(d: &mut Document, p: &Value) -> Result<Value, String> {
    let objects = request_objects(d, p)?;
    let endpoints = [
        terminal(&p["start"], objects)?,
        terminal(&p["end"], objects)?,
    ];
    let for_inference = if p["waypoints"]
        .as_array()
        .is_some_and(|rows| !rows.is_empty())
    {
        [endpoints[0], endpoints[0]]
    } else {
        endpoints
    };
    let layer = p["layer"].as_str().map_or_else(
        || infer_layer(&d.file.data, &for_inference, objects, p["net"].as_str()),
        |name| actual_layer(&d.file.data, name),
    );
    let (mut options, source, locked, fixed_width) = width_options(d, p)?;
    let mut result = json!({"routed":false,"committed":false,"document_id":d.id,"revision":d.file.revision,
        "width":options.width,"width_source":source,"width_locked":locked,"necks":[],"layer":layer,"end_layer":layer,"points":[],"segments":[],"moved_objects":[],
        "clearance":options.clearance,"diagnostics":[],"net":null,"mode":options.mode,
        "power_clearance_preferred":[],"power_clearance_relaxed":[]});
    if !valid_layer(&d.file.data, &layer) {
        result["diagnostics"] = json!([issue("LAYER_MISMATCH", "请选择板上有效的铜层", None)]);
        return Ok(result);
    }
    let rules = &d.file.data["rules"];
    if options.width <= 0
        || options.width < rules["min_track_width"].as_i64().unwrap_or(0)
        || options.clearance < rules["clearance"].as_i64().unwrap_or(0)
        || options.clearance < 0
    {
        result["diagnostics"] = json!([issue("ROUTE_RULE", "线宽或间距小于文档规则", None)]);
        return Ok(result);
    }
    let Some(itinerary) = itinerary(&d.file.data, p, objects, endpoints, &layer, &mut result)?
    else {
        return Ok(result);
    };
    let (net, adopted) = match route_net(objects, &itinerary.visits, p["net"].as_str()) {
        Ok(pair) => pair,
        Err(diag) => {
            result["diagnostics"] = json!([diag]);
            return Ok(result);
        }
    };
    result["net"] = json!(net);
    let power_or_ground =
        d.kicad_source.is_none() && engineering::is_power_or_ground(&d.file.data, &net);
    if power_or_ground && p.get("mode").is_none() {
        options.mode = "walkaround";
        result["mode"] = json!(options.mode);
    }
    if source == "inherit" && !locked {
        match choose_inherited(objects, p, endpoints[0], &layer, &net) {
            Ok(track) => {
                options.width = track["width"].as_i64().unwrap_or(250_000);
                result["inherit_id"] = track["id"].clone();
                result["width"] = json!(options.width);
            }
            Err(diag) => {
                result["diagnostics"] = json!([diag]);
                return Ok(result);
            }
        }
    }
    let fixed_width = if p.get("target_ohm").is_some() {
        let z = impedance_target(&d.file.data, p, source, locked, &net, &layer)?;
        options.width = z["width_nm"].as_i64().unwrap();
        result["width"] = json!(options.width);
        result["impedance"] = z;
        true
    } else {
        fixed_width
    };
    let policy = width_policy(d, source, locked)?;
    let preview = options.preview;
    let plan = Plan {
        itinerary,
        net,
        adopted,
        options,
        policy,
        fixed_width,
        power_or_ground,
    };
    if let Some(working) = draft(d, p, &plan, &mut result)? {
        if !preview && working != d.file.data {
            let displaced = result["moved_objects"]
                .as_array()
                .is_some_and(|v| !v.is_empty());
            publish(d, working, displaced)?;
            result["revision"] = json!(d.file.revision);
            result["committed"] = json!(true);
        }
    }
    Ok(result)
}

fn impedance_target(
    data: &Value,
    p: &Value,
    source: &str,
    locked: bool,
    net: &str,
    layer: &str,
) -> Result<Value, String> {
    if p.get("negative_net").is_some() {
        return Err("差分阻抗需使用 board.route_pair".into());
    }
    if source != "rule" || locked || p.get("width").is_some() || p.get("waypoints").is_some() {
        return Err("阻抗布线只支持单层规则模式，不可另设线宽或途经点".into());
    }
    let mut params = p.clone();
    params["net"] = json!(net);
    params["layer"] = json!(layer);
    let z = engineering::impedance::solve(data, &params)?;
    if z["within_tolerance"] != true {
        return Err("无法在制造规则内满足阻抗目标".into());
    }
    Ok(z)
}
