//! Optional DRC rule for true two-segment copper bends. Junctions and terminal
//! contacts are excluded because a pad, via, or branch is not a trace corner.
use super::{Value, end, geometry, json, layer, n, routing, rows, xy};
use std::collections::BTreeMap;

type Point = [i64; 2];
#[derive(Clone, Copy)]
struct Segment<'a> {
    object: &'a Value,
    a: Point,
    b: Point,
}

fn valid_point(p: Point) -> bool {
    p.into_iter().all(|v| v.unsigned_abs() <= 2_000_000_000)
}
fn delta(a: Point, b: Point) -> [i128; 2] {
    [
        i128::from(a[0]) - i128::from(b[0]),
        i128::from(a[1]) - i128::from(b[1]),
    ]
}
fn contains(s: Segment<'_>, p: Point) -> bool {
    let d = delta(s.b, s.a);
    let q = delta(p, s.a);
    d[0] * q[1] == d[1] * q[0]
        && p[0] >= s.a[0].min(s.b[0])
        && p[0] <= s.a[0].max(s.b[0])
        && p[1] >= s.a[1].min(s.b[1])
        && p[1] <= s.a[1].max(s.b[1])
}

fn terminal_at(data: &Value, net: &str, l: &str, p: Point, width: i64) -> bool {
    // Testing the circular copper end cap also catches a connection whose
    // centre is just outside the pad. Unknown shapes are conservative.
    let cap = json!({"type":"pad","shape":"circle","net":net,"layer":l,
        "x":p[0],"y":p[1],"w":width.max(1),"h":width.max(1)});
    rows(data)
        .filter(|o| matches!(o["type"].as_str(), Some("pad" | "via")))
        .filter(|o| o["net"] == net && routing::on_layer(o, l))
        .any(|o| {
            if geometry::covers(o, p) {
                return true;
            }
            let (hits, unknown) = geometry::connectivity_contacts(&[o.clone(), cap.clone()], &[]);
            !hits.is_empty() || !unknown.is_empty()
        })
}

pub(super) fn audit(data: &Value, issues: &mut Vec<Value>) {
    if data["rules"]["avoid_right_angles"] != true {
        return;
    }
    let mut faces: BTreeMap<(&str, &str), Vec<Segment<'_>>> = BTreeMap::new();
    let mut arcs: BTreeMap<(&str, &str), Vec<Point>> = BTreeMap::new();
    for o in rows(data).filter(|o| o["type"] == "track") {
        let Some(net) = o["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let key = (net, layer(o));
        if o.get("mid_x").is_some() || o.get("mid_y").is_some() {
            arcs.entry(key).or_default().extend([xy(o), end(o)]);
            continue;
        }
        let points = if let Some(pts) = o["pts"].as_array() {
            let parsed: Option<Vec<_>> = pts
                .iter()
                .map(|p| Some([p[0].as_i64()?, p[1].as_i64()?]))
                .collect();
            let Some(points) = parsed else { continue };
            points
        } else {
            vec![xy(o), end(o)]
        };
        for p in points.windows(2) {
            if p[0] != p[1] && valid_point(p[0]) && valid_point(p[1]) {
                faces.entry(key).or_default().push(Segment {
                    object: o,
                    a: p[0],
                    b: p[1],
                });
            }
        }
    }
    for ((net, l), segments) in faces {
        let mut endpoints: BTreeMap<Point, Vec<usize>> = BTreeMap::new();
        for (i, s) in segments.iter().enumerate() {
            endpoints.entry(s.a).or_default().push(i);
            endpoints.entry(s.b).or_default().push(i);
        }
        for (p, ids) in endpoints {
            if ids.len() != 2 || arcs.get(&(net, l)).is_some_and(|v| v.contains(&p)) {
                continue;
            }
            // A branch or overlapping segment may meet the vertex in the
            // middle of a segment, rather than at an endpoint.
            if segments
                .iter()
                .enumerate()
                .any(|(i, s)| !ids.contains(&i) && contains(*s, p))
            {
                continue;
            }
            let a = segments[ids[0]];
            let b = segments[ids[1]];
            let da = delta(if a.a == p { a.b } else { a.a }, p);
            let db = delta(if b.a == p { b.b } else { b.a }, p);
            if da[0] * db[0] + da[1] * db[1] != 0 {
                continue;
            }
            let width = n(a.object, "width", 250_000).max(n(b.object, "width", 250_000));
            if terminal_at(data, net, l, p, width) {
                continue;
            }
            issues.push(json!({"code":"RIGHT_ANGLE","severity":"error",
                "message":format!("{net} 走线存在 90° 转角"),"net":net,"layer":l,
                "object_id":a.object["id"],"related_id":b.object["id"],"corner_nm":p,"locations_nm":[p]}));
        }
    }
}
