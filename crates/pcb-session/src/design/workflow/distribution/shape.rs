//! Candidate polygons are rebuilt from real tracks or reachable lands. The
//! final fill (not its outline) must cover any replaced track end to end.
use super::{Method, Policy, Result, Step, editable, engineering, face, objects, span};
use clipper2_rust::{self as clip, EndType, FillRule, JoinType, Path64, Paths64, Point64};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use uuid::Uuid;

fn land_tree(data: &Value, s: &Step) -> Result<Paths64> {
    // Connect the nearest remaining terminal to the tree. Copper clipping
    // can still break this seed, so no connectivity is assumed here.
    let mut pads: Vec<_> = objects(data)
        .filter(|o| {
            o["net"] == s.net
                && matches!(o["type"].as_str(), Some("via" | "pad"))
                && crate::design::routing::on_layer(o, &s.layer)
        })
        .filter_map(|o| Some(Point64::new(o["x"].as_i64()?, o["y"].as_i64()?)))
        .take(257)
        .collect();
    if !(2..=256).contains(&pads.len()) {
        return Err("该层缺少两个可接入端点，或单层端点超过 256".into());
    }
    let mut distances = vec![(f64::INFINITY, Point64::new(0, 0)); pads.len()];
    let mut added = pads.pop().unwrap();
    distances.pop();
    let mut paths = vec![];
    while !pads.is_empty() {
        for (p, d) in pads.iter().zip(&mut distances) {
            let cost = ((p.x - added.x) as f64).hypot((p.y - added.y) as f64);
            if cost < d.0 {
                *d = (cost, added);
            }
        }
        let i = distances
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.0.total_cmp(&b.1.0))
            .unwrap()
            .0;
        added = pads.swap_remove(i);
        let (len, last) = distances.swap_remove(i);
        if len > 0. {
            paths.push(vec![last, added]);
        }
    }
    Ok(paths)
}

// When the full trunk clips a reference or fragments ground, retract the
// ends and try the free space on each side independently. Work in the
// segment's local basis so diagonal tracks and reversed ends behave alike.
fn shoulder(path: &Path64, width: i64, variant: u8) -> Result<Path64> {
    let (a, b) = (path[0], path[1]);
    let (dx, dy) = ((b.x - a.x) as f64, (b.y - a.y) as f64);
    let len = dx.hypot(dy);
    let w = width as f64;
    if len < 10. * w {
        return Err("主干太短，无法在两端留出连接空间".into());
    }
    let edge = if variant < 5 { 2. * w } else { 3. * w };
    let pos = |distance: f64, side: f64| {
        let offset = if variant % 2 == 1 { side } else { -side };
        Point64::new(
            a.x + ((dx * distance - dy * offset) / len).round() as i64,
            a.y + ((dy * distance + dx * offset) / len).round() as i64,
        )
    };
    let trim = 3. * w;
    Ok(vec![
        pos(trim, -w / 2.),
        pos(len - trim, -w / 2.),
        pos(len - trim, edge - w / 2.),
        pos(trim, edge - w / 2.),
    ])
}
fn contour(data: &Value, s: &Step, mut spans: Paths64, width: i64) -> Result<Path64> {
    if s.method == Method::Plane {
        return engineering::board_outline(data);
    }
    if spans.is_empty() {
        spans = land_tree(data, s)?;
    }
    if spans.len() > 4096 {
        return Err("单层主干超过 4096 段，请缩小供电范围".into());
    }
    spans.sort_by_key(|p| std::cmp::Reverse((p[1].x - p[0].x).abs() + (p[1].y - p[0].y).abs()));
    if s.variant >= 3 {
        return shoulder(spans.first().ok_or("没有可补强的主干")?, width, s.variant);
    }
    if s.variant == 2 {
        spans.truncate(1);
    }
    let half = match s.variant {
        1 => width * 2,
        2 => width * 3,
        _ => width,
    }
    .max(300_000);
    let buffered = clip::inflate_paths_64(
        &spans,
        half as f64,
        JoinType::Square,
        EndType::Square,
        2.,
        1_000.,
    );
    let merged = clip::union_subjects_64(&buffered, FillRule::NonZero);
    // Never bridge a hole in a ring of routed copper just to obtain a
    // single editable polygon. A local alternative is tried separately.
    if merged.iter().any(|p| clip::area(p) < 0.) {
        return Err("主干围成闭环，跳过可能覆盖内部空腔的轮廓".into());
    }
    let path = merged
        .into_iter()
        .max_by(|a, b| clip::area(a).total_cmp(&clip::area(b)))
        .ok_or("无法生成供电区域")?;
    Ok(clip::simplify_path(&path, 10_000., true))
}

