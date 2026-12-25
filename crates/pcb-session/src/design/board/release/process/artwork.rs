//! Reuse the native copper predicates (rotations, round pads, zone islands,
//! layer spans, same-net exceptions). Shrinking a user's rule is not allowed.
use super::{
    Value, advisory, geometry, issue, json, layer, limit, minimum, number, objects, rows, stackup,
};
use crate::design::{board::fabrication, connectivity, engineering};
use std::collections::{BTreeMap, BTreeSet};

fn shape_paths(o: &Value, back: bool) -> Result<Vec<Vec<(i64, i64)>>, String> {
    if o["type"] == "text" {
        return fabrication::text_paths(o, back);
    }
    let (mut pts, closed) = fabrication::profile_points(o)?;
    if closed && !pts.is_empty() {
        pts.push(pts[0]);
    }
    Ok(vec![pts])
}

fn lines(
    o: &Value,
    paths: Vec<Vec<(i64, i64)>>,
    face: Option<&str>,
    width: i64,
    net: &str,
    shapes: &mut Vec<Value>,
) {
    for path in paths.into_iter().filter(|p| p.len() > 1) {
        let mut shape = json!({"type":"track","id":o["id"],"net":net,"x":path[0].0,"y":path[0].1,"pts":path,"width":width});
        if let Some(l) = face {
            shape["layer"] = json!(l);
        } else {
            shape["layers"] = json!(["*.Cu"]);
        }
        shapes.push(shape);
    }
}

fn silk(o: &Value, art: &mut Vec<Value>, out: &mut Vec<Value>) {
    if o["hidden"] == true && o["type"] == "text" {
        return;
    }
    let side = match o["layer"].as_str() {
        None | Some("Top Overlay" | "Top Silkscreen" | "F.SilkS") => "F.Cu",
        Some("Bottom Overlay" | "Bottom Silkscreen" | "B.SilkS") => "B.Cu",
        Some("F.Mask" | "B.Mask") => {
            out.push(advisory(
                "JLC_MASK_GRAPHIC",
                "自绘阻焊开窗需人工检查阻焊桥及露铜",
                o,
            ));
            return;
        }
        Some("F.Paste" | "B.Paste") => return,
        _ => {
            out.push(issue(
                "JLC_COPPER_GRAPHIC",
                "图形图层不受支持，无法核对实际铜箔",
                o,
            ));
            return;
        }
    };
    let width = if o["type"] == "text" {
        let h = number(o, "size", number(o, "height", 1_000_000));
        if h < limit("silk_height_nm") {
            out.push(advisory(
                "JLC_SILK_HEIGHT",
                format!("丝印字高 {h} nm 低于 1 mm，可能不清晰"),
                o,
            ));
        }
        number(o, "thickness", 150_000)
    } else {
        number(o, "width", 150_000)
    };
    if width < limit("silk_stroke_nm") {
        out.push(advisory(
            "JLC_SILK_WIDTH",
            format!("丝印笔宽 {width} nm 低于 0.1 mm，可能丢失"),
            o,
        ));
    }
    match shape_paths(o, side == "B.Cu") {
        Ok(paths) => lines(o, paths, Some(side), width, "ink", art),
        Err(e) => out.push(issue("JLC_SILK", e, o)),
    }
}

