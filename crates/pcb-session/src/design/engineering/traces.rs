//! Bounded, transactional native routing tools. All spacing checks use the
//! same shape predicates as interactive routing. Nothing is ripped up implicitly.
use super::{
    Document, HashSet, Result, Value, allowed_layer, class_rule, connectivity, dim, end, geometry,
    id, items, json, layer, layer_rule, n, pair_clearance, positive, routing, rows, text, xy,
};
use crate::design::stackup;
type P = [i64; 2];

fn object<'a>(data: &'a Value, key: &str) -> Result<&'a Value> {
    rows(data)
        .find(|o| o["id"] == key)
        .ok_or_else(|| format!("未找到图元 {key}"))
}
pub(super) fn copper(data: &Value) -> Value {
    let mut board = json!({"layers":data["layers"],"rules":data["rules"],"edge_paths_nm":data["edge_paths_nm"],"objects":[]});
    for o in rows(data).filter(|o| o["type"] != "zone") {
        let mut item = o.clone();
        item["routing_clearance"] = json!(class_rule(
            &data["rules"],
            o["net"].as_str().unwrap_or_default(),
            "clearance"
        ));
        board["objects"].as_array_mut().unwrap().push(item);
    }
    board
}
pub(super) fn accept(data: &mut Value, changed: &[Value], removed: &HashSet<String>) -> Result<()> {
    let mut scene = copper(data);
    items(&mut scene)?.retain(|o| !removed.contains(o["id"].as_str().unwrap_or_default()));
    for o in changed {
        let net = text(o, "net")?;
        let gap = layer_rule(&data["rules"], net, layer(o), "clearance");
        if o["type"] == "track"
            && (xy(o) == end(o)
                || n(o, "width", 0) < layer_rule(&data["rules"], net, layer(o), "min_track_width"))
        {
            return Err("走线过短或不满足网络类线宽".into());
        }
        if let Some(e) =
            geometry::route_blockers(&scene, std::slice::from_ref(o), &HashSet::new(), gap).first()
        {
            return Err(e["message"].as_str().unwrap_or("路径不满足间距").to_owned());
        }
        let mut inserted = o.clone();
        inserted["routing_clearance"] = json!(gap);
        items(&mut scene)?.push(inserted);
    }
    let objects = items(data)?;
    objects.retain(|o| !removed.contains(o["id"].as_str().unwrap_or_default()));
    objects.extend_from_slice(changed);
    Ok(())
}
pub(super) fn track(a: P, b: P, net: &str, layer: &str, width: i64) -> Value {
    json!({"id":id(),"type":"track","x":a[0],"y":a[1],"x2":b[0],"y2":b[1],"net":net,"layer":layer,"width":width})
}
fn selected<'a>(data: &'a Value, p: &Value, kind: &str) -> Result<&'a Value> {
    let obj = object(data, text(p, "id")?)?;
    if obj["type"] != kind
        || obj["locked"] == true
        || obj.get("mid_x").is_some()
        || obj.get("pts").is_some()
    {
        return Err("请先选择未锁定的直线或过孔".into());
    }
    Ok(obj)
}
pub(super) fn safe_coords(data: &Value) -> Result<()> {
    for o in rows(data) {
        for key in ["x", "y", "x2", "y2"] {
            dim(o, key, 0)?;
        }
    }
    Ok(())
}
fn check_taps(data: &Value, o: &Value) -> Result<()> {
    let (a, b) = (xy(o), end(o));
    for other in rows(data).filter(|item| {
        item["id"] != o["id"]
            && item["net"] == o["net"]
            && routing::on_layer(item, layer(o))
            && matches!(item["type"].as_str(), Some("via" | "track" | "pad"))
    }) {
        for p in [
            xy(other),
            if other["type"] == "track" {
                end(other)
            } else {
                xy(other)
            },
        ] {
            if p == a || p == b {
                continue;
            }
            if (0..2).all(|i| (a[i].min(b[i])..=a[i].max(b[i])).contains(&p[i]))
                && i128::from(p[0] - a[0]) * i128::from(b[1] - a[1])
                    == i128::from(p[1] - a[1]) * i128::from(b[0] - a[0])
            {
                return Err("走线中间存在分支，请先在分支处分段".into());
            }
        }
    }
    Ok(())
}
pub(in crate::design) fn move_via(data: &mut Value, p: &Value) -> Result<Value> {
    safe_coords(data)?;
    let via = selected(data, p, "via")?;
    let old = xy(via);
    text(via, "net")?;
    let (x, y) = (old[0] + dim(p, "dx", 0)?, old[1] + dim(p, "dy", 0)?);
    if [x, y] == old {
        return Err("过孔位移为零".into());
    }
    let mut moved = via.clone();
    moved["x"] = json!(x);
    moved["y"] = json!(y);
    let mut changed = vec![moved];
    let mut removed = HashSet::from([text(via, "id")?.to_owned()]);
    let layers = stackup::names(data);
    let (first, last) = stackup::span(via, &layers).ok_or("过孔起止层无效")?;
    for o in rows(data).filter(|o| {
        o["net"] == via["net"]
            && o["id"] != via["id"]
            && layers[first..=last].iter().any(|l| routing::on_layer(o, l))
    }) {
        if o["type"] == "pad" && xy(o) == old {
            return Err("该过孔位于焊盘中心，无法安全平移".into());
        }
        if o["type"] != "track" || (xy(o) != old && end(o) != old) {
            continue;
        }
        if o["locked"] == true || o.get("mid_x").is_some() || o.get("pts").is_some() {
            return Err("过孔相连走线已锁定或为圆弧".into());
        }
        check_taps(data, o)?;
        removed.insert(text(o, "id")?.to_owned());
        let mut line = o.clone();
        let (kx, ky) = if xy(o) == old {
            ("x", "y")
        } else {
            ("x2", "y2")
        };
        line[kx] = json!(x);
        line[ky] = json!(y);
        if xy(&line) == end(&line) {
            return Err("位移会使相连走线长度变为零".into());
        }
        changed.push(line);
    }
    accept(data, &changed, &removed)?;
    Ok(json!({"moved_objects":changed,"linked_tracks":changed.len()-1}))
}

