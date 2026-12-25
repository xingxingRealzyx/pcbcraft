//! Refill from source primitives on every board transaction. Filled triangles
//! have no holes, so rendering, connectivity and Gerber see the same regions.
mod drops;
mod relief;
use super::{
    Result, connectivity, dim, geometry, id, items, layer, layer_rule, n, positive, routing, rows,
    text,
};
use clipper2_rust::{self as clip, EndType, FillRule, JoinType, Path64, Paths64, Point64 as Pt};
use serde_json::{Value, json};
use std::collections::HashSet;

// The inclusive clipper test also treats disjoint collinear segments as
// intersecting. A notched reference plane can have several such edges.
fn intersects(a: Pt, b: Pt, c: Pt, d: Pt) -> bool {
    a.x.min(b.x) <= c.x.max(d.x)
        && c.x.min(d.x) <= a.x.max(b.x)
        && a.y.min(b.y) <= c.y.max(d.y)
        && c.y.min(d.y) <= a.y.max(b.y)
        && clip::segments_intersect(a, b, c, d, true)
}

fn ring(points: &Value) -> Result<Path64> {
    let mut path = Vec::new();
    for p in points.as_array().ok_or("轮廓需要点数组")? {
        let pos = |i: usize| {
            p[i].as_i64()
                .filter(|v| v.unsigned_abs() <= 2_000_000_000)
                .ok_or("板框坐标必须为 ±2m 内整数纳米")
        };
        path.push(Pt::new(pos(0)?, pos(1)?));
    }
    if path.first() == path.last() {
        path.pop();
    }
    if !(3..=4096).contains(&path.len()) || clip::area(&path) == 0. {
        return Err("轮廓需要 3 至 4096 个非共线顶点".into());
    }
    for i in 0..path.len() {
        let next = (i + 1) % path.len();
        for j in i + 1..path.len() {
            let after = (j + 1) % path.len();
            if path[i] == path[j]
                || (j != next
                    && after != i
                    && intersects(path[i], path[next], path[j], path[after]))
            {
                return Err("轮廓交叉或包含重复的顶点".into());
            }
        }
    }
    if !clip::is_positive(&path) {
        path.reverse();
    }
    Ok(path)
}
fn vertices(path: &Path64) -> Value {
    Value::Array(path.iter().map(|p| json!([p.x, p.y])).collect())
}
fn shape(object: &Value) -> Result<Path64> {
    if let Some(points) = object.get("points") {
        return ring(points);
    }
    let (x, y) = (dim(object, "x", 0)?, dim(object, "y", 0)?);
    let (half_width, half_height) = (positive(object, "w", 0)? / 2, positive(object, "h", 0)? / 2);
    let radius = dim(object, "radius", 0)?;
    if radius < 0 || radius > half_width.min(half_height) || half_width == 0 || half_height == 0 {
        return Err("圆角半径不能超过短边的一半".into());
    }
    let mut result = vec![];
    for ((cx, cy), angle) in [
        (half_width - radius, half_height - radius),
        (radius - half_width, half_height - radius),
        (radius - half_width, radius - half_height),
        (half_width - radius, radius - half_height),
    ]
    .into_iter()
    .zip([0, 90, 180, 270])
    {
        for step in 0..=if radius == 0 { 0 } else { 15 } {
            let (u, v) = geometry::rotate((i128::from(radius), 0), angle + step * 6);
            let (u, v) = geometry::rotate(
                (u + i128::from(cx), v + i128::from(cy)),
                n(object, "rotation", 0),
            );
            result.push(Pt::new(x + u as i64, y + v as i64));
        }
    }
    result.dedup();
    ring(&vertices(&result))
}
pub(super) fn board(data: &Value) -> Result<Path64> {
    let mut found = rows(data).filter(|o| o["type"] == "outline");
    let o = found.next().ok_or("请先定义封闭板框")?;
    if found.next().is_some() {
        return Err("重铺需要单个封闭板框，请合并分段板框".into());
    }
    shape(o)
}
fn bounds(path: &Path64) -> [i64; 4] {
    path.iter().fold(
        [i64::MAX, i64::MAX, i64::MIN, i64::MIN],
        |[a, b, c, d], p| [a.min(p.x), b.min(p.y), c.max(p.x), d.max(p.y)],
    )
}
pub(super) fn outline(data: &mut Value, p: &Value) -> Result<Value> {
    let path = shape(p)?;
    let [left, bottom, right, top] = bounds(&path);
    let xs = items(data)?;
    let previous: Vec<_> = xs.iter().filter(|o| o["type"] == "outline").collect();
    if previous.len() > 1 || previous.first().is_some_and(|o| o["locked"] == true) {
        return Err("板框已锁定或由多个图元组成，不能整体替换".into());
    }
    let key = previous
        .first()
        .map_or_else(|| json!(id()), |o| o["id"].clone());
    let obj = json!({"id":key,"type":"outline","layer":"Board Outline","name":"Board","x":(left+right)/2,"y":(bottom+top)/2,"w":right-left,"h":top-bottom,"width":50000,"points":vertices(&path)});
    xs.retain(|o| o["type"] != "outline");
    xs.push(obj.clone());
    Ok(json!({"object":obj,"area_mm2":clip::area(&path)/1e12}))
}
pub(in crate::design) use drops::generated as is_teardrop;
pub(in crate::design) fn is_plane(o: &Value) -> bool {
    o["type"] == "zone" && !drops::generated(o)
}