fn full_width(o: &Value, fill: &Paths64) -> bool {
    let Some((line, width)) = span(o) else {
        return false;
    };
    // Compensate for chord error in round end caps. Refuse even a short
    // uncovered neck beside a keepout, pad or foreign track.
    let band = clip::inflate_paths_64(
        &vec![line],
        width as f64 / 2. + 1_000.,
        JoinType::Round,
        EndType::Round,
        2.,
        200.,
    );
    !band.is_empty() && clip::difference_64(&band, fill, FillRule::NonZero).is_empty()
}

// Only an unchanged, tool-generated reinforcement can be resized. Hand-drawn
// zones and replacements for removed tracks have different identities.
fn recipe_id(params: &Value, overlay: bool) -> String {
    let tag = if overlay {
        "supply_overlay"
    } else {
        "supply_fill"
    };
    Uuid::new_v5(
        &Uuid::NAMESPACE_OID,
        &serde_json::to_vec(&(tag, params)).unwrap(),
    )
    .to_string()
}
pub(super) fn managed(o: &Value) -> bool {
    if o["locked"] == true || o.get("thermal").is_some() || o.get("parent").is_some() {
        return false;
    }
    let params = json!({"net":o["net"],"layer":o["layer"],"priority":o["priority"],
        "remove_islands":o["remove_islands"],"clearance":o["clearance"],
        "min_thickness":o["min_thickness"],"points":o["points"]});
    o["id"] == recipe_id(&params, true)
}
fn resize(data: &Value, s: &Step, width: i64) -> Result<(Path64, String)> {
    let z = objects(data)
        .find(|o| engineering::is_plane(o) && face(o) == s.layer && o["net"] == s.net && managed(o))
        .ok_or("缺少可重构的供电补强区")?;
    let ring: Path64 = super::rows(&z["points"])
        .map(|q| {
            Ok(Point64::new(
                q[0].as_i64().ok_or("无效铜区")?,
                q[1].as_i64().ok_or("无效铜区")?,
            ))
        })
        .collect::<Result<_>>()?;
    let direction = if s.variant % 2 == 0 { -1. } else { 1. };
    let amount = direction * width as f64 / if s.variant < 9 { 4. } else { 2. };
    let mut paths = clip::inflate_paths_64(
        &vec![ring],
        amount,
        JoinType::Miter,
        EndType::Polygon,
        2.,
        1_000.,
    );
    if paths.len() != 1 {
        return Err("补强区偏移会产生空区域或分裂".into());
    }
    Ok((
        paths.remove(0),
        z["id"].as_str().ok_or("缺少供电区标识")?.to_owned(),
    ))
}
fn priority(data: &Value, layer: &str) -> Result<u64> {
    // Place below or level with every other supply and above background
    // ground. Equal-priority collisions are rejected by the native refill.
    let mut floor = 0;
    let mut ceiling = 65535;
    for z in objects(data).filter(|o| engineering::is_plane(o) && face(o) == layer) {
        let p = z["priority"].as_u64().unwrap_or(0);
        if engineering::is_ground(data, z["net"].as_str().unwrap_or_default()) {
            floor = floor.max(p.saturating_add(1));
        } else {
            ceiling = ceiling.min(p);
        }
    }
    if floor > ceiling {
        return Err("无可用的供电铜区优先级，保留已有区域".into());
    }
    Ok(floor.max(1).min(ceiling))
}

fn widen(
    data: &mut Value,
    s: &Step,
    width: i64,
    maximum: i64,
    is_source: impl Fn(&Value) -> bool,
) -> Result<Value> {
    let mut wider = width + width / if s.variant == 0 { 4 } else { 2 };
    if maximum > 0 {
        wider = wider.min(maximum);
    }
    if wider <= width || wider > 2_000_000_000 {
        return Err("主干已达线宽上限".into());
    }
    let mut count = 0;
    for o in data["objects"].as_array_mut().ok_or("缺少图元")? {
        if is_source(o) && o["width"] == width {
            o["width"] = json!(wider);
            count += 1;
        }
    }
    if count == 0 {
        return Err("没有可加宽的主干".into());
    }
    Ok(json!({"plan":s,"updated":count,"width_nm":wider}))
}

