//! Editing primitives. All persistent coordinates and lengths are integer nanometres.
mod clearance;
mod diagnostics;
mod footprint;
pub(super) mod placement;
use super::{DesignFile, text};
pub(super) use clearance::{
    blockers as route_blockers, covers, measure_clearance, net_gap, route_check,
    route_check_with_edge, touches,
};
pub(super) use clearance::{check as check_copper, check_board, connectivity_contacts, rotate};
pub(super) use clearance::{pad_overlaps_polygon, projected_gaps};
pub(super) use diagnostics::locate as locate_diagnostics;
pub(super) use footprint::{Placement, project_child};
pub(super) use placement::local_body;
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashSet};
use uuid::Uuid;

pub(super) fn layer_name(raw: &str) -> &str {
    match raw {
        "Top" | "Top Layer" | "top_copper" => "F.Cu",
        "Bottom" | "Bottom Layer" | "bottom_copper" => "B.Cu",
        other => other,
    }
}
pub(super) fn bottom(o: &Value) -> bool {
    layer_name(o["layer"].as_str().unwrap_or_default()) == "B.Cu"
}

/// Native pads keep local copper vertices. The back-side reflection is
/// already applied at placement. Round only once, on the board's nm grid,
/// so DRC, picking and the fabricated contour agree at arbitrary angles.
pub(super) fn pad_polygon(o: &Value) -> Option<Vec<[i64; 2]>> {
    if o["shape"] != "polygon" {
        return None;
    }
    let x = i128::from(o["x"].as_i64()?);
    let y = i128::from(o["y"].as_i64()?);
    let angle = field_nm(o, "rotation", 0);
    super::pad_polygon::local(o)
        .ok()?
        .into_iter()
        .map(|[u, v]| {
            let (dx, dy) = rotate((i128::from(u), i128::from(v)), angle);
            Some([i64::try_from(x + dx).ok()?, i64::try_from(y + dy).ok()?])
        })
        .collect()
}

/// Signed distances along a unit direction, paired by the even-odd rule.
/// A line may cross a concave land more than twice. Used for measurements
/// and relief geometry, never in place of exact clearance predicates.
pub(super) fn polygon_crossings(
    points: impl IntoIterator<Item = [i64; 2]>,
    [x, y]: [f64; 2],
    [dx, dy]: [f64; 2],
) -> Vec<f64> {
    let mut path = points.into_iter().map(|[px, py]| {
        let (u, v) = (px as f64 - x, py as f64 - y);
        (u * dx + v * dy, v * dx - u * dy)
    });
    let Some(first) = path.next() else {
        return vec![];
    };
    let mut prev = first;
    let mut crossings = vec![];
    for next in path.chain([first]) {
        if (prev.1 > 0.) != (next.1 > 0.) {
            crossings.push(prev.0 - prev.1 * (next.0 - prev.0) / (next.1 - prev.1));
        }
        prev = next;
    }
    crossings.sort_unstable_by(f64::total_cmp);
    crossings
}

fn allowed(kind: &str, ty: &str) -> bool {
    match kind {
        "sch" => matches!(
            ty,
            "component"
                | "wire"
                | "net_label"
                | "power"
                | "junction"
                | "no_connect"
                | "port"
                | "text"
                | "bus"
        ),
        "schlib" => matches!(ty, "body" | "pin" | "text"),
        "pcb" => matches!(
            ty,
            "outline"
                | "footprint"
                | "track"
                | "via"
                | "pad"
                | "silk"
                | "keepout"
                | "text"
                | "zone"
        ),
        "pcblib" => matches!(ty, "pad" | "silk" | "outline" | "model3d" | "text"),
        _ => false,
    }
}

