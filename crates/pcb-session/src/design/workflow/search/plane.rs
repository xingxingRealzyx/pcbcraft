//! Try both sides of a reference-plane void without modifying the plane.
//! In particular a physically empty reference layer has no route to offer.
//! Projection here is only a pre-filter. Trial acceptance uses a fresh refill.
use crate::design::{engineering, geometry};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashSet};
use uuid::Uuid;

type Point = [i64; 2];

fn rows(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

struct Line<'a> {
    object: &'a Value,
    net: &'a str,
    face: &'a str,
    axis: usize,
    a: Point,
    b: Point,
    width: i64,
}
impl<'a> Line<'a> {
    fn read(o: &'a Value) -> Option<Self> {
        if o["type"] != "track" || !engineering::replaceable_copper(o) {
            return None;
        }
        let coord = |key: &str| {
            o[key]
                .as_i64()
                .filter(|v| v.unsigned_abs() <= 2_000_000_000)
        };
        let a = [coord("x")?, coord("y")?];
        let b = [coord("x2")?, coord("y2")?];
        let axis = usize::from(a[0] == b[0]);
        if a == b || a[1 - axis] != b[1 - axis] {
            return None;
        }
        Some(Self {
            object: o,
            net: o["net"].as_str()?,
            face: geometry::layer_name(o["layer"].as_str()?),
            axis,
            a: a.min(b),
            b: b.max(a),
            width: coord("width")?.max(1),
        })
    }

    fn path(&self, shift: i64) -> Option<Vec<Value>> {
        let (k, w) = (self.axis, self.width);
        if self.b[k] - self.a[k] < 2 * shift.abs() + w {
            return None;
        }
        let (mut p, mut q) = (self.a, self.b);
        p[k] += shift.abs();
        q[k] -= shift.abs();
        p[1 - k] += shift;
        q[1 - k] += shift;
        Some(
            [self.a, p, q, self.b]
                .windows(2)
                .enumerate()
                .map(|(i, ends)| {
                    let id = Uuid::new_v5(
                        &Uuid::NAMESPACE_OID,
                        format!("plane/{}/{shift}/{i}", self.object["id"]).as_bytes(),
                    );
                    json!({"id":id,"type":"track","layer":self.face,"net":self.net,"width":w,
                "x":ends[0][0],"y":ends[0][1],"x2":ends[1][0],"y2":ends[1][1]})
                })
                .collect(),
        )
    }
}

fn sweep(
    data: &Value,
    scene: &Value,
    lines: &[&Line<'_>],
    reference: &str,
    side: &str,
) -> Vec<Value> {
    let remove: BTreeSet<_> = lines
        .iter()
        .filter_map(|l| l.object["id"].as_str())
        .collect();
    if remove.len() != lines.len()
        || rows(&data["objects"])
            .any(|o| o["parent"].as_str().is_some_and(|id| remove.contains(id)))
    {
        return vec![];
    }
    let omit: HashSet<_> = remove.iter().map(|s| (*s).to_owned()).collect();
    let cost = engineering::plane_cost(data, reference, side);
    let source: Vec<_> = lines.iter().map(|l| l.object.clone()).collect();
    let Some(initial) = cost(&source).filter(|v| *v > 0) else {
        return vec![];
    };
    let gap = data["rules"]["clearance"].as_i64().unwrap_or_default();
    let check = geometry::route_check(scene, &omit, gap);
    let step = (lines[0].width / 2).max(50_000);
    let mut ranked = vec![];
    for sign in [-1, 1] {
        let mut smallest = initial;
        for i in [1, 2, 3, 4, 5, 6, 8, 10, 12, 16, 20, 24, 32, 40, 48] {
            let shift = i * step * sign;
            let Some(paths) = lines
                .iter()
                .map(|l| l.path(shift))
                .collect::<Option<Vec<_>>>()
            else {
                break;
            };
            let add: Vec<_> = paths.into_iter().flatten().collect();
            let Some(miss) = cost(&add).filter(|value| *value < smallest) else {
                continue;
            };
            if !check(&add) {
                continue;
            }
            smallest = miss;
            let name = format!("参考铜绕障 · {} 线 · {shift} nm", lines.len());
            ranked.push((
                miss,
                shift.abs(),
                json!({"name":name,"remove_ids":remove,"add":add}),
            ));
            if miss == 0 {
                break;
            }
        }
    }
    ranked.sort_by_key(|(gap, d, _)| (*gap, *d));
    ranked.into_iter().take(2).map(|(_, _, p)| p).collect()
}

fn options(
    data: &Value,
    scene: &Value,
    pair: &Value,
    span: &Value,
    allowed: Option<&BTreeSet<String>>,
) -> Option<Vec<Value>> {
    let objects = &data["objects"];
    let trace = Line::read(rows(objects).find(|o| o["id"] == span["object_id"])?)?;
    let reference = pair["reference_net"].as_str()?;
    let face = span["reference_layer"].as_str().filter(|s| !s.is_empty())?;
    let permitted = |net: &str| {
        allowed.is_none_or(|nets| nets.contains(net))
            && !engineering::is_power_or_ground(data, net)
            && engineering::automatic_layer(data, net, trace.face)
    };
    if !permitted(trace.net) {
        return None;
    }
    // An antipad immediately at an endpoint cannot be fixed by moving the
    // middle of a trace. The via optimizer handles those separately.
    for p in rows(&span["locations_nm"]) {
        let point = [p[0].as_i64()?, p[1].as_i64()?];
        if point == trace.a || point == trace.b {
            return None;
        }
    }
    let mate = if pair["positive"] == trace.net {
        pair["negative"].as_str()?
    } else {
        pair["positive"].as_str()?
    };
    let mut out = vec![];
    let axis = trace.axis;
    if permitted(mate)
        && let Some(other) = rows(objects)
            .filter(|o| o["net"] == mate)
            .filter_map(Line::read)
            .filter(|m| {
                m.face == trace.face
                    && m.axis == axis
                    && m.width == trace.width
                    && m.a[axis] == trace.a[axis]
                    && m.b[axis] == trace.b[axis]
            })
            .min_by_key(|m| m.a[1 - axis].abs_diff(trace.a[1 - axis]))
    {
        out.extend(sweep(data, scene, &[&trace, &other], reference, face));
    }
    out.extend(sweep(data, scene, &[&trace], reference, face));
    Some(out)
}

pub(super) fn proposals(
    data: &Value,
    baseline: &Value,
    pairs: &[Value],
    allowed: Option<&BTreeSet<String>>,
    limit: usize,
) -> Vec<Value> {
    let mut out = vec![];
    let mut visited = BTreeSet::new();
    let mut scene = None;
    for report in rows(&baseline["pair_analysis"]) {
        let Some(pair) = pairs.iter().find(|p| p["name"] == report["name"]) else {
            continue;
        };
        for span in rows(&report["nets"]).flat_map(|net| rows(&net["unreferenced_spans"])) {
            if out.len() >= limit || visited.len() >= 16 {
                break;
            }
            if !visited.insert(span["object_id"].as_str().unwrap_or_default()) {
                continue;
            }
            if let Some(options) = options(
                data,
                scene.get_or_insert_with(|| engineering::routing_scene(data)),
                pair,
                span,
                allowed,
            ) {
                out.extend(options);
            }
        }
    }
    out.truncate(limit);
    out
}