// Each bevel replaces 2r of orthogonal centreline with r√2. Round the
// *sum* of the rises once, then distribute the remainder by 1 nm per turn.
// Keeping the old square shape for requests without position_pct also
// preserves their exact lengths and segment counts.
fn tuning_shape(
    len: i64,
    extra: i64,
    pitch: i64,
    max_height: i64,
    beveled: bool,
) -> Result<(i64, i64, i64)> {
    let limit = 512.min((len / pitch - 1) / 2);
    for turns in 1..=limit {
        let radius = if beveled {
            // Avoid overlapping cuts at low amplitudes. Reduce the bevel if
            // necessary to stay within the specified height at this pitch.
            let room = 2 * max_height * turns - extra;
            let r = (pitch / 4).min(extra / (4 * turns)).min(
                (room as f64 / (4. * (2. - std::f64::consts::SQRT_2) * turns as f64)).floor()
                    as i64,
            );
            if r < 1 {
                continue;
            }
            r
        } else {
            0
        };
        let compensation = 4. * (2. - std::f64::consts::SQRT_2) * (radius * turns) as f64;
        let rise = ((extra as f64 + compensation) * 0.5).round() as i64;
        if rise / turns > 2 * radius && rise <= max_height * turns {
            return Ok((turns, radius, rise));
        }
    }
    Err("当前节距和幅度下没有足够的调长空间".into())
}