fn validate_pad_fields(o: &Value) -> Result<(), String> {
    if o["type"] == "pad" {
        super::pad_polygon::validate(o, field_nm(o, "w", 0), field_nm(o, "h", 0))?;
        if o["shape"] == "polygon" && pad_polygon(o).is_none() {
            return Err("多边形焊盘投影超出坐标范围".into());
        }
    } else if o.get("polygon_nm").is_some() {
        return Err("局部焊盘轮廓只能附属于焊盘".into());
    }
    if o.get("drill_x").is_some() || o.get("drill_y").is_some() {
        let (Some(x), Some(y)) = (o["drill_x"].as_i64(), o["drill_y"].as_i64()) else {
            return Err("槽孔需要 X 和 Y 孔径".into());
        };
        if o["type"] != "pad"
            || x <= 0
            || y <= 0
            || o["drill"] != x.min(y)
            || x > field_nm(o, "w", 0)
            || y > field_nm(o, "h", 0)
        {
            return Err("槽孔尺寸必须在焊盘内，drill 应为两轴较小值".into());
        }
    }
    Ok(())
}

fn valid_object(o: &Value, kicad: bool) -> Result<(), String> {
    text(o, "id")?;
    text(o, "type")?;
    if o.get("paste_apertures").is_some() {
        if kicad || o["type"] != "footprint" {
            return Err("独立钢网开窗只能附属于原生封装".into());
        }
        super::paste::apertures(o)?;
    }
    if !kicad && o["type"] == "footprint" {
        placement::validate(o)?;
    }
    for key in ["x", "y"] {
        let n = o[key]
            .as_i64()
            .ok_or_else(|| format!("{key} 必须是纳米整数"))?;
        if kicad && i32::try_from(n).is_err() {
            return Err(format!("{key} 超出 KiCad 坐标范围"));
        }
    }
    if let Some(angle) = o.get("rotation") {
        if kicad {
            let thousandths = angle.as_f64().ok_or("角度必须是数字")? * 1000.0;
            if !thousandths.is_finite()
                || thousandths.abs() > f64::from(i32::MAX)
                || (thousandths - thousandths.round()).abs() > 1e-7
            {
                return Err("KiCad 角度精度为 0.001°".into());
            }
        } else if !angle.is_i64() {
            return Err("rotation 必须是整数".into());
        }
    }
    for key in [
        "x2", "y2", "mid_x", "mid_y", "w", "h", "width", "diameter", "drill",
    ] {
        if let Some(v) = o.get(key) {
            let n = v.as_i64().ok_or_else(|| format!("{key} 必须是整数"))?;
            if kicad && i32::try_from(n).is_err() {
                return Err(format!("{key} 超出 KiCad 尺寸范围"));
            }
            if matches!(key, "w" | "h" | "width" | "diameter") && n <= 0 {
                return Err(format!("{key} 必须大于零"));
            }
            if key == "drill" && n < 0 {
                return Err("drill 不应为负数".into());
            }
        }
    }
    if !kicad {
        validate_pad_fields(o)?;
    }
    if o.get("x2").is_some() != o.get("y2").is_some() {
        return Err("线段终点需要 x2 与 y2".into());
    }
    if matches!(o["type"].as_str(), Some("track" | "wire" | "bus")) && o.get("x2").is_none() {
        return Err("线段需要终点 x2、y2".into());
    }
    if let Some(vertices) = o.get("points") {
        let points = vertices.as_array().ok_or("points 必须为坐标数组")?;
        for point in points {
            let xy = point.as_array().ok_or("顶点必须为坐标对")?;
            if xy.len() != 2 || !xy.iter().all(Value::is_i64) {
                return Err("顶点必须是两个纳米整数".into());
            }
        }
        if matches!(o["type"].as_str(), Some("zone" | "keepout")) && points.len() < 3 {
            return Err("区域至少需要三个顶点".into());
        }
    }
    for key in ["name", "number", "layer", "net", "shape", "electrical_type"] {
        if o.get(key)
            .is_some_and(|v| !(v.is_string() || key == "number" && v.is_u64()))
        {
            return Err(format!("{key} 需要字符串"));
        }
    }
    if matches!(o["type"].as_str(), Some("component" | "footprint"))
        && o.get("dnp").is_some_and(|v| !v.is_boolean())
    {
        return Err("dnp 必须为布尔值".into());
    }
    if o.get("locked").is_some_and(|v| !v.is_boolean()) {
        return Err("locked 必须为布尔值".into());
    }
    Ok(())
}