// Use actual window dimensions, including local overrides. Vias default to
// covered, through pads open on both sides. Mask webbing is advisory because
// the manufacturer may combine adjacent apertures.
fn opening(o: &Value, rules: &Value, layers: &[String]) -> Option<Value> {
    let via = o["type"] == "via";
    if !o["mask"].as_bool().unwrap_or(!via || o["tented"] == false) {
        return None;
    }
    let (a, b) = stackup::span(o, layers)?;
    let faces: Vec<_> = [a, b]
        .into_iter()
        .filter(|&i| i == 0 || i + 1 == layers.len())
        .map(|i| &layers[i])
        .collect();
    if faces.is_empty() {
        return None;
    }
    let mut s = o.clone();
    let margin = number(
        o,
        "solder_mask_margin",
        number(rules, "solder_mask_margin", 0),
    )
    .saturating_mul(2);
    if via {
        s["type"] = json!("pad");
        s["shape"] = json!("circle");
        s["w"] = json!(number(o, "diameter", 600_000));
        s["h"] = s["w"].clone();
    }
    if o["shape"] == "polygon" {
        s = crate::design::pad_polygon::expanded(o, margin / 2).ok()?;
    } else {
        for (key, default) in [("w", 1_800_000), ("h", 650_000)] {
            s[key] = json!(number(&s, key, default).saturating_add(margin));
        }
    }
    s["net"] = s["id"].clone();
    s["layers"] = json!(faces);
    Some(s)
}

// A compound pad can describe one mask opening with several flashes. Use
// connectivity only within one footprint pin, net and identical face span.
// This prevents a back-side bridge from hiding a front-side mask web.
fn mask_pin<'a>(
    o: &'a Value,
    layers: &[String],
) -> Option<(&'a str, &'a str, &'a str, (usize, usize))> {
    let parent = o["parent"].as_str()?;
    let pin = o["number"].as_str()?;
    if o["type"] != "pad"
        || o["mount"] == "np_thru_hole"
        || o.get("contours").is_some()
        || parent.trim().is_empty()
        || pin.trim().is_empty()
    {
        return None;
    }
    Some((
        parent,
        pin,
        o["net"].as_str().unwrap_or_default(),
        stackup::span(o, layers)?,
    ))
}

fn join_openings(windows: &mut [Value], indices: &[usize]) {
    let mut probes = Vec::with_capacity(indices.len());
    for &i in indices {
        let mut probe = windows[i].clone();
        // The contact engine includes tangencies. Inset probes by 1 nm
        // per edge to require overlap. Check spacing on the original shapes.
        for key in ["w", "h"] {
            let d = number(&probe, key, 0);
            if d <= 2 {
                return;
            }
            probe[key] = json!(d - 2);
        }
        probe["net"] = json!("pin");
        probes.push(probe);
    }
    for (&i, group) in indices.iter().zip(connectivity::contact_groups(&probes)) {
        windows[i]["net"] = windows[indices[group]]["id"].clone();
    }
}

fn check_gaps(
    shapes: &[Value],
    gap: i64,
    code: &str,
    name: &str,
    fatal: bool,
    out: &mut Vec<Value>,
) {
    let mut hits = vec![];
    geometry::check_copper(shapes, &json!({"clearance":gap}), &mut hits);
    for mut hit in hits {
        hit["code"] = json!(code);
        hit["message"] = json!(format!("{name}小于 {gap} nm"));
        if !fatal {
            hit["severity"] = json!("warning");
        }
        out.push(hit);
    }
}

// The general 1 oz pad-to-trace minimum is stricter than the 3.5 mil
// multilayer line space. The BGA relaxation applies to BGA pads only.
fn bga_pads<'a>(data: &'a Value, settings: &Value, out: &mut Vec<Value>) -> BTreeSet<&'a str> {
    let bga: BTreeSet<_> = objects(data)
        .iter()
        .filter(|o| {
            o["type"] == "footprint"
                && o["library"].as_str().is_some_and(|s| {
                    s.split(|c: char| !c.is_ascii_alphabetic()).any(|name| {
                        matches!(
                            name.to_ascii_uppercase().as_str(),
                            "BGA"
                                | "FBGA"
                                | "TFBGA"
                                | "WFBGA"
                                | "VFBGA"
                                | "UFBGA"
                                | "LFBGA"
                                | "FCBGA"
                                | "PBGA"
                                | "CBGA"
                                | "UBGA"
                                | "WLBGA"
                                | "WLCSPBGA"
                        )
                    })
                })
        })
        .filter_map(|o| o["id"].as_str())
        .collect();
    let mut ids = BTreeSet::new();
    for o in objects(data).iter().filter(|o| {
        o["type"] == "pad"
            && number(o, "drill", 0) == 0
            && o["parent"].as_str().is_some_and(|s| bga.contains(s))
    }) {
        let diameter = number(o, "w", 1_800_000).min(number(o, "h", 650_000));
        minimum(
            out,
            "JLC_BGA",
            "BGA 焊盘直径",
            o,
            diameter,
            limit("bga_min_nm"),
        );
        if diameter <= limit("bga_enig_nm") && settings["finish"] != "enig" {
            out.push(issue("JLC_BGA_FINISH", "BGA 焊点不超过 0.25 mm 需沉金", o));
        }
        if let Some(id) = o["id"].as_str() {
            ids.insert(id);
        }
    }
    ids
}