pub(super) fn tune(data: &mut Value, p: &Value) -> Result<Value> {
    safe_coords(data)?;
    let selected_track = selected(data, p, "track")?;
    check_taps(data, selected_track)?;
    let (from, to) = (xy(selected_track), end(selected_track));
    let axis = usize::from(from[0] == to[0]);
    if from[1 - axis] != to[1 - axis] || from == to {
        return Err("等长调节需要水平或垂直直线".into());
    }
    let len = (to[axis] - from[axis]).abs();
    let target = positive(p, "length", 0)?;
    let extra = target - len;
    if extra < 2 {
        return Err("目标线段长度必须大于原长".into());
    }
    let net = text(selected_track, "net")?;
    let width = positive(selected_track, "width", 250_000)?;
    let pitch = positive(p, "pitch", 750_000)?;
    let gap = layer_rule(&data["rules"], net, layer(selected_track), "clearance").max(n(
        &data["rules"],
        "same_net_clearance",
        0,
    ));
    if pitch < width + gap {
        return Err("蛇形线节距不足，请增加节距".into());
    }
    let max_height = positive(p, "amplitude", 2_000_000)?;
    let position = p
        .get("position_pct")
        .map(|value| {
            value
                .as_i64()
                .filter(|v| (0..=100).contains(v))
                .ok_or("蛇形位置须为 0 至 100 之间的整数")
        })
        .transpose()?;
    let (turns, bevel, mut rise) = tuning_shape(len, extra, pitch, max_height, position.is_some())?;
    let movable = len - (2 * turns + 1) * pitch;
    let start = pitch + movable * position.unwrap_or(50) / 100;
    if p.get("side")
        .is_some_and(|s| !matches!(s.as_i64(), Some(1 | -1)))
    {
        return Err("伸展方向须为 1 或 -1".into());
    }
    let along = (to[axis] - from[axis]).signum();
    let side = if p["side"] == -1 { -1 } else { 1 };
    let at = |d: i64, h: i64| {
        let mut pt = from;
        pt[axis] += d * along;
        pt[1 - axis] += h * side;
        pt
    };
    let mut points = vec![from];
    for i in 0..turns {
        let u = start + 2 * i * pitch;
        let amp = rise / (turns - i);
        rise -= amp;
        if bevel == 0 {
            points.extend([at(u, 0), at(u, amp), at(u + pitch, amp), at(u + pitch, 0)]);
        } else {
            points.extend([
                at(u - bevel, 0),
                at(u, bevel),
                at(u, amp - bevel),
                at(u + bevel, amp),
                at(u + pitch - bevel, amp),
                at(u + pitch, amp - bevel),
                at(u + pitch, bevel),
                at(u + pitch + bevel, 0),
            ]);
        }
    }
    points.push(to);
    if points
        .iter()
        .flatten()
        .any(|v| v.unsigned_abs() > 2_000_000_000)
    {
        return Err("蛇形线超出坐标范围".into());
    }
    let (changed, actual) = apply_tuning(
        data,
        selected_track,
        net,
        width,
        &points,
        position.is_some(),
    )?;
    accept(data, &changed, &HashSet::from([text(p, "id")?.to_owned()]))?;
    Ok(
        json!({"segments":changed,"length_nm":actual,"turns":turns,"position_pct":position.unwrap_or(50),
        "bevel_nm":bevel,"error_nm":actual-target}),
    )
}

fn apply_tuning(
    data: &Value,
    selected_track: &Value,
    net: &str,
    width: i64,
    points: &[P],
    check_folds: bool,
) -> Result<(Vec<Value>, i64)> {
    let mut changed: Vec<_> = points
        .windows(2)
        .map(|leg| {
            track(
                leg[0],
                leg[1],
                net,
                selected_track["layer"].as_str().unwrap_or("Top Layer"),
                width,
            )
        })
        .collect();
    // Preserve length tuning across subsequent automatic cleanup passes.
    for segment in &mut changed {
        segment["tuned"] = Value::Bool(true);
    }
    changed[0]["id"] = selected_track["id"].clone();
    let actual = changed
        .iter()
        .map(super::width::length)
        .sum::<f64>()
        .round() as i64;
    if check_folds {
        // Overlapping an existing same-net run would bypass the extra
        // copper. Test the folds, excluding only the two original leads.
        let nearby = json!({"objects":rows(data)
            .filter(|o|o["net"]==net && o["id"]!=selected_track["id"] &&
                matches!(o["type"].as_str(),Some("pad"|"via"|"track")))
            .map(|o|{let mut v=o.clone(); v["net"]=Value::Null;v}).collect::<Vec<_>>()});
        if !geometry::route_check(
            &nearby,
            &HashSet::new(),
            n(&data["rules"], "same_net_clearance", 0),
        )(&changed[1..changed.len() - 1])
        {
            return Err("蛇形折返侵入同网铜箔，请调整蛇形位置或方向".into());
        }
    }
    Ok((changed, actual))
}