fn check_settings(data: &Value) -> Result<(), String> {
    if data
        .get("board_thickness_nm")
        .is_some_and(|v| v.as_i64().is_none_or(|n| !(1..=100_000_000).contains(&n)))
    {
        return Err("板厚超出范围".into());
    }
    if data
        .get("grid_nm")
        .is_some_and(|v| v.as_i64().is_none_or(|n| n <= 0))
    {
        return Err("grid_nm 必须为正整数".into());
    }
    for field in ["title", "description", "unit"] {
        if data.get(field).is_some_and(|v| !v.is_string()) {
            return Err(format!("{field} 必须为字符串"));
        }
    }
    if data.get("parameters").is_some_and(|v| !v.is_object()) {
        return Err("parameters 必须为对象".into());
    }
    if let Some(layers) = data.get("layers") {
        for layer in layers.as_array().ok_or("layers 必须为数组")? {
            if layer
                .as_str()
                .or_else(|| layer["name"].as_str())
                .is_none_or(|n| n.trim().is_empty())
            {
                return Err("图层应包含名称".into());
            }
        }
    }
    if let Some(r) = data.get("rules") {
        let rules = r.as_object().ok_or("rules 必须为对象")?;
        super::engineering::validate_rules(r, &super::stackup::names(data))?;
        for (key, v) in rules {
            if matches!(
                key.as_str(),
                "min_track_width"
                    | "min_drill"
                    | "clearance"
                    | "min_via_diameter"
                    | "min_annular_ring"
            ) && v.as_i64().is_none_or(|n| n < 0)
            {
                return Err(format!("rules.{key} 必须为非负整数（纳米）"));
            }
        }
    }
    Ok(())
}

pub(super) fn check_storage(kind: &str, data: &Value) -> Result<(), String> {
    let xs = data["objects"]
        .as_array()
        .ok_or("文档 data.objects 必须是数组")?;
    if (kind == "libpkg" || kind == "intlib") && !xs.is_empty() {
        return Err("库包不存储独立画布图元".into());
    }
    let mut ids = HashSet::new();
    for o in xs {
        valid_object(o, data["imported_kicad"] == true)?;
        if !ids.insert(o["id"].as_str().unwrap_or_default()) {
            return Err(format!("图元 ID 重复：{}", o["id"]));
        }
    }
    check_settings(data)?;
    if kind == "pcb" && data["imported_kicad"] != true {
        super::stackup::validate(data)?;
    }
    Ok(())
}

fn add(xs: &mut Vec<Value>, kind: &str, input: &Value, kicad: bool) -> Result<(), String> {
    let mut o = input.as_object().cloned().ok_or("object 必须为对象")?;
    let ty = o
        .get("type")
        .and_then(Value::as_str)
        .ok_or("object.type 必须为字符串")?;
    if ty == "zone" && o.get("generated").is_some() {
        return Err("派生铜区由覆铜引擎维护，请使用 board.teardrops".into());
    }
    if !allowed(kind, ty) {
        return Err(format!("{kind} 不支持图元 {ty}"));
    }
    o.entry("id")
        .or_insert_with(|| json!(Uuid::now_v7().to_string()));
    let o = Value::Object(o);
    valid_object(&o, kicad)?;
    xs.push(o);
    Ok(())
}