fn priority(z: &Value) -> Result<u16> {
    z.get("priority").map_or(Ok(0), |v| {
        v.as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .ok_or_else(|| "priority 应为 0 至 65535 的整数".into())
    })
}

fn settings(zone: &mut Value, p: &Value) -> Result<()> {
    if zone["locked"] == true
        && [
            "remove_islands",
            "thermal",
            "priority",
            "clearance",
            "min_thickness",
        ]
        .iter()
        .any(|k| p.get(k).is_some())
    {
        return Err("覆铜区域已锁定，请先解锁".into());
    }
    if p.get("zone_id").is_some() {
        for key in ["clearance", "min_thickness"] {
            if p.get(key).is_some() {
                zone[key] = json!(positive(p, key, 0)?);
            }
        }
    }
    if let Some(v) = p.get("remove_islands") {
        zone["remove_islands"] = json!(v.as_bool().ok_or("remove_islands 必须是布尔值")?);
    }
    if p.get("priority").is_some() {
        zone["priority"] = json!(priority(p)?);
    }
    if let Some(v) = p.get("thermal") {
        zone["thermal"] = relief::normalize(v)?;
    }
    Ok(())
}

fn summary(zone: &Value, geometry: bool) -> Value {
    let mut result = json!({"id":zone["id"], "priority":n(zone,"priority",0),
        "remove_islands":zone["remove_islands"],"removed_islands":zone["removed_islands"],
        "area_mm2":zone["area_mm2"],"triangles":zone["filled_polygons"].as_array().map_or(0,Vec::len),
        "thermal":zone["thermal"],"thermal_targets": n(zone, "thermal_targets",0),
        "thermal_spokes": n(zone,"thermal_spokes",0),"thermal_deficits":zone.get("thermal_deficits").cloned().unwrap_or(json!([]))});
    if geometry {
        result["object"] = zone.clone();
    }
    result
}

pub(super) fn pour(data: &mut Value, p: &Value) -> Result<Value> {
    pour_with_id(data, p, &id())
}

