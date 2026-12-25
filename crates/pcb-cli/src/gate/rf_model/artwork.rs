//! Native zones are independent filled triangles. Union them before generating
//! EM polygons; an input outline alone would incorrectly short all clearances.
use super::{Result, Stack, center, clip, mm, nm, xy};
use clip::{ClipType, EndType, FillRule, JoinType, Path64, Paths64, Point64, PolyTree64};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub(super) struct Artwork {
    pub layers: Vec<Value>,
    pub vias: Vec<Value>,
    pub reference: Option<usize>,
    pub notes: Value,
}

pub(in crate::gate) fn ring(v: &Value) -> Result<Path64> {
    let mut path = Path64::new();
    for pt in v.as_array().ok_or("轮廓点列表缺失")? {
        let coord = |i: usize| {
            pt[i]
                .as_i64()
                .filter(|x| x.unsigned_abs() < (1 << 48))
                .ok_or("轮廓坐标无效")
        };
        path.push(Point64::new(coord(0)?, coord(1)?));
    }
    let area = clip::area(&path);
    if path.len() < 3 || area.abs() < 1. {
        return Err("铜区或板框轮廓退化".into());
    }
    if area < 0. {
        path.reverse();
    }
    Ok(path)
}

pub(in crate::gate) fn capsule(a: Point64, b: Point64, width: i64) -> Result<Path64> {
    if !(1..10_000_000_000).contains(&width) {
        return Err("铜线宽度无效".into());
    }
    let r = width as f64 / 2.;
    if a == b {
        return Ok(clip::ellipse_point64(a, r, r, 24));
    }
    let mut poly = clip::inflate_paths_64(
        &vec![vec![a, b]],
        r,
        JoinType::Round,
        EndType::Round,
        2.,
        1_000.,
    );
    poly.pop().ok_or_else(|| "圆头线段轮廓生成失败".to_string())
}

pub(in crate::gate) fn land(obj: &Value) -> Result<Path64> {
    let origin = center(obj)?;
    if obj.get("contours").is_some()
        || obj.get("points").is_some()
        || obj.get("drill_offset").is_some()
        || ["drill_offset_x", "drill_offset_y"]
            .iter()
            .any(|k| obj[k].as_i64().unwrap_or(0) != 0)
    {
        return Err("自定义焊盘或偏心孔无法用圆柱模型表示".into());
    }
    if obj["type"] == "via" {
        return capsule(origin, origin, nm(obj, "diameter")?);
    }
    if obj["shape"] == "polygon" || obj.get("polygon_nm").is_some() {
        return ring(&json!(pcb_session::design::polygon_pad_vertices(obj)?));
    }
    let (width, height) = (nm(obj, "w")?, nm(obj, "h")?);
    if !(1..10_000_000_000).contains(&width) || !(1..10_000_000_000).contains(&height) {
        return Err("焊盘宽高超出范围".into());
    }
    let (sin, cos) = obj["rotation"]
        .as_f64()
        .unwrap_or(0.)
        .to_radians()
        .sin_cos();
    let point = |x: i64, y: i64| {
        Point64::new(
            origin.x + (cos * x as f64 - sin * y as f64).round() as i64,
            origin.y + (sin * x as f64 + cos * y as f64).round() as i64,
        )
    };
    let diameter = width.min(height);
    let radius = match obj["shape"].as_str() {
        Some("circle" | "round") if width == height => return capsule(origin, origin, width),
        Some("oval" | "oblong") => {
            let dx = (width - diameter) / 2;
            let dy = (height - diameter) / 2;
            return capsule(point(-dx, -dy), point(dx, dy), diameter);
        }
        Some("roundrect") => {
            let ratio = obj["roundrect_rratio"].as_i64().unwrap_or(250_000);
            if !(0..=500_000).contains(&ratio) {
                return Err("圆角半径超出范围".into());
            }
            (diameter * ratio + 500_000) / 1_000_000
        }
        Some("rect" | "rectangle") | None => 0,
        _ => return Err(format!("EMCraft 导出不支持焊盘形状 {}", obj["shape"])),
    };
    let (dx, dy) = (width / 2 - radius, height / 2 - radius);
    if radius > 0 && (dx == 0 || dy == 0) {
        return capsule(point(-dx, -dy), point(dx, dy), diameter);
    }
    let core = vec![
        point(-dx, -dy),
        point(dx, -dy),
        point(dx, dy),
        point(-dx, dy),
    ];
    if radius == 0 {
        return Ok(core);
    }
    clip::inflate_paths_64(
        &vec![core],
        radius as f64,
        JoinType::Round,
        EndType::Polygon,
        2.,
        1_000.,
    )
    .pop()
    .ok_or_else(|| "圆角焊盘轮廓生成失败".to_string())
}