fn update(xs: &mut [Value], p: &Value, kicad: bool) -> Result<(), String> {
    let id = text(p, "id")?;
    let fields = p["changes"].as_object().ok_or("changes 必须为对象")?;
    if fields.contains_key("id") || fields.contains_key("type") {
        return Err("图元 ID 和类型不可修改".into());
    }
    let index = xs
        .iter()
        .position(|o| o["id"] == id)
        .ok_or_else(|| format!("找不到图元：{id}"))?;
    let obj = &mut xs[index];
    if super::engineering::is_teardrop(obj)
        || (obj["type"] == "zone" && fields.contains_key("generated"))
    {
        return Err("派生铜区由覆铜引擎维护，请使用 board.teardrops".into());
    }
    let before = obj.clone();
    if obj["locked"] == true
        && (fields.len() != 1 || fields.get("locked") != Some(&Value::Bool(false)))
    {
        return Err(format!("图元 {id} 已锁定，请先解锁"));
    }
    obj.as_object_mut()
        .ok_or("图元记录无效")?
        .extend(fields.clone());
    valid_object(obj, kicad)?;
    if !kicad
        && before["type"] == "footprint"
        && bottom(&before) != bottom(obj)
        && !fields.contains_key("paste_apertures")
    {
        super::paste::flip(obj)?;
    }
    let after = obj.clone();
    if !kicad && before["type"] == "footprint" {
        transform_children(xs, id, &before, &after)?;
    }
    Ok(())
}

fn transform_children(
    xs: &mut [Value],
    id: &str,
    before: &Value,
    after: &Value,
) -> Result<(), String> {
    if ["x", "y", "rotation", "layer"]
        .iter()
        .all(|&k| before[k] == after[k])
    {
        return Ok(());
    }
    for child in xs.iter_mut().filter(|o| o["parent"] == id) {
        if child["locked"] == true {
            return Err(format!("封装含锁定的子图元 {}", child["id"]));
        }
        project_child(child, before, after)?;
    }
    Ok(())
}

fn remove(xs: &mut Vec<Value>, ids: &HashSet<&str>) -> Result<(), String> {
    let found = xs
        .iter()
        .filter(|o| o["id"].as_str().is_some_and(|id| ids.contains(id)))
        .count();
    if found != ids.len() {
        return Err("删除失败，部分图元已不存在".into());
    }
    let selected = |o: &Value| {
        ["id", "parent"]
            .iter()
            .any(|k| o[k].as_str().is_some_and(|id| ids.contains(id)))
    };
    if let Some(locked) = xs.iter().find(|o| selected(o) && o["locked"] == true) {
        return Err(format!("图元 {} 已锁定", locked["id"]));
    }
    xs.retain(|o| !selected(o));
    Ok(())
}

fn configure(data: &mut Value, p: &Value, only_rules: bool) -> Result<(), String> {
    let next: Map<String, Value> = if only_rules {
        Map::from_iter([("rules".into(), p.get("rules").ok_or("缺少 rules")?.clone())])
    } else {
        p["changes"]
            .as_object()
            .ok_or("changes 必须为对象")?
            .clone()
    };
    for (k, v) in next {
        if k == "design_brief" {
            data[&k] = super::requirements::normalize(&v)?;
            continue;
        }
        if !matches!(
            k.as_str(),
            "grid_nm"
                | "board_thickness_nm"
                | "rules"
                | "layers"
                | "title"
                | "description"
                | "unit"
                | "sheet"
                | "parameters"
        ) {
            return Err(format!("不支持的文档设置 {k}"));
        }
        data[&k] = v;
    }
    check_settings(data)
}