// A trial must reconstitute exactly the same zone IDs on checkpoint replay.
pub(in crate::design) fn pour_with_id(data: &mut Value, p: &Value, key: &str) -> Result<Value> {
    let geometry = p["preview"] == true && p["include_geometry"] == true;
    let target = p.get("zone_id").map(|_| text(p, "zone_id")).transpose()?;
    if p.get("net").is_none() {
        if let Some(thermal) = p.get("thermal") {
            relief::validate_exceptions(thermal, data)?;
        }
        let selected = |o: &Value| is_plane(o) && target.is_none_or(|id| o["id"] == id);
        if !rows(data).any(selected) {
            return Err("没有可重铺的区域".into());
        }
        for zone in items(data)?.iter_mut().filter(|o| selected(o)) {
            settings(zone, p)?;
        }
        refill(data)?;
        if let Some(id) = target {
            let mut status = summary(
                rows(data).find(|o| o["id"] == id).ok_or("重铺失败")?,
                geometry,
            );
            status["refilled"] = json!(true);
            return Ok(status);
        }
        let zones: Vec<_> = rows(data).filter(|o| is_plane(o)).collect();
        let removed: u64 = zones
            .iter()
            .filter_map(|o| o["removed_islands"].as_u64())
            .sum();
        let mut status = json!({"refilled":true,"removed_islands":removed,
            "zones":zones.iter().map(|z|summary(z,false)).collect::<Vec<_>>()});
        if geometry {
            status["objects"] = json!(zones);
        }
        return Ok(status);
    }
    if target.is_some() {
        return Err("新增覆铜使用 net，更新已有覆铜请只指定 zone_id".into());
    }
    let net = text(p, "net")?;
    if let Some(thermal) = p.get("thermal") {
        relief::validate_exceptions(thermal, data)?;
    }
    if !routing::valid_layer(data, layer(p)) {
        return Err("请选择板上有效铜层".into());
    }
    let face = routing::actual_layer(data, layer(p));
    let area = p.get("points").map_or_else(|| board(data), ring)?;
    let [left, bottom, right, top] = bounds(&area);
    let clearance = positive(
        p,
        "clearance",
        layer_rule(&data["rules"], net, layer(p), "clearance").max(200_000),
    )?;
    let mut zone = json!({"type":"zone","id":key,"net":net,"x":(left+right)/2,"y":(bottom+top)/2,"layer":face,
        "clearance":clearance,"remove_islands":false,"points":vertices(&area),"min_thickness":positive(p,"min_thickness",150_000)?});
    settings(&mut zone, p)?;
    items(data)?.push(zone);
    refill(data)?;
    let zone = rows(data).find(|o| o["id"] == key).ok_or("重铺失败")?;
    if zone["filled_polygons"].as_array().is_none_or(Vec::is_empty) && zone["removed_islands"] == 0
    {
        return Err("无可用填充区域，请检查板框、优先级与间距".into());
    }
    Ok(summary(zone, geometry))
}

