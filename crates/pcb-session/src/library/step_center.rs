//! Estimate the centre of the upper body of a registered, flat STEP part.
//! The vertex envelope is a placement hint, never a certified vacuum pick point.
//! Only accept single-frame metric B-reps. Do not treat curve control points,
//! construction points or the model's origin as the component envelope.
use super::{component, validation};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

type Point = [f64; 3];

#[derive(Clone, Copy, Debug)]
pub(crate) struct StepCenter {
    pub local_mm: [f64; 2],
    pub tolerance_mm: f64,
}

fn id(s: &str) -> Option<u64> {
    s.trim().strip_prefix('#')?.parse().ok()
}

fn args<'a>(row: &'a str, class: &str) -> Option<&'a str> {
    let tail = row
        .strip_prefix(class)?
        .trim()
        .strip_prefix('(')?
        .trim()
        .strip_suffix(')')?;
    // Skip the entity name, including embedded commas.
    let (_, fields) = tail.rsplit_once('\'')?;
    fields.trim().strip_prefix(',').map(str::trim)
}

type Records<'a> = HashMap<u64, &'a str>;

fn members(fields: &str) -> Option<Vec<u64>> {
    let (list, _) = fields.strip_prefix('(')?.split_once(')')?;
    let ids: Vec<_> = list.split(',').map(id).collect::<Option<_>>()?;
    (!ids.is_empty()).then_some(ids)
}

// Follow only topology owned by a solid. Even a real EDGE_CURVE can be an
// auxiliary sketch, an annotation or part of an unused representation.
fn shell_edges(rows: &Records<'_>, shell: u64, edges: &mut HashSet<u64>) -> Option<()> {
    for face in members(args(rows.get(&shell)?, "CLOSED_SHELL")?)? {
        for bound in members(args(rows.get(&face)?, "ADVANCED_FACE")?)? {
            let row = rows.get(&bound)?;
            let fields = args(row, "FACE_OUTER_BOUND").or_else(|| args(row, "FACE_BOUND"))?;
            let wire = id(fields.split_once(',')?.0)?;
            for edge in members(args(rows.get(&wire)?, "EDGE_LOOP")?)? {
                let oriented = args(rows.get(&edge)?, "ORIENTED_EDGE")?;
                edges.insert(id(oriented.split(',').nth(2)?)?);
            }
        }
    }
    Some(())
}

fn vertex(rows: &Records<'_>, v: u64) -> Option<Point> {
    let coord = id(args(rows.get(&v)?, "VERTEX_POINT")?)?;
    let xyz = args(rows.get(&coord)?, "CARTESIAN_POINT")?
        .strip_prefix('(')?
        .strip_suffix(')')?;
    let mut values = xyz.split(',');
    let mut p = [0.; 3];
    for n in &mut p {
        *n = values.next()?.trim().parse::<f64>().ok()?;
    }
    values.next().is_none().then_some(p)
}

fn vertices(raw: &str) -> Option<Vec<Point>> {
    // A mapped item or a placement chain needs a complete assembly reader.
    if [
        "TRANSFORMATION",
        "MAPPED_ITEM",
        "REPRESENTATION_MAP",
        "ASSEMBLY_USAGE",
        "CONVERSION_BASED_UNIT",
        "/*",
    ]
    .iter()
    .any(|k| raw.contains(k))
    {
        return None;
    }
    let mut rows = Records::new();
    let mut mm = false;
    let mut shape = None;
    for record in raw.split(';') {
        let Some((key, row)) = record.trim().split_once('=') else {
            continue;
        };
        let row = row.trim();
        if row.starts_with("ADVANCED_BREP_SHAPE_REPRESENTATION") {
            if shape.replace(row).is_some() {
                return None;
            }
        } else if row.contains("LENGTH_UNIT") {
            if !row
                .split_ascii_whitespace()
                .collect::<String>()
                .contains("SI_UNIT(.MILLI.,.METRE.)")
            {
                return None;
            }
            mm = true;
        }
        if rows.insert(id(key)?, row).is_some() {
            return None;
        }
    }
    let mut edges = HashSet::new();
    for item in members(args(shape?, "ADVANCED_BREP_SHAPE_REPRESENTATION")?)? {
        let row = rows.get(&item)?;
        if !row.starts_with("AXIS2_PLACEMENT_3D") {
            let shell = id(args(row, "MANIFOLD_SOLID_BREP")?)?;
            shell_edges(&rows, shell, &mut edges)?;
        }
    }
    let mut ends = HashSet::new();
    for edge in edges {
        let mut fields = args(rows.get(&edge)?, "EDGE_CURVE")?.split(',');
        ends.insert(id(fields.next()?)?);
        ends.insert(id(fields.next()?)?);
    }
    if !mm || ends.len() < 4 {
        return None;
    }
    ends.into_iter().map(|v| vertex(&rows, v)).collect()
}

fn midpoint(points: &[Point], min_z: f64) -> Option<[f64; 2]> {
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let mut count = 0;
    for p in points.iter().filter(|p| p[2] >= min_z) {
        count += 1;
        for axis in 0..2 {
            min[axis] = min[axis].min(p[axis]);
            max[axis] = max[axis].max(p[axis]);
        }
    }
    if count < 4 || min[0] >= max[0] || min[1] >= max[1] {
        return None;
    }
    Some([min[0].midpoint(max[0]), min[1].midpoint(max[1])])
}

// The parts audit validates the contact anchors against this footprint before
// export. Work in that same registration frame, before board rotation/mirroring.
pub(crate) fn step_center(bundle: &Value) -> Option<StepCenter> {
    let body = &bundle["manifest"]["facets"]["body"];
    if body["status"] != "ready"
        || body["mount_side"] != "top"
        || body["coordinate_unit"] != "mm"
        || body["rotation_unit"] != "deg"
        || body["rotation_order"] != "XYZ"
        || body["contact_anchors"].as_array()?.is_empty()
    {
        return None;
    }
    let raw = component::contents(bundle, "body").ok()?;
    let transform = validation::body_transform(body).ok()?;
    let mut points = vertices(raw)?;
    let mut height: f64 = 0.;
    for p in &mut points {
        *p = transform(*p);
        if p.iter().any(|v| !v.is_finite() || v.abs() > 2000.) {
            return None;
        }
        height = height.max(p[2]);
    }
    let tol = body["registration_tolerance_mm"].as_f64()?;
    if tol <= 0. || height <= 0. {
        return None;
    }
    // The highest points alone can be a raised logo. Include the upper half
    // and reject a centre sensitive to leads below or a stepped top above.
    let [x, y] = midpoint(&points, height / 2.)?;
    for z in [height / 3., height * 0.75] {
        let [u, v] = midpoint(&points, z)?;
        if (x - u).hypot(y - v) > tol {
            return None;
        }
    }
    Some(StepCenter {
        local_mm: [x, y],
        tolerance_mm: tol,
    })
}