pub(super) fn edit(kind: &str, data: &mut Value, method: &str, p: &Value) -> Result<(), String> {
    if method == "document.configure" || method == "document.rules" {
        if kind == "pcb"
            && method == "document.configure"
            && ["layer_count", "layers", "board_thickness_nm"]
                .iter()
                .any(|k| p["changes"].get(*k).is_some())
        {
            let before = json!({"layers":data["layers"]});
            let mut params = p.clone();
            super::stackup::configure(data, &params["changes"])?;
            params["changes"]
                .as_object_mut()
                .ok_or("changes 必须是对象")?
                .retain(|key, _| {
                    !matches!(
                        key.as_str(),
                        "layer_count" | "layers" | "board_thickness_nm"
                    )
                });
            super::stackup::refresh_vias(&before, data)?;
            return configure(data, &params, false);
        }
        return configure(data, p, method == "document.rules");
    }
    let kicad = data["imported_kicad"] == true;
    let xs = data["objects"]
        .as_array_mut()
        .ok_or("当前文档没有图元集合")?;
    match method {
        "object.add" => add(xs, kind, &p["object"], kicad),
        "object.add_many" => {
            for o in p["objects"].as_array().ok_or("objects 必须为数组")? {
                add(xs, kind, o, kicad)?;
            }
            Ok(())
        }
        "object.update" => update(xs, p, kicad),
        "object.update_many" => {
            let updates = p["updates"].as_array().ok_or("updates 必须为数组")?;
            let parents: HashSet<String> = xs
                .iter()
                .filter(|o| o["type"] == "footprint")
                .filter_map(|o| o["id"].as_str().map(str::to_owned))
                .collect();
            // Absolute child edits apply after footprint movement even when the
            // user's selection listed a pad before its owning footprint.
            for parent_first in [true, false] {
                for req in updates.iter().filter(|q| {
                    q["id"].as_str().is_some_and(|id| parents.contains(id)) == parent_first
                }) {
                    update(xs, req, kicad)?;
                }
            }
            Ok(())
        }
        "object.remove" => remove(xs, &HashSet::from([text(p, "id")?])),
        "object.remove_many" => {
            let ids = p["ids"]
                .as_array()
                .ok_or("ids 必须为数组")?
                .iter()
                .map(|v| v.as_str().ok_or("图元 ID 应为字符串"))
                .collect::<Result<HashSet<_>, _>>()?;
            remove(xs, &ids)
        }
        _ => Err(format!("未知编辑命令：{method}")),
    }
}

fn diagnostic(code: &str, severity: &str, message: &str, id: &Value) -> Value {
    json!({"code":code,"severity":severity,"message":message,"object_id":id})
}

fn field_nm(o: &Value, k: &str, default: i64) -> i64 {
    o[k].as_i64().unwrap_or(default)
}