fn offset(paths: &Paths64, amount: i64, end: EndType) -> Paths64 {
    clip::inflate_paths_64(paths, amount as f64, JoinType::Round, end, 2., 500.)
}
pub(super) fn land_profile(o: &Value, here: Pt) -> Result<(Path64, i64, EndType)> {
    if o.get("contours").is_some() || o.get("points").is_some() {
        return Err("自定义焊盘须先转换为支持的几何才能重铺".into());
    }
    if o["shape"] == "polygon" {
        let mut path: Path64 = geometry::pad_polygon(o)
            .ok_or("多边形焊盘缺少有效铜轮廓")?
            .into_iter()
            .map(|[x, y]| Pt::new(x, y))
            .collect();
        if clip::area(&path) < 0. {
            path.reverse();
        }
        return Ok((path, 0, EndType::Polygon));
    }
    let (width, height) = (positive(o, "w", 1_800_000)?, positive(o, "h", 650_000)?);
    let radius = match o["shape"].as_str().unwrap_or("rect") {
        "round" | "circle" if width == height => width / 2,
        "oval" | "oblong" => width.min(height) / 2,
        "roundrect" => {
            let r = dim(o, "roundrect_rratio", 250_000)?;
            if !(0..=500_000).contains(&r) {
                return Err("圆角半径比例超出 0..500000 ppm".into());
            }
            (width.min(height) * r + 500_000) / 1_000_000
        }
        "rect" | "rectangle" => 0,
        _ => return Err("焊盘尺寸与形状不匹配".into()),
    };
    let (dx, dy) = ((width / 2 - radius).max(0), (height / 2 - radius).max(0));
    let at = |x: i64, y: i64| {
        let (x, y) = geometry::rotate((i128::from(x), i128::from(y)), n(o, "rotation", 0));
        Pt::new(here.x + x as i64, here.y + y as i64)
    };
    if dx == 0 || dy == 0 {
        let mut axis = vec![at(-dx, -dy), at(dx, dy)];
        axis.dedup();
        return Ok((axis, radius, EndType::Round));
    }
    Ok((
        vec![at(-dx, -dy), at(dx, -dy), at(dx, dy), at(-dx, dy)],
        radius,
        EndType::Polygon,
    ))
}
fn obstacle(o: &Value, gap: i64) -> Result<Paths64> {
    let x = dim(o, "x", 0)?;
    let y = dim(o, "y", 0)?;
    let here = Pt::new(x, y);
    let clearance = gap + 2000; // Round-join approximation and integer conversion margin.
    let (path, radius, cap) = match o["type"].as_str() {
        Some("track") => {
            if o.get("mid_x").is_some() || o.get("pts").is_some() {
                return Err("原生重铺不支持弧形走线，不能忽略曲线".into());
            }
            (
                vec![here, Pt::new(dim(o, "x2", 0)?, dim(o, "y2", 0)?)],
                positive(o, "width", 250_000)? / 2,
                EndType::Round,
            )
        }
        Some("via") => (
            vec![here],
            positive(o, "diameter", 600_000)? / 2,
            EndType::Round,
        ),
        Some("pad") => land_profile(o, here)?,
        Some("zone") if drops::generated(o) => (shape(o)?, 0, EndType::Polygon),
        Some("keepout") => (shape(o)?, 0, EndType::Polygon),
        _ => return Err("无效覆铜障碍".into()),
    };
    let result = offset(&vec![path], clearance + radius, cap);
    if result.is_empty() {
        return Err("覆铜避让构造失败".into());
    }
    Ok(result)
}
// The sweep in Clipper may fail when several local minima or touching
// contours share a scan line. Rotate the complete integer problem exactly
// before retrying. A fallback must preserve holes, vertices and area.
fn triangulate(mut paths: Paths64) -> Result<(Paths64, f64)> {
    let area = clip::area_paths(&paths);
    let mut triangles = vec![];
    if paths.is_empty() {
        return Ok((triangles, 0.));
    }
    let mut last = String::new();
    for turn in 0..4 {
        let status = clip::triangulate_64(&paths, &mut triangles, false);
        if status == clip::TriangulateResult::Success {
            for point in triangles.iter_mut().flatten() {
                for _ in 0..turn {
                    *point = Pt::new(point.y, -point.x);
                }
            }
            let diff = (area - clip::area_paths(&triangles)).abs();
            if diff <= area.abs().mul_add(1e-9, 4.) {
                return Ok((triangles, area));
            }
            last = format!("分割面积相差 {diff} nm²");
        } else {
            last = format!("{status:?}");
        }
        for point in paths.iter_mut().flatten() {
            *point = Pt::new(-point.y, point.x);
        }
    }
    Err(format!("覆铜轮廓三角化失败（{last}），修改未应用"))
}

fn mesh_triangle(poly: &Value) -> Path64 {
    poly.as_array()
        .expect("triangulated copper")
        .iter()
        .map(|p| Pt::new(p[0].as_i64().unwrap(), p[1].as_i64().unwrap()))
        .collect()
}