pub(super) fn pair_dimensions(
    rules: &Value,
    p: &Value,
    positive_net: &str,
    negative_net: &str,
    face: &str,
) -> Result<(i64, i64)> {
    let nets = [positive_net, negative_net];
    let mut min = 1;
    let mut max = i64::MAX;
    let mut preferred = 0;
    for net in nets {
        if !allowed_layer(rules, net, face) {
            return Err(format!("网络 {net} 不允许在 {face} 走线"));
        }
        let rule = |key| layer_rule(rules, net, face, key);
        min = min.max(rule("min_track_width"));
        let ceiling = rule("max_track_width");
        if ceiling > 0 {
            max = max.min(ceiling);
        }
        preferred = preferred.max(rule("preferred_track_width"));
    }
    if min > max {
        return Err("两个网络的线宽规则没有交集".into());
    }
    let default = if preferred > 0 { preferred } else { 200_000 };
    let width = positive(p, "width", default.clamp(min, max))?;
    if !(min..=max).contains(&width) {
        return Err("差分线宽超出两个网络的共同范围".into());
    }
    let minimum = pair_clearance(rules, positive_net, "track", negative_net, "track", face);
    let maximum = rules["differential_pairs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|pair| {
            (pair["positive"] == positive_net && pair["negative"] == negative_net)
                || (pair["negative"] == positive_net && pair["positive"] == negative_net)
        })
        .and_then(|pair| pair["max_gap"].as_i64())
        .unwrap_or(i64::MAX);
    if maximum < minimum.max(1) {
        return Err("差分间距与铜间距规则冲突".into());
    }
    let gap = positive(p, "gap", 200_000.clamp(minimum, maximum))?;
    if !(minimum..=maximum).contains(&gap) {
        return Err("差分间距超出规则允许范围".into());
    }
    Ok((width, gap))
}

pub(super) fn pair_layer(data: &Value, p: &Value, pads: &[&Value]) -> Result<String> {
    let selected = p
        .get("layer")
        .map(|_| text(p, "layer").map(geometry::layer_name))
        .transpose()?;
    stackup::names(data)
        .into_iter()
        .find(|l| {
            selected.is_none_or(|v| v == l)
                && pads.iter().all(|o| {
                    o["type"] == "pad"
                        && routing::on_layer(o, l)
                        && allowed_layer(&data["rules"], o["net"].as_str().unwrap_or(""), l)
                })
        })
        .ok_or_else(|| "差分焊盘没有共用的可布线铜层".into())
}

pub(super) fn pair(data: &mut Value, p: &Value) -> Result<Value> {
    safe_coords(data)?;
    let ids = p["ids"]
        .as_array()
        .filter(|v| v.len() == 4)
        .ok_or("请选择正极起止、负极起止四个焊盘")?;
    let pads: Vec<_> = ids
        .iter()
        .map(|v| object(data, v.as_str().ok_or("焊盘 ID 无效")?))
        .collect::<Result<_>>()?;
    let face = pair_layer(data, p, &pads)?;
    let raw = routing::actual_layer(data, &face);
    let net_a = text(pads[0], "net")?;
    let net_b = text(pads[2], "net")?;
    if net_a == net_b || pads[1]["net"] != net_a || pads[3]["net"] != net_b {
        return Err("每对焊盘需要同网，正负极网络必须不同".into());
    }
    let (width, gap) = pair_dimensions(&data["rules"], p, net_a, net_b, &face)?;
    let (pos_from, pos_to, neg_from, neg_to) = (xy(pads[0]), xy(pads[1]), xy(pads[2]), xy(pads[3]));
    let axis = usize::from(pos_from[0] == pos_to[0]);
    let cross_axis = 1 - axis;
    let len = (pos_to[axis] - pos_from[axis]).abs();
    if pos_from[cross_axis] != pos_to[cross_axis]
        || neg_from[cross_axis] != neg_to[cross_axis]
        || pos_from[axis] != neg_from[axis]
        || pos_to[axis] != neg_to[axis]
        || len == 0
    {
        return Err("请选取两对平行且两端对齐的焊盘".into());
    }
    let room = (neg_from[cross_axis] - pos_from[cross_axis]).abs() - width - gap;
    if room < 0 || room % 2 != 0 {
        return Err("焊盘间距无法容纳所需的差分线宽及间距".into());
    }
    let offset = room / 2;
    let lead = pads
        .iter()
        .map(|o| {
            if o["shape"] == "polygon" {
                super::fanout::extent(o, axis)
            } else {
                n(o, "w", 0).max(n(o, "h", 0)) / 2
            }
        })
        .max()
        .unwrap_or_default()
        + gap;
    if offset > 0 && 2 * (lead + offset) >= len {
        return Err("端部扇出空间不足".into());
    }
    let mut paths = vec![];
    for (start, stop, net, dir) in [(pos_from, pos_to, net_a, 1), (neg_from, neg_to, net_b, -1)] {
        let at = |distance: i64, shift: i64| {
            let mut p = start;
            p[axis] += distance * (pos_to[axis] - pos_from[axis]).signum();
            p[cross_axis] += shift * dir * (neg_from[cross_axis] - pos_from[cross_axis]).signum();
            p
        };
        let mut pts = vec![start];
        if offset > 0 {
            pts.extend([
                at(lead, 0),
                at(lead + offset, offset),
                at(len - lead - offset, offset),
                at(len - lead, 0),
            ]);
        }
        pts.push(stop);
        paths.extend(pts.windows(2).map(|s| track(s[0], s[1], net, &raw, width)));
    }
    // A legal centreline can still fail the clearance matrix or channel
    // protection. Keep the original board for the fanout/detour fallback.
    let scene = copper(data);
    let mut candidate = scene.clone();
    accept(&mut candidate, &paths, &HashSet::new())?;
    super::guard_route(&scene, &candidate)?;
    items(data)?.extend_from_slice(&paths);
    Ok(json!({"segments":paths,"skew_nm":0,"gap":gap}))
}