// Adjacent supplies must retain their actual copper. Even a legal new track
// could cut a narrow channel in another rail without disconnecting it.
pub(in crate::design::workflow) fn preserve(
    before: &Value,
    after: &Value,
    changes: &Value,
) -> Result<()> {
    let power = || super::rows(&changes["power"]);
    let zones: BTreeSet<_> = power()
        .filter_map(|op| op["previous_id"].as_str())
        .collect();
    for old in objects(before).filter(|o| {
        engineering::is_plane(o)
            && !engineering::is_ground(before, o["net"].as_str().unwrap_or_default())
            && !zones.contains(o["id"].as_str().unwrap_or_default())
    }) {
        let new = objects(after)
            .find(|o| o["id"] == old["id"])
            .ok_or("原铜区丢失")?;
        if old["filled_polygons"] != new["filled_polygons"]
            && !clip::difference_64(
                &super::super::copper::mesh(old),
                &super::super::copper::mesh(new),
                FillRule::NonZero,
            )
            .is_empty()
        {
            return Err("候选削减了其他既有铜区，已拒绝".into());
        }
    }
    let retained: BTreeSet<_> = objects(after).filter_map(|o| o["id"].as_str()).collect();
    for op in power().filter(|op| op["removed"].as_u64().unwrap_or_default() > 0) {
        let z = objects(after)
            .find(|o| o["id"] == op["zone_id"])
            .ok_or("补强区丢失")?;
        let paths = clip::union_subjects_64(&super::super::copper::mesh(z), FillRule::NonZero);
        if objects(before)
            .filter(|o| {
                o["type"] == "track"
                    && o["net"] == z["net"]
                    && face(o) == face(z)
                    && !retained.contains(o["id"].as_str().unwrap_or_default())
            })
            .any(|o| !full_width(o, &paths))
        {
            return Err("最终重铺未能完整覆盖原供电走线".into());
        }
    }
    Ok(())
}
pub(super) fn apply(data: &mut Value, s: &Step, policy: &Policy) -> Result<Value> {
    let ids: BTreeSet<_> = editable(data, &s.net, &s.layer).into_iter().collect();
    let is_source = |o: &Value| o["id"].as_str().is_some_and(|id| ids.contains(id));
    let lines: Vec<_> = objects(data)
        .filter(|o| is_source(o))
        .filter_map(span)
        .collect();
    let rule = |key| engineering::layer_rule(&data["rules"], &s.net, &s.layer, key);
    let minimum = rule("min_track_width").max(1);
    let width = lines
        .iter()
        .map(|(_, w)| *w)
        .max()
        .unwrap_or_else(|| rule("preferred_track_width").max(300_000))
        .max(minimum);
    if s.method == Method::WideTrace {
        let max = rule("max_track_width");
        return widen(data, s, width, max, is_source);
    }
    let (mut path, previous) = if s.variant >= 7 {
        let (p, key) = resize(data, s, width)?;
        (p, Some(key))
    } else {
        (
            contour(
                data,
                s,
                lines
                    .into_iter()
                    .filter_map(|(p, w)| (w == width || s.variant == 1).then_some(p))
                    .collect(),
                width,
            )?,
            None,
        )
    };
    if !clip::is_positive(&path) {
        path.reverse();
    }
    let priority = priority(data, &s.layer)?;
    let min_neck = policy
        .power_distribution
        .as_ref()
        .and_then(|s| s.min_neck_mm)
        .map_or(0, |v| (v * 1e6).ceil() as i64);
    let params = json!({"net":s.net,"layer":s.layer,"priority":priority,"remove_islands":true,
        "clearance":rule("clearance").max(150_000),"min_thickness":minimum.max(min_neck).max(150_000),
        "points":path.iter().map(|p|[p.x,p.y]).collect::<Vec<_>>()});
    let key = recipe_id(&params, s.method == Method::Hybrid);
    if let Some(old) = &previous {
        data["objects"]
            .as_array_mut()
            .ok_or("缺少铜区")?
            .retain(|o| o["id"] != *old);
    }
    if objects(data).any(|o| o["id"] == key) {
        return Err("供电区域已存在".into());
    }
    engineering::pour_with_id(data, &params, &key)?;
    let filled = |data: &Value| -> Result<Paths64> {
        let zone = objects(data)
            .find(|o| o["id"] == key)
            .ok_or("供电区域丢失")?;
        let paths = super::super::copper::mesh(zone);
        if paths.is_empty() {
            return Err("没有与目标电源连接的有效铜面".into());
        }
        Ok(clip::union_subjects_64(&paths, FillRule::NonZero))
    };
    let initial = filled(data)?;
    let mut removed = vec![];
    if s.method != Method::Hybrid {
        removed = objects(data)
            .filter(|o| is_source(o) && full_width(o, &initial))
            .cloned()
            .collect();
        if s.method == Method::LocalPour && removed.is_empty() {
            return Err("裁切后未能保留任一整段的原线宽，尝试保留走线".into());
        }
        let remove: BTreeSet<_> = removed.iter().filter_map(|o| o["id"].as_str()).collect();
        data["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|o| !o["id"].as_str().is_some_and(|id| remove.contains(id)));
        engineering::refill(data)?;
        let result = filled(data)?;
        if !removed.iter().all(|o| full_width(o, &result)) {
            return Err("重铺后产生窄颈，不能替代原走线".into());
        }
    }
    Ok(
        json!({"plan":s,"zone_id":key,"previous_id":previous,"updated":usize::from(previous.is_some()),"removed":removed.len(),"outline":params["points"],"min_thickness_nm":params["min_thickness"]}),
    )
}