fn copper(data: &Value, layers: &[String], limits: &Value, settings: &Value, out: &mut Vec<Value>) {
    let floors = rows(&limits["min_trace_nm"]);
    let scopes: Vec<_> = layers
        .iter()
        .zip(floors)
        .map(|(l, f)| json!({"layer":l,"clearance":f}))
        .collect();
    let mut hits = vec![];
    geometry::check_copper(objects(data), &json!({"scopes":scopes}), &mut hits);
    let mut checked = BTreeSet::new();
    for mut hit in hits.into_iter().filter(|h| h["code"] == "COPPER_CLEARANCE") {
        hit["code"] = json!("JLC_SPACING");
        checked.insert((hit["object_id"].to_string(), hit["related_id"].to_string()));
        out.push(hit);
    }
    let bga = bga_pads(data, settings, out);
    let needed = limit("pad_trace_nm");
    if !floors
        .iter()
        .any(|f| f.as_i64().is_some_and(|v| v < needed))
    {
        return;
    }
    let mut hits = vec![];
    let items: Vec<_> = objects(data)
        .iter()
        .filter(|o| {
            (o["type"] == "pad" && !o["id"].as_str().is_some_and(|id| bga.contains(id)))
                || (o["type"] == "track"
                    && stackup::index(layer(o), layers)
                        .is_some_and(|i| floors[i].as_i64().is_some_and(|v| v < needed)))
        })
        .cloned()
        .collect();
    let rules = json!({"clearance_matrix":[{"a":"pad","b":"track","clearance":needed}]});
    geometry::check_copper(&items, &rules, &mut hits);
    for mut hit in hits.into_iter().filter(|h| h["code"] == "COPPER_CLEARANCE") {
        if !checked.contains(&(hit["object_id"].to_string(), hit["related_id"].to_string())) {
            hit["code"] = json!("JLC_PAD_TRACE");
            out.push(hit);
        }
    }
}

// Gerber plots silk/text on copper layers as real, unconnected metal.
// Explicitly discard any design-supplied net. The connectivity engine does
// not treat these as electrical primitives, so a same-net exemption is unsafe.
fn graphic_strokes(
    data: &Value,
    layers: &[String],
    limits: &Value,
    out: &mut Vec<Value>,
) -> Vec<Value> {
    let mut strokes = vec![];
    for o in objects(data).iter().filter(|o| {
        matches!(o["type"].as_str(), Some("text" | "silk"))
            && o["layer"].as_str().is_some_and(stackup::is_copper)
    }) {
        if o["type"] == "text" && o["hidden"] == true {
            continue;
        }
        let face = layer(o);
        let Some(i) = stackup::index(face, layers) else {
            out.push(issue("JLC_COPPER_GRAPHIC", "铜图形的目标层未启用", o));
            continue;
        };
        let paths = match shape_paths(o, face == "B.Cu") {
            Ok(paths)
                if !paths.is_empty()
                    && paths.iter().all(|path| path.len() >= 2)
                    && ["mid_x", "mid_y", "pts"].iter().all(|k| o.get(k).is_none()) =>
            {
                paths
            }
            _ => {
                out.push(issue(
                    "JLC_COPPER_GRAPHIC",
                    "无法验证铜图形笔画，请先离散为直线",
                    o,
                ));
                continue;
            }
        };
        let width = number(
            o,
            if o["type"] == "text" {
                "thickness"
            } else {
                "width"
            },
            150_000,
        );
        let floor =
            limits["min_trace_nm"][i]
                .as_i64()
                .unwrap_or_default()
                .max(engineering::layer_rule(
                    &data["rules"],
                    "",
                    face,
                    "min_track_width",
                ));
        minimum(out, "JLC_TRACE", "铜图形笔宽", o, width, floor);
        lines(o, paths, Some(face), width, "", &mut strokes);
    }
    strokes
}