pub(super) fn stitch(data: &mut Value, p: &Value) -> Result<Value> {
    let net = text(p, "net")?;
    let (diameter, drill, pitch) = (
        positive(p, "diameter", 600_000)?,
        positive(p, "drill", 300_000)?,
        positive(p, "pitch", 2_500_000)?,
    );
    let rules = &data["rules"];
    let param = |name, default| {
        p.get(name).map_or(Ok(default), |v| {
            v.as_str().ok_or("请选择有效的过孔类型和层对")
        })
    };
    let kind = param("via_type", "through")?;
    if kind != "through" && (p.get("layer").is_none() || p.get("end_layer").is_none()) {
        return Err("非通孔缝合须指定起止层".into());
    }
    let mut template = routing::via_template(
        data,
        param("layer", "F.Cu")?,
        param("end_layer", "B.Cu")?,
        kind,
    )?;
    template["net"] = json!(net);
    template["diameter"] = json!(diameter);
    template["drill"] = json!(drill);
    let gap = template["layers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .map(|l| layer_rule(rules, net, l, "clearance"))
        .max()
        .unwrap_or_default();
    if diameter <= drill
        || pitch < diameter.saturating_add(gap)
        || pitch < drill.saturating_add(n(rules, "hole_clearance", 0))
        || diameter < n(rules, "min_via_diameter", 0)
        || drill < n(rules, "min_drill", 0)
        || diameter - drill < n(rules, "min_annular_ring", 0).saturating_mul(2)
    {
        return Err("过孔尺寸、节距或环宽不符合规则".into());
    }
    let base = rows(data)
        .find(|o| o["type"] == "outline")
        .ok_or("请先定义板框")?;
    let (w, h) = (
        positive(p, "w", n(base, "w", 0))?,
        positive(p, "h", n(base, "h", 0))?,
    );
    let (cx, cy) = (dim(p, "x", n(base, "x", 0))?, dim(p, "y", n(base, "y", 0))?);
    let (nx, ny) = (w / pitch, h / pitch);
    if nx > 2048 || ny > 2048 || (nx + 1) * (ny + 1) > 4096 {
        return Err("每次最多预览 4096 个候选点，请增大节距".into());
    }
    let mut scene = copper(data);
    for item in items(&mut scene)? {
        if item["type"] == "via" || item["type"] == "pad" {
            item["net"] = Value::Null;
        }
    }
    let ignored = HashSet::new();
    let check = geometry::route_check(&scene, &ignored, gap);
    let border = json!({"layers":data["layers"],"objects":[base]});
    let inside = geometry::route_check(&border, &ignored, 0);
    let margin = n(rules, "board_edge_clearance", 0);
    let mut vias = vec![];
    for i in 0..=nx {
        for j in 0..=ny {
            let mut via = template.clone();
            via["id"] = json!(id());
            via["x"] = json!(cx + i * pitch - nx * pitch / 2);
            via["y"] = json!(cy + j * pitch - ny * pitch / 2);
            let mut envelope = via.clone();
            envelope["diameter"] = json!(diameter.saturating_add(margin.saturating_mul(2)));
            if inside(&[envelope]) && check(std::slice::from_ref(&via)) {
                vias.push(via);
            }
        }
    }
    if vias.is_empty() {
        return Err("无满足间距的过孔位置".into());
    }
    items(data)?.extend(vias.iter().cloned());
    let candidates = usize::try_from((nx + 1) * (ny + 1)).map_err(|_| "候选点数量无效")?;
    Ok(json!({"placed":vias.len(),"skipped":candidates - vias.len(),"vias":vias}))
}

pub(super) fn automatic(doc: &Document, data: &mut Value, p: &Value) -> Result<Value> {
    let report = connectivity::inspect(data);
    let mut failed = vec![];
    let mut added = vec![];
    let mut power_clearance_preferred = vec![];
    let mut power_clearance_relaxed = vec![];
    let limit = positive(p, "limit", 64)?.min(128) as usize;
    let mut local = doc.preview_copy();
    let mut scene = copper(data);
    let mut targets: Vec<_> = report["airwires"]
        .as_array()
        .ok_or("缺少飞线")?
        .iter()
        .filter(|w| p["nets"].as_array().is_none_or(|ns| ns.contains(&w["net"])))
        .collect();
    if (p.get("nets").is_none() && p["power_first"] != false) || p["power_first"] == true {
        targets.sort_by_key(|w| {
            super::optimize::route_priority(data, w["net"].as_str().unwrap_or(""))
        });
    }
    let mut count = 0;
    for wire in targets.into_iter().take(limit) {
        count += 1;
        let from = &wire["from"];
        let to = &wire["to"];
        let net = text(wire, "net")?;
        if [from, to]
            .iter()
            .any(|o| !super::constraints::automatic_layer(data, net, layer(o)))
        {
            failed.push(json!({"net":net,"reason":{"message":"端点所在层未启用自动布线，请检查铜层用途及允许层"}}));
            continue;
        }
        let mut args = json!({"start":{"x":from["x"],"y":from["y"]},"end":{"x":to["x"],"y":to["y"]},"net":wire["net"],"layer":from["layer"],"mode":"walkaround","preview":true});
        for key in ["width", "via_diameter", "via_drill"] {
            if let Some(v) = p.get(key) {
                args[key] = v.clone();
            }
        }
        if layer(from) != layer(to) {
            let a = xy(from);
            let b = xy(to);
            // Widen first to preserve truncation towards zero without overflowing i64.
            let middle = |i: usize| ((i128::from(a[i]) + i128::from(b[i])) / 2) as i64;
            args["waypoints"] = json!([{"x":middle(0),"y":middle(1),"layer":to["layer"]}]);
        }
        let result = routing::request(&mut local, &args)?;
        if result["routed"] == true {
            let lines = result["segments"].as_array().ok_or("布线器返回空结果")?;
            let gap = class_rule(&data["rules"], text(wire, "net")?, "clearance");
            if let Some(issue) =
                geometry::route_blockers(&scene, lines, &HashSet::new(), gap).first()
            {
                failed.push(json!({"net":wire["net"],"reason":issue}));
                continue;
            }
            if let Some(preferred) = result["power_clearance_preferred"].as_array() {
                power_clearance_preferred.extend(preferred.iter().cloned());
            }
            if let Some(relaxed) = result["power_clearance_relaxed"].as_array() {
                power_clearance_relaxed.extend(relaxed.iter().cloned());
            }
            for line in lines {
                let mut checked = line.clone();
                checked["routing_clearance"] = json!(gap);
                items(&mut scene)?.push(checked);
                items(&mut local.file.data)?.push(line.clone());
                added.push(line.clone());
            }
        } else {
            failed.push(json!({"net":wire["net"],"reason":result["diagnostics"][0]}));
        }
    }
    *data = local.file.data;
    Ok(
        json!({"attempted":count,"connected":count-failed.len(),"failed":failed,"segments":added,
        "power_clearance_preferred":power_clearance_preferred,"power_clearance_relaxed":power_clearance_relaxed}),
    )
}