fn number(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.to_owned()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn check_name(
    kind: &str,
    o: &Value,
    seen: &mut BTreeMap<(String, String), String>,
    out: &mut Vec<Value>,
) {
    let ty = o["type"].as_str().unwrap_or("");
    let field = match (kind, ty) {
        ("pcblib", "pad") | ("schlib", "pin") => "number",
        ("sch", "component") | ("pcb", "footprint") => "name",
        _ => return,
    };
    let Some(name) = number(&o[field]) else {
        out.push(diagnostic(
            "MISSING_IDENTIFIER",
            "warning",
            &format!("图元缺少 {field}"),
            &o["id"],
        ));
        return;
    };
    let key = (ty.to_owned(), name.clone());
    if let Some(first) = seen.get(&key) {
        out.push(diagnostic(
            "DUPLICATE_IDENTIFIER",
            "error",
            &format!("相同的 {field} {name} 已用于图元 {first}"),
            &o["id"],
        ));
    } else {
        seen.insert(key, o["id"].as_str().unwrap_or("?").into());
    }
}

pub(super) fn check_rules(o: &Value, rules: &Value, out: &mut Vec<Value>) {
    match o["type"].as_str().unwrap_or("") {
        "track" | "wire" | "bus" => {
            if o["x"] == o["x2"] && o["y"] == o["y2"] {
                out.push(diagnostic(
                    "ZERO_LENGTH",
                    "error",
                    "线段起点与终点重合",
                    &o["id"],
                ));
            }
            if o["type"] == "track"
                && field_nm(o, "width", 250_000) < field_nm(rules, "min_track_width", 0)
            {
                out.push(diagnostic(
                    "MIN_TRACK_WIDTH",
                    "error",
                    "走线宽度小于最小线宽",
                    &o["id"],
                ));
            }
        }
        "via" => {
            let drill = field_nm(o, "drill", 300_000);
            let diameter = field_nm(o, "diameter", 600_000);
            if drill >= diameter
                || i128::from(diameter) - i128::from(drill)
                    < 2 * i128::from(field_nm(rules, "min_annular_ring", 0))
            {
                out.push(diagnostic(
                    "VIA_ANNULUS",
                    "error",
                    "钻孔直径应小于过孔外径，且环宽须满足设计规则",
                    &o["id"],
                ));
            }
            if drill <= 0 || drill < field_nm(rules, "min_drill", 0) {
                out.push(diagnostic(
                    "MIN_DRILL",
                    "error",
                    "钻孔应大于零且不小于最小孔径",
                    &o["id"],
                ));
            }
            if diameter < field_nm(rules, "min_via_diameter", 0) {
                out.push(diagnostic(
                    "MIN_VIA_DIAMETER",
                    "error",
                    "过孔外径小于最小外径",
                    &o["id"],
                ));
            }
        }
        _ => {}
    }
    if o["type"] == "track" {
        let min = super::engineering::layer_rule(
            rules,
            o["net"].as_str().unwrap_or_default(),
            o["layer"].as_str().unwrap_or("Top Layer"),
            "min_track_width",
        );
        let w = field_nm(o, "width", 250_000);
        if w >= field_nm(rules, "min_track_width", 0) && w < min {
            out.push(diagnostic(
                "NET_CLASS_WIDTH",
                "error",
                "走线宽度小于网络类要求",
                &o["id"],
            ));
        }
    }
}

pub(super) fn board_bounds(xs: &[Value], out: &mut Vec<Value>) {
    let mut outlines = xs
        .iter()
        .filter(|o| o["type"] == "outline" && o["w"].is_i64() && o["h"].is_i64());
    let Some(edge) = outlines.next() else {
        return;
    };
    if outlines.next().is_some() {
        return;
    } // Multiple outlines need polygonal topology.
    let x = i128::from(field_nm(edge, "x", 0));
    let y = i128::from(field_nm(edge, "y", 0));
    let w = i128::from(field_nm(edge, "w", 0));
    let h = i128::from(field_nm(edge, "h", 0));
    for o in xs.iter().filter(|o| {
        matches!(
            o["type"].as_str(),
            Some("footprint" | "pad" | "via" | "track")
        )
    }) {
        let outside = |xx: i64, yy: i64| {
            2 * (i128::from(xx) - x).abs() > w || 2 * (i128::from(yy) - y).abs() > h
        };
        if outside(field_nm(o, "x", 0), field_nm(o, "y", 0))
            || (o["type"] == "track" && outside(field_nm(o, "x2", 0), field_nm(o, "y2", 0)))
        {
            out.push(diagnostic(
                "OUTSIDE_OUTLINE",
                "warning",
                "对象锚点或线段端点在板框外",
                &o["id"],
            ));
        }
    }
}

pub(super) fn validate(id: &str, file: &DesignFile) -> Value {
    let mut issues = vec![];
    let xs = file.data["objects"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if xs.is_empty() && matches!(file.kind.as_str(), "sch" | "schlib" | "pcb" | "pcblib") {
        issues.push(diagnostic(
            "EMPTY_DOCUMENT",
            "warning",
            "文档中没有设计对象",
            &Value::Null,
        ));
    }
    let mut seen = BTreeMap::new();
    for o in xs {
        check_name(&file.kind, o, &mut seen, &mut issues);
        check_rules(o, &file.data["rules"], &mut issues);
    }
    if file.kind == "pcb" {
        clearance::check_board(&file.data, None, &mut issues);
        if file.data["imported_kicad"] != true {
            board_bounds(xs, &mut issues);
            placement::check(xs, &mut issues);
        }
    }
    locate_diagnostics(&file.data, &mut issues);
    let valid = !issues.iter().any(|d| d["severity"] == "error");
    json!({"document_id":id,"revision":file.revision,"valid":valid,"diagnostics":issues})
}