fn fill(
    zone: &mut Value,
    region: &Paths64,
    relief: Option<relief::Relief>,
    all: &[Value],
    rules: &Value,
    copper: &[String],
) -> Result<()> {
    let net = text(zone, "net")?;
    let gap =
        positive(zone, "clearance", 200_000)?.max(layer_rule(rules, net, layer(zone), "clearance"));
    let mut blockers = Vec::new();
    for o in all {
        if !matches!(
            o["type"].as_str(),
            Some("via" | "pad" | "track" | "keepout" | "zone")
        ) {
            continue;
        }
        if o["type"] != "keepout"
            && o["net"] == net
            && o["mount"] != "np_thru_hole"
            && (o["plated"] != false || n(o, "drill", 0) == 0)
        {
            continue;
        }
        if !routing::on_layer(o, layer(zone)) {
            continue;
        }
        let mut space = gap.max(super::pair_clearance(
            rules,
            net,
            "zone",
            o["net"].as_str().unwrap_or_default(),
            o["type"].as_str().unwrap_or_default(),
            layer(zone),
        ));
        if drops::generated(o) {
            space = space.max(super::pair_clearance(
                rules,
                net,
                "zone",
                text(o, "net")?,
                "track",
                layer(zone),
            ));
        }
        blockers.extend(obstacle(o, space)?);
    }
    let mut remaining = clip::difference_64(region, &blockers, FillRule::NonZero);
    if let Some(r) = &relief {
        remaining = r.cut(&remaining);
    }
    let min = positive(zone, "min_thickness", 150_000)?;
    // An exact-width bridge would collapse to a zero-area line on the
    // first inward offset. Allow two integer grid units for rotation roundoff.
    let half = min / 2 - if relief.is_some() { 2 } else { 0 };
    if half > 0 && !remaining.is_empty() {
        let inner = offset(&remaining, -half, EndType::Polygon);
        remaining = clip::intersect_64(
            &remaining,
            &offset(&inner, half, EndType::Polygon),
            FillRule::NonZero,
        );
    }
    let (triangles, area) = triangulate(remaining)?;
    let mut polygons = triangles.iter().map(vertices).collect();
    let removed = if zone["remove_islands"] == true {
        connectivity::prune_islands(&mut polygons, all, copper, layer(zone), net)?
    } else {
        0
    };
    let area = if removed == 0 {
        area
    } else {
        polygons
            .iter()
            .map(|poly| clip::area(&mesh_triangle(poly)))
            .sum()
    };
    relief::Relief::report(relief, zone, &polygons);
    zone["removed_islands"] = json!(removed);
    zone["filled"] = json!(true);
    zone["area_mm2"] = json!(area / 1e12);
    zone["filled_polygons"] = Value::Array(polygons);
    Ok(())
}
// Reserve the authored boundary. A lower priority zone must not flow
// into voids, thermal windows or removed islands of a higher priority zone.
struct Boundary {
    index: usize,
    priority: u16,
    side: String,
    net: String,
    path: Path64,
    gap: i64,
    thermal: Value,
}

impl Boundary {
    fn read(index: usize, o: &Value) -> Result<Self> {
        Ok(Self {
            index,
            priority: priority(o)?,
            side: layer(o).into(),
            net: text(o, "net")?.into(),
            path: shape(o)?,
            gap: positive(o, "clearance", 200_000)?,
            thermal: o["thermal"].clone(),
        })
    }
    fn region(&self, prior: &[Self], rules: &Value, base: &Paths64) -> Result<Paths64> {
        let mut region = clip::intersect_64(base, &vec![self.path.clone()], FillRule::NonZero);
        for other in prior.iter().filter(|z| z.side == self.side) {
            let equal = self.priority == other.priority;
            if self.net == other.net && equal && self.thermal == other.thermal {
                continue;
            }
            let mut mask = vec![other.path.clone()];
            if self.net != other.net {
                let gap = self.gap.max(other.gap).max(super::pair_clearance(
                    rules, &self.net, "zone", &other.net, "zone", &self.side,
                ));
                mask = offset(
                    &mask,
                    if equal { gap } else { gap + 2_000 },
                    EndType::Polygon,
                );
                if mask.is_empty() {
                    return Err("高优先级覆铜退让构造失败".into());
                }
            }
            if equal {
                if !clip::intersect_64(&vec![self.path.clone()], &mask, FillRule::NonZero)
                    .is_empty()
                {
                    if self.net == other.net {
                        return Err("同网重叠区域的热焊盘策略不同，请区分优先级".into());
                    }
                    return Err("同层异网铜区间距不足，请调整覆铜边界或区分优先级".into());
                }
            } else {
                region = clip::difference_64(&region, &mask, FillRule::NonZero);
                if region.is_empty() {
                    return Err(format!(
                        "{} 的 {} 铜区被高优先级区域完全遮挡",
                        self.side, self.net
                    ));
                }
            }
        }
        Ok(region)
    }
}

pub(super) fn teardrops(data: &mut Value, p: &Value) -> Result<Value> {
    drops::configure(data, p)?;
    let skipped = rebuild(data)?;
    let generated: Vec<_> = rows(data).filter(|o| drops::generated(o)).collect();
    let area: f64 = generated
        .iter()
        .filter_map(|z| z["area_mm2"].as_f64())
        .sum();
    let mut report = json!({"count":generated.len(),"area_mm2":area,"skipped":skipped,
        "enabled":data.get("teardrops").is_some(),"settings":data["teardrops"]});
    if p["preview"] == true && p["include_geometry"] == true {
        report["objects"] = json!(generated);
    }
    Ok(report)
}