// Horizontal drive is finite in X. Test its full width on raw same-net fill,
// joining touching scanline intervals across triangle boundaries.
pub(in crate::gate) fn covers(paths: &[Path64], port: Point64, width: f64) -> bool {
    let mut spans = vec![];
    for path in paths {
        let mut xs = vec![];
        for (a, b) in path.iter().zip(path.iter().cycle().skip(1)) {
            if (a.y <= port.y) != (b.y <= port.y) {
                xs.push(
                    a.x as f64 + (port.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64,
                );
            }
        }
        xs.sort_by(f64::total_cmp);
        spans.extend(xs.chunks_exact(2).map(|x| (x[0], x[1])));
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut x = port.x as f64 - width * 500_000.;
    for (lo, hi) in spans {
        if lo <= x + 1e-4 && hi >= x {
            x = hi;
            if x >= port.x as f64 + width * 500_000. - 1e-4 {
                return true;
            }
        }
    }
    false
}

fn faces(paths: &Paths64) -> Vec<clip::PolyFace64> {
    let mut tree = PolyTree64::new();
    clip::boolean_op_tree_64(
        ClipType::Union,
        FillRule::NonZero,
        paths,
        &vec![],
        &mut tree,
    );
    clip::poly_tree_to_faces64(&tree)
}

// A layer list on a plated through pad may explicitly suppress some of its
// inner lands. The conductive barrel still traverses those layers.
fn on_plane(o: &Value, stack: &Stack, index: usize) -> bool {
    o["type"] == "via"
        || o["layers"].as_array().is_none_or(|layers| {
            layers.is_empty()
                || layers.iter().any(|name| {
                    name == "*.Cu"
                        || (name == "F&B.Cu" && (index == 0 || index + 1 == stack.layers.len()))
                        || name
                            .as_str()
                            .and_then(|n| pcb_session::design::stackup::index(n, &stack.layers))
                            == Some(index)
                })
        })
}

pub(in crate::gate) fn layer(
    paths: &Paths64,
    origin: Point64,
    vertices: &mut usize,
) -> Result<Vec<Value>> {
    let mut polygons = Vec::new();
    for p in faces(paths) {
        let mut convert = |path: &Path64| -> Result<Vec<[f64; 2]>> {
            // 1 µm on merged rings, never on the raw triangles: simplifying
            // triangles separately could erase the boundary of a narrow slot.
            let ring = clip::simplify_path(path, 1_000., true);
            let good = ring.len() >= 3 && clip::area(&ring).abs() >= 10.;
            let v = if good { &ring } else { path };
            *vertices += v.len();
            if *vertices > 100_000 {
                return Err("EMCraft 导出超过 10 万个铜轮廓顶点".into());
            }
            Ok(v.iter().copied().map(|q| xy(q, origin)).collect())
        };
        let outer = convert(&p.outer)?;
        let holes = p
            .holes
            .iter()
            .map(&mut convert)
            .collect::<Result<Vec<_>>>()?;
        polygons.push(json!({"outer":outer,"holes":holes}));
    }
    if polygons.is_empty() && !paths.is_empty() {
        return Err("合并后的铜面为空".into());
    }
    Ok(polygons)
}

pub(super) fn convert(
    stack: &Stack,
    objects: &[Value],
    ground: &str,
    port: Point64,
    width: f64,
) -> Result<Artwork> {
    let mut copper = vec![Paths64::new(); stack.layers.len()];
    let mut vias = vec![];
    let mut counts = BTreeMap::<&str, usize>::new();
    let mut reference = None;
    for o in objects {
        let kind = o["type"].as_str().ok_or("图元缺少类型")?;
        if kind == "pad"
            && (o["mount"] == "np_thru_hole"
                || o["plated"] == false && o["drill"].as_i64().unwrap_or(0) > 0)
        {
            *counts.entry("npth").or_default() += 1;
            continue;
        }
        if !matches!(kind, "track" | "pad" | "zone" | "via") {
            if !matches!(kind, "footprint" | "keepout")
                && o["layer"]
                    .as_str()
                    .is_some_and(pcb_session::design::stackup::is_copper)
            {
                return Err(format!("未建模铜层图元 {kind}，请先转换为支持的铜对象"));
            }
            continue;
        }
        *counts.entry(kind).or_default() += 1;
        let (i, j) = stack.span(o)?;
        match kind {
            "zone" => {
                let polys = o["filled_polygons"]
                    .as_array()
                    .filter(|p| !p.is_empty() && o["filled"] == true)
                    .ok_or("铜区未填充，须先按当前布线重铺铜")?;
                *counts.entry("filled_polygons").or_default() += polys.len();
                let start = copper[i].len();
                for polygon in polys {
                    copper[i].push(ring(polygon)?);
                }
                if i > 0 && o["net"] == ground && covers(&copper[i][start..], port, width) {
                    reference = Some(reference.map_or(i, |k: usize| k.min(i)));
                }
            }
            "track" => {
                if o["pts"].is_array() || o["arc"].is_object() || o["mid_x"].is_number() {
                    return Err("暂不支持非直线走线，请先分段".into());
                }
                let end = Point64::new(nm(o, "x2")?, nm(o, "y2")?);
                copper[i].push(capsule(center(o)?, end, nm(o, "width")?)?);
            }
            _ => {
                let path = land(o)?;
                for (offset, plane) in copper[i..=j].iter_mut().enumerate() {
                    if on_plane(o, stack, i + offset) {
                        plane.push(path.clone());
                    }
                }
                if i != j {
                    let drill = nm(o, "drill")?;
                    let drill_x = o["drill_x"].as_i64().unwrap_or(drill);
                    let drill_y = o["drill_y"].as_i64().unwrap_or(drill);
                    if !(35_000..=15_000_000).contains(&drill_x.min(drill_y)) {
                        return Err("过孔和插针的圆柱直径必须在 0.035–15 mm 之间".into());
                    }
                    if drill_x != drill_y {
                        *counts.entry("slotted").or_default() += 1;
                    }
                    let coords = xy(center(o)?, stack.origin);
                    vias.push(json!([
                        coords[0],
                        coords[1],
                        mm(drill_x.min(drill_y)),
                        stack.z[i],
                        stack.z[j]
                    ]));
                }
            }
        }
    }
    if vias.len() > 4096 {
        return Err("EMCraft 铜柱数超过 4096".into());
    }
    let mut layers = vec![];
    let mut vertices = 0;
    for (i, paths) in copper.iter().enumerate() {
        let polygons = layer(paths, stack.origin, &mut vertices)?;
        layers.push(json!({"name":stack.layers[i],"depth_mm":stack.z[i],"polygons":polygons}));
    }
    let notes = json!({"source_objects":counts,"output_vertices":vertices,"barrels":vias.len(),
        "simplification_tolerance_mm":0.001,"circular_lands_sides":24});
    Ok(Artwork {
        layers,
        vias,
        reference,
        notes,
    })
}