fn graphics(
    data: &Value,
    layers: &[String],
    limits: &Value,
    edges: &[Value],
    out: &mut Vec<Value>,
) {
    let mut strokes = graphic_strokes(data, layers, limits, out);
    if strokes.is_empty() {
        return;
    }
    // A pure edge-to-edge clearance test cannot catch artwork lying entirely
    // outside the routed board or entirely inside a closed cutout.
    let profile = json!({"edge_paths_nm":edges.iter().map(|e|&e["pts"]).collect::<Vec<_>>()});
    let adopted = std::collections::HashSet::new();
    let inside = geometry::route_check(&profile, &adopted, 0);
    let edge = limit("edge_nm").max(number(&data["rules"], "board_edge_clearance", 0));
    let mut outside = BTreeSet::new();
    for stroke in &strokes {
        let mut expanded = stroke.clone();
        // The cut check rejects tangency, while the DFM minimum is inclusive.
        expanded["width"] =
            json!(number(stroke, "width", 0).saturating_add(edge.saturating_mul(2) - 1));
        if !inside(&[expanded]) && outside.insert(stroke["id"].as_str()) {
            out.push(issue(
                "JLC_EDGE",
                format!("铜图形超出板框或距锣板边不足 {edge} nm"),
                stroke,
            ));
        }
    }
    let mut ids = BTreeSet::new();
    for stroke in &strokes {
        ids.insert(stroke["id"].as_str().unwrap_or_default().to_owned());
    }
    strokes.extend(
        objects(data)
            .iter()
            .filter(|o| {
                matches!(
                    o["type"].as_str(),
                    Some("track" | "via" | "pad" | "zone" | "keepout")
                )
            })
            .cloned(),
    );
    let scopes: Vec<_> = layers
        .iter()
        .zip(rows(&limits["min_trace_nm"]))
        .map(|(l, f)| json!({"layer":l,"clearance":f}))
        .collect();
    let rules = json!({"scopes":scopes,"clearance_matrix":[{"a":"pad","b":"track","clearance":limit("pad_trace_nm")}]});
    let mut checked = BTreeSet::new();
    for checks in [&rules, &data["rules"]] {
        let mut hits = vec![];
        geometry::check_copper(&strokes, checks, &mut hits);
        for mut hit in hits {
            let a = hit["object_id"].as_str().unwrap_or_default();
            let b = hit["related_id"].as_str().unwrap_or_default();
            if !ids.contains(a) && !ids.contains(b) || !checked.insert((a.to_owned(), b.to_owned()))
            {
                continue;
            }
            let text = match hit["code"].as_str() {
                Some("COPPER_SHORT") => "铜图形与其他铜箔接触，可能造成短路".to_owned(),
                Some("KEEPOUT") => "铜图形侵入禁布区域".to_owned(),
                _ => format!("铜图形与其他铜箔间距不足 {} nm", hit["required_nm"]),
            };
            hit["reason"] = hit["code"].take();
            hit["code"] = json!("JLC_COPPER_GRAPHIC");
            hit["message"] = json!(text);
            out.push(hit);
        }
    }
}