pub(in crate::design) fn refill(data: &mut Value) -> Result<()> {
    rebuild(data).map(|_| ())
}

fn rebuild(data: &mut Value) -> Result<Vec<Value>> {
    if data["imported_kicad"] == true {
        return Ok(vec![]);
    }
    let enabled = data.get("teardrops").is_some();
    if !enabled && !rows(data).any(|o| o["type"] == "zone") {
        return Ok(vec![]);
    }
    items(data)?.retain(|o| !drops::generated(o));
    let mut zones: Vec<_> = rows(data)
        .enumerate()
        .filter(|(_, o)| is_plane(o))
        .map(|(index, o)| Boundary::read(index, o))
        .collect::<Result<_>>()?;
    if zones.is_empty() && !enabled {
        return Ok(vec![]);
    }
    let rules = data["rules"].clone();
    let outline = board(data)?;
    let copper = connectivity::copper_layers(data);
    let edge = dim(&rules, "board_edge_clearance", 250_000)?.max(1);
    let base = offset(&vec![outline], -edge, EndType::Polygon);
    if base.is_empty() {
        return Err("板边退让后无可用区域".into());
    }
    zones.sort_by_key(|z| std::cmp::Reverse(z.priority));
    let mut prepared = vec![];
    let mut targets = HashSet::new();
    for (i, z) in zones.iter().enumerate() {
        let region = z.region(&zones[..i], &rules, &base)?;
        let zone = &data["objects"][z.index];
        let relief = relief::Relief::prepare(
            zone,
            &region,
            data["objects"].as_array().ok_or("缺少图元")?,
            &rules,
        )?;
        if enabled && let Some(thermal) = &relief {
            targets.extend(thermal.ids().map(|id| (z.side.clone(), id.to_owned())));
        }
        prepared.push((z.index, region, relief));
    }
    let skipped = if enabled {
        drops::generate(data, &base, &targets)?
    } else {
        vec![]
    };
    if zones.is_empty() {
        return Ok(skipped);
    }
    let others: Vec<_> = rows(data).filter(|o| !is_plane(o)).cloned().collect();
    let objects = items(data)?;
    for (index, region, relief) in prepared {
        fill(
            &mut objects[index],
            &region,
            relief,
            &others,
            &rules,
            &copper,
        )?;
    }
    Ok(skipped)
}

