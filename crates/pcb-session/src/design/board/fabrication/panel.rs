//! Translate physical CAM primitives after a single, verified projection.
//! Copying only board objects would miss aperture rotations, DNP stencil
//! exclusions, via layer spans, poured islands and custom paste windows.
use super::{
    DesignFile, Point, Result, checked_objects,
    drill::Holes,
    gerber::{Format, Layer, Primitive, Stack},
    place, project,
    shape::Aperture,
    verify,
};
use crate::design::panel::{DrillMark, Layout};
use serde_json::{Value, json};
use std::path::Path;

fn shift((x, y): Point, (dx, dy): Point) -> Point {
    (x + dx, y + dy)
}

fn contained(layout: &Layout, op: &Primitive, margin: i64) -> bool {
    match op {
        Primitive::Stroke(d, path) => path.iter().all(|&p| layout.contains(p, d + margin)),
        Primitive::Region(path) => path.iter().all(|&p| layout.contains(p, margin)),
        Primitive::Flash(Aperture::Circle(d), p) => layout.contains(*p, d + margin),
        Primitive::Flash(
            Aperture::Rectangle {
                w,
                h,
                radius,
                rotation,
            },
            p,
        ) => {
            let a = (w - 2 * radius + 1) / 2;
            let b = (h - 2 * radius + 1) / 2;
            [(-a, -b), (-a, b), (a, -b), (a, b)]
                .into_iter()
                .all(|corner| layout.contains(place(*p, corner, *rotation), 2 * radius + margin))
        }
    }
}

fn translated(op: &Primitive, offset: Point) -> Primitive {
    let points = |path: &[Point]| path.iter().map(|&p| shift(p, offset)).collect();
    match op {
        Primitive::Stroke(d, path) => Primitive::Stroke(*d, points(path)),
        Primitive::Region(path) => Primitive::Region(points(path)),
        Primitive::Flash(tool, p) => Primitive::Flash(*tool, shift(*p, offset)),
    }
}

fn check_size(stack: &Stack, holes: &Holes, copies: usize) -> Result<()> {
    let vertices = stack
        .images
        .values()
        .flat_map(|img| &img.0)
        .map(|op| match op {
            Primitive::Flash(_, _) => 1,
            Primitive::Stroke(_, points) | Primitive::Region(points) => points.len(),
        })
        .sum::<usize>();
    if vertices.saturating_mul(copies) > 2_000_000 || holes.len().saturating_mul(copies) > 250_000 {
        return Err("展开的 CAM 超出拼板容量，请减少行列数".into());
    }
    Ok(())
}

fn drill_array(holes: &Holes, count: usize, layout: &Layout, offsets: &[Point]) -> Result<Holes> {
    let mut out = Holes::new(count);
    for (group, tools) in &holes.groups {
        if group.micro || group.span() != (0, count - 1) {
            return Err("拼板暂不支持盲埋孔或微孔".into());
        }
        for (&diameter, cuts) in tools {
            for &(a, b) in cuts {
                if !layout.contains(a, diameter + 400_000)
                    || !layout.contains(b, diameter + 400_000)
                {
                    return Err("单板钻孔或槽距分板边不足 0.2 mm".into());
                }
                for &offset in offsets {
                    let (p, q) = (shift(a, offset), shift(b, offset));
                    let at = ((p.0 + q.0) / 2, (p.1 + q.1) / 2);
                    out.add(
                        at,
                        group.plated,
                        group.micro,
                        group.span(),
                        diameter,
                        (p, q),
                    )?;
                }
            }
        }
    }
    for &at in &layout.tooling {
        out.add(at, false, false, (0, count - 1), layout.drill, (at, at))?;
    }
    Ok(out)
}

pub(in crate::design) fn panel_cam(
    file: &DesignFile,
    layout: &Layout,
    dir: &Path,
) -> Result<(Value, Value, Vec<DrillMark>)> {
    let objects = checked_objects(file)?;
    layout.check_bodies(objects)?;
    let (source, drills) = project(file, objects, true)?;
    check_size(&source, &drills, layout.origins.len())?;
    let offsets = layout
        .origins
        .iter()
        .map(|&(x, y)| (x - layout.source_min.0, y - layout.source_min.1))
        .collect::<Vec<_>>();
    let mut panel = Stack::new(source.layers);
    for (layer, image) in source.images {
        if layer == Layer::Profile {
            continue;
        }
        let margin = if matches!(layer, Layer::Copper(_)) {
            400_000
        } else {
            0
        };
        if image.0.iter().any(|op| !contained(layout, op, margin)) {
            return Err(format!(
                "{} 图形越过板框或不满足分板净距",
                layer.label(&panel.layers).0
            ));
        }
        let expanded = &mut panel.images.entry(layer).or_default().0;
        for &offset in &offsets {
            expanded.extend(image.0.iter().map(|op| translated(op, offset)));
        }
    }
    for points in layout.profile()? {
        panel.draw(&json!({"type":"outline","points":points,"width":50_000}))?;
    }
    panel.complete()?;
    let holes = drill_array(&drills, panel.layers.len(), layout, &offsets)?;
    let mut roles = panel.write(dir, Format::Rs274x)?["file_functions"].take();
    if holes.len() > 0 {
        let groups = holes.write(dir)?;
        for group in groups["drill_groups"].as_array().ok_or("缺少钻孔层组")? {
            roles[group["file"].as_str().ok_or("缺少孔组文件名")?] = group["file_function"].clone();
        }
    }
    let mut cam = verify::check(panel, &holes, dir)?;
    if cam["valid"] != true
        || cam["profile_bounds_nm"] != json!([0, 0, layout.width, layout.height])
        || cam["holes"] != drills.len() * offsets.len() + layout.tooling.len()
    {
        return Err("拼板轮廓、加工层或钻孔回读不一致".into());
    }
    let mut tools = Vec::new();
    for (group, items) in &holes.groups {
        for (&diameter, cuts) in items {
            tools.push(json!({"plated":group.plated,"diameter_nm":diameter,"count":cuts.len(),"slots":cuts.iter().filter(|(a,b)|a!=b).count()}));
        }
    }
    cam["tools"] = json!(tools);
    Ok((cam, roles, drills.tools(0).collect()))
}