fn size(edges: &[Value], limits: &Value, out: &mut Vec<Value>) -> Value {
    if edges.is_empty() {
        out.push(issue("JLC_SIZE", "未找到可测量的板框", &Value::Null));
        return Value::Null;
    }
    let dims = [0, 1].map(|i| {
        let mut lo = i64::MAX;
        let mut hi = i64::MIN;
        for xy in edges.iter().flat_map(|e| rows(&e["pts"])) {
            if let Some(x) = xy[i].as_i64() {
                lo = lo.min(x);
                hi = hi.max(x);
            }
        }
        hi.saturating_sub(lo)
    });
    let [x, y] = dims;
    let max = &limits["max_size_nm"];
    if x.min(y) < limit("min_side_nm")
        || x.max(y) > max[0].as_i64().unwrap()
        || x.min(y) > max[1].as_i64().unwrap()
    {
        out.push(issue(
            "JLC_SIZE",
            format!("板框 {x} × {y} nm 超出常规单片尺寸，最小边 3 mm，最大 {max} nm"),
            &Value::Null,
        ));
    }
    json!(dims)
}

pub(super) fn inspect(
    data: &Value,
    layers: &[String],
    limits: &Value,
    settings: &Value,
    out: &mut Vec<Value>,
) -> Value {
    let mut edges = vec![];
    let mut ink = vec![];
    let mut windows = vec![];
    let mut pins = BTreeMap::new();
    for o in objects(data) {
        match o["type"].as_str() {
            Some("outline") => match shape_paths(o, false) {
                Ok(paths) => lines(o, paths, None, 0, "edge", &mut edges),
                Err(e) => out.push(issue("JLC_OUTLINE", e, o)),
            },
            Some("track") => {
                if let Some(i) = stackup::index(layer(o), layers) {
                    minimum(
                        out,
                        "JLC_TRACE",
                        "线宽",
                        o,
                        number(o, "width", 250_000),
                        limits["min_trace_nm"][i].as_i64().unwrap_or_default(),
                    );
                }
            }
            Some("text" | "silk") if !o["layer"].as_str().is_some_and(stackup::is_copper) => {
                silk(o, &mut ink, out);
            }
            Some("pad" | "via") => {
                if let Some(w) = opening(o, &data["rules"], layers) {
                    if let Some(pin) = mask_pin(o, layers) {
                        pins.entry(pin).or_insert_with(Vec::new).push(windows.len());
                    }
                    windows.push(w);
                } else if o["shape"] == "polygon" && o["mask"] != false {
                    out.push(issue("JLC_MASK_SHAPE", "多边形焊盘阻焊开窗无效", o));
                }
            }
            _ => {}
        }
    }
    let size = size(&edges, limits, out);
    graphics(data, layers, limits, &edges, out);
    if let Some(gap) = limits["mask_gap_nm"].as_i64() {
        for indices in pins.values().filter(|v| v.len() > 1) {
            join_openings(&mut windows, indices);
        }
        check_gaps(&windows, gap, "JLC_MASK_GAP", "阻焊开窗间距", false, out);
    }
    for mut w in windows {
        w["net"] = json!("window");
        ink.push(w);
    }
    check_gaps(
        &ink,
        limit("silk_gap_nm"),
        "JLC_SILK_GAP",
        "丝印至开窗距离",
        false,
        out,
    );
    edges.extend(
        objects(data)
            .iter()
            .filter(|o| matches!(o["type"].as_str(), Some("track" | "pad" | "via" | "zone")))
            .map(|o| {
                let mut s = o.clone();
                s["net"] = json!("metal");
                s
            }),
    );
    check_gaps(
        &edges,
        limit("edge_nm"),
        "JLC_EDGE",
        "铜至锣板边距离",
        true,
        out,
    );
    copper(data, layers, limits, settings, out);
    size
}