pub(super) fn audit(data: &Value, issues: &mut Vec<Value>, changed: Option<&HashSet<&str>>) {
    let rules = &data["rules"];
    let min = n(rules, "min_drill", 0);
    let annulus = n(rules, "min_annular_ring", 0);
    if changed.is_none() {
        for zone in rows(data).filter(|o| is_plane(o)) {
            relief::audit(zone, issues);
        }
    }
    let mut holes = vec![];
    let boundaries: Vec<_> = rows(data)
        .filter(|o| o["type"] == "outline")
        .cloned()
        .collect();
    if boundaries.is_empty() {
        issues.push(json!({"severity":"warning","code":"NO_PROFILE","message":"缺少封闭板框，无法检查板边距离"}));
    }
    let limits = json!({"objects":boundaries});
    let adopted = HashSet::new();
    let inside_edge =
        geometry::route_check_with_edge(&limits, &adopted, 0, n(rules, "board_edge_clearance", 0));
    let layers = crate::design::stackup::names(data);
    for o in rows(data).filter(|o| matches!(o["type"].as_str(), Some("pad" | "via" | "track"))) {
        let drill = n(o, "drill", 0);
        if o["type"] == "pad" {
            let dx = n(o, "drill_x", drill);
            let dy = n(o, "drill_y", drill);
            let margin = n(o, "w", 0)
                .saturating_sub(dx)
                .min(n(o, "h", 0).saturating_sub(dy));
            if drill > 0
                && (drill < min
                    || (o["mount"] != "np_thru_hole" && margin < annulus.saturating_mul(2)))
            {
                issues.push(json!({"severity":"error","code":"PAD_DRILL","message":"焊盘孔径或环宽不足","object_id":o["id"]}));
            }
        }
        if drill > 0 {
            let mut hole = o.clone();
            // Hole-to-hole clearance applies only where the drilled spans overlap.
            if o["type"] == "via"
                && let Some((a, b)) = crate::design::stackup::span(o, &layers)
            {
                hole["layers"] = json!(layers[a..=b]);
            }
            hole["type"] = json!("pad");
            hole["shape"] = json!("oval");
            hole["w"] = json!(n(o, "drill_x", drill));
            hole["h"] = json!(n(o, "drill_y", drill));
            hole["net"] = o["id"].clone();
            holes.push(hole);
        }
        if changed.is_some_and(|ids| !ids.contains(o["id"].as_str().unwrap_or_default())) {
            continue;
        }
        if boundaries.is_empty() {
            continue;
        }
        // Local polygon vertices do not change when the declared pad
        // dimensions grow. Apply the edge margin to the actual boundary.
        let inside = if o["shape"] == "polygon" {
            inside_edge(std::slice::from_ref(o))
        } else {
            let mut enlarged = o.clone();
            let margin = n(rules, "board_edge_clearance", 0).saturating_mul(2);
            for k in ["width", "diameter", "w", "h"] {
                if let Some(v) = o[k].as_i64() {
                    enlarged[k] = json!(v.saturating_add(margin));
                }
            }
            geometry::route_blockers(&limits, &[enlarged], &adopted, 0).is_empty()
        };
        if !inside {
            issues.push(json!({"severity":"error","code":"EDGE_CLEARANCE","message":"铜箔或孔与板边距离不足","object_id":o["id"]}));
        }
    }
    let mut errors = vec![];
    geometry::check_copper(
        &holes,
        &json!({"clearance":n(rules,"hole_clearance",0)}),
        &mut errors,
    );
    for mut e in errors {
        e["code"] = json!("HOLE_CLEARANCE");
        e["message"] = json!("钻孔相交或孔间距不足");
        issues.push(e);
    }
}

#[cfg(test)]
mod polygon_tests {
    use super::*;

    #[test]
    fn polygon_pour_obstacle_preserves_recess_on_either_face() {
        let mut pad = json!({"type":"pad","shape":"polygon","x":0,"y":0,"w":4_000_000,"h":4_000_000,
             "polygon_nm":[[-2_000_000,-2_000_000],[2_000_000,-2_000_000],[2_000_000,-1_000_000],
               [200_000,-1_000_000],[200_000,1_000_000],[2_000_000,1_000_000],[2_000_000,2_000_000],[-2_000_000,2_000_000]]});
        for direction in [1_i64, -1] {
            let block = obstacle(&pad, 150_000).unwrap();
            assert_eq!(block.len(), 1);
            let inside = |x: i64| {
                clip::point_in_polygon(Pt::new(direction * x, 0), &block[0])
                    != clip::PointInPolygonResult::IsOutside
            };
            assert!(inside(-1_000_000));
            assert!(inside(300_000));
            assert!(!inside(400_000));
            geometry::project_child(&mut pad, &json!({"layer":"F.Cu"}), &json!({"layer":"B.Cu"}))
                .unwrap();
        }
    }

    #[test]
    fn polygon_board_edge_uses_actual_copper_and_rule_margin() {
        let mut data = json!({"rules":{"board_edge_clearance":100_000},"objects":[
            {"type":"outline","id":"outline","x":0,"y":0,"w":10_000_000,"h":10_000_000},
            {"id":"p","type":"pad","layer":"F.Cu","net":"A","shape":"polygon",
             "x":4_800_000,"y":0,"w":2_000_000,"h":2_000_000,
             "polygon_nm":[[-1_000_000,-1_000_000],[100_000,-1_000_000],[100_000,1_000_000],[-1_000_000,1_000_000]]}
        ]});
        let mut issues = Vec::new();
        audit(&data, &mut issues, None);
        assert!(issues.is_empty(), "{issues:?}");
        data["objects"][1]["x"] = json!(4_800_001);
        audit(&data, &mut issues, None);
        assert_eq!(issues[0]["code"], "EDGE_CLEARANCE");
    }
}
