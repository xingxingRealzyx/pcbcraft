//! Same-face body overlap. Use the four separating axes of two oriented
//! rectangles. The axis-aligned bounds only reject distant pairs.
use super::{layer_name, rotate};
use serde_json::{Value, json};

// Coordinates are restricted to the native +/- 2 m workspace. Two products
// of this scale times the largest possible distance still fit in i128.
const SCALE: i128 = 1_000_000_000_000;
type Pair = [i128; 2];

fn coordinate(v: &Value) -> Option<i64> {
    v.as_i64().filter(|v| v.unsigned_abs() <= 2_000_000_000)
}
fn pair(v: &Value) -> Option<[i64; 2]> {
    let [x, y] = v.as_array()?.as_slice() else {
        return None;
    };
    Some([coordinate(x)?, coordinate(y)?])
}

pub(super) fn validate(o: &Value) -> Result<(), String> {
    if let Some(size) = o.get("body_size_nm")
        && !pair(size).is_some_and(|p| p[0] > 0 && p[1] > 0)
    {
        return Err("封装 body_size_nm 需要两个正整数纳米值，最大 2 m".into());
    }
    if let Some(offset) = o.get("body_offset_nm")
        && (pair(offset).is_none() || o.get("body_size_nm").is_none())
    {
        return Err("封装 body_offset_nm 需要两个 ±2 m 内的整数纳米值并指定 body_size_nm".into());
    }
    Ok(())
}

/// Local centre and size in nm. Mirror the offset on the back before the
/// caller applies the footprint's rotation. Use the same envelope for routing.
pub(in crate::design) fn local_body(obj: &Value) -> Option<([i64; 2], [i64; 2])> {
    if obj["type"] != "footprint" || obj["dnp"] == true {
        return None;
    }
    let face = layer_name(obj["layer"].as_str().unwrap_or("F.Cu"));
    if !matches!(face, "F.Cu" | "B.Cu") {
        return None;
    }
    let size = if let Some(declared) = obj.get("body_size_nm") {
        pair(declared)?
    } else {
        [coordinate(&obj["w"])?, coordinate(&obj["h"])?]
    };
    if size.iter().any(|&s| s <= 0) {
        return None;
    }
    let mut offset = pair(&obj["body_offset_nm"]).unwrap_or_default();
    if face == "B.Cu" {
        offset[0] = -offset[0];
    }
    Some((offset, size))
}

struct Body<'a> {
    obj: &'a Value,
    side: &'a str,
    size: Pair,
    // In fixed-point nm. Offsets rotate about the footprint origin.
    center: Pair,
    angle: i64,
    // Twice the fixed-point bounds, preserving half-nanometre edges.
    bounds: [i128; 4],
    declared: bool,
}

fn direction(angle: i64) -> Pair {
    let (cos, sin) = rotate((SCALE, 0), angle);
    [cos, sin]
}

impl<'a> Body<'a> {
    fn read(obj: &'a Value) -> Option<Self> {
        let (offset, dims) = local_body(obj)?;
        let [dx, dy] = offset.map(i128::from);
        let size = dims.map(i128::from);
        let angle = obj["rotation"].as_i64().unwrap_or_default().rem_euclid(360);
        let [cos, sin] = direction(angle);
        let center = [
            i128::from(coordinate(&obj["x"])?) * SCALE + dx * cos - dy * sin,
            i128::from(coordinate(&obj["y"])?) * SCALE + dx * sin + dy * cos,
        ];
        let sx = cos.abs() * size[0] + sin.abs() * size[1];
        let sy = sin.abs() * size[0] + cos.abs() * size[1];
        let bounds = [
            2 * center[0] - sx,
            2 * center[1] - sy,
            2 * center[0] + sx,
            2 * center[1] + sy,
        ];
        Some(Self {
            obj,
            side: layer_name(obj["layer"].as_str().unwrap_or("F.Cu")),
            size,
            center,
            angle,
            bounds,
            declared: obj.get("body_size_nm").is_some(),
        })
    }
    // Projection on this rectangle's local axes. Equality is touching.
    fn penetration(&self, other: &Self) -> i128 {
        let dx = self.center[0] - other.center[0];
        let dy = self.center[1] - other.center[1];
        let [cos, sin] = direction(self.angle);
        let [ac, as_] = direction(self.angle - other.angle).map(i128::abs);
        let x = (self.size[0] * SCALE + other.size[0] * ac + other.size[1] * as_) * SCALE
            - 2 * (dx * cos + dy * sin).abs();
        let y = (self.size[1] * SCALE + other.size[1] * ac + other.size[0] * as_) * SCALE
            - 2 * (dy * cos - dx * sin).abs();
        x.min(y)
    }
    fn label(&self) -> &str {
        self.obj["name"]
            .as_str()
            .unwrap_or_else(|| self.obj["id"].as_str().unwrap_or("?"))
    }
    fn report(&self, other: &Self) -> Option<Value> {
        let depth = self.penetration(other).min(other.penetration(self));
        // Fixed-point trigonometry is rounded at 1e-12. Ignore sub-0.05 nm
        // noise from rotating offsets and projecting several metres apart.
        if depth <= SCALE * SCALE / 10 {
            return None;
        }
        let exact = self.declared && other.declared;
        let label = if exact {
            "本体矩形"
        } else {
            "封装包络估算，需复核本体尺寸"
        };
        let scale = SCALE as f64;
        let nm = depth as f64 / (2. * scale * scale);
        Some(json!({
            "severity":if exact{"error"} else {"warning"},"code":"FOOTPRINT_OVERLAP",
            "message":format!("{} 与 {} 在 {} 重叠 {:.4} mm（{label}）",self.label(),other.label(),self.side,nm/1e6),
            "object_id":self.obj["id"],"related_id":other.obj["id"],"layer":self.side,
            "references":[self.label(),other.label()],"penetration_nm":nm,
            "estimated":!exact, "body_sizes_nm":[self.size,other.size],
            "rotations_deg":[self.angle,other.angle]
        }))
    }
}

pub(in crate::design) fn check(objects: &[Value], issues: &mut Vec<Value>) {
    let mut bodies = objects.iter().filter_map(Body::read).collect::<Vec<_>>();
    bodies.sort_by_key(|b| (b.side, b.bounds[0]));
    for (i, body) in bodies.iter().enumerate() {
        for neighbor in &bodies[i + 1..] {
            if neighbor.side != body.side || neighbor.bounds[0] >= body.bounds[2] {
                break;
            }
            if body.bounds[1] < neighbor.bounds[3]
                && neighbor.bounds[1] < body.bounds[3]
                && let Some(issue) = body.report(neighbor)
            {
                issues.push(issue);
            }
        }
    }
}
