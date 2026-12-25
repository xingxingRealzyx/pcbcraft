//! Native placement is defined in a top view of the board. Reverse the library
//! X axis on the back, then rotate counterclockwise about the footprint origin.
use super::{bottom, field_nm, layer_name, rotate};
use serde_json::{Value, json};

fn angle(v: &Value) -> i64 {
    field_nm(v, "rotation", 0).rem_euclid(360)
}

pub(in crate::design) struct Placement {
    mirror: bool,
    degrees: i64,
}

impl Placement {
    pub(in crate::design) fn of(fp: &Value) -> Self {
        Self {
            mirror: bottom(fp),
            degrees: angle(fp),
        }
    }

    // Compose the new placement with the inverse of the old one. Reflection
    // reverses rotation, so a face change needs the SUM of the angles. Only
    // round once, including when translating and rotating in the same edit.
    fn between(from: &Value, to: &Value) -> Self {
        let mirror = bottom(from) != bottom(to);
        let degrees = angle(to) + if mirror { angle(from) } else { -angle(from) };
        Self {
            mirror,
            degrees: degrees.rem_euclid(360),
        }
    }

    pub(in crate::design) fn offset(&self, (x, y): (i128, i128)) -> (i128, i128) {
        rotate((if self.mirror { -x } else { x }, y), self.degrees)
    }

    pub(in crate::design) fn orientation(&self, pad: &Value) -> i64 {
        (self.degrees + if self.mirror { -angle(pad) } else { angle(pad) }).rem_euclid(360)
    }
}

fn opposite(name: &str) -> Option<&'static str> {
    Some(match name {
        "Top Silkscreen" => "Bottom Silkscreen",
        "Bottom Silkscreen" => "Top Silkscreen",
        "Top Overlay" => "Bottom Overlay",
        "Bottom Overlay" => "Top Overlay",
        "Top Layer" => "Bottom Layer",
        "Bottom Layer" => "Top Layer",
        "Top" => "Bottom",
        "Bottom" => "Top",
        "top_copper" => "bottom_copper",
        "bottom_copper" => "top_copper",
        "F.Cu" => "B.Cu",
        "B.Cu" => "F.Cu",
        "F.SilkS" => "B.SilkS",
        "B.SilkS" => "F.SilkS",
        "F.Silkscreen" => "B.Silkscreen",
        "B.Silkscreen" => "F.Silkscreen",
        "F.Mask" => "B.Mask",
        "B.Mask" => "F.Mask",
        "F.Paste" => "B.Paste",
        "B.Paste" => "F.Paste",
        "F.Fab" => "B.Fab",
        "B.Fab" => "F.Fab",
        "F.CrtYd" => "B.CrtYd",
        "B.CrtYd" => "F.CrtYd",
        _ => return None,
    })
}

// Used by both object edits and ECO projection. Child coordinates are already
// in board space. Drill axes stay in the pad frame, including slotted holes.
pub(in crate::design) fn project_child(
    child: &mut Value,
    from: &Value,
    to: &Value,
) -> Result<(), String> {
    let t = Placement::between(from, to);
    let coord = |v: &Value, k: &str| i128::from(field_nm(v, k, 0));
    let transform = |x: &Value, y: &Value| -> Result<[i64; 2], String> {
        let x = i128::from(x.as_i64().ok_or("子图元 X 坐标无效")?);
        let y = i128::from(y.as_i64().ok_or("子图元 Y 坐标无效")?);
        let (dx, dy) = t.offset((x - coord(from, "x"), y - coord(from, "y")));
        Ok([
            i64::try_from(coord(to, "x") + dx).map_err(|_| "X 坐标超出范围")?,
            i64::try_from(coord(to, "y") + dy).map_err(|_| "Y 坐标超出范围")?,
        ])
    };
    for (x, y) in [("x", "y"), ("x2", "y2"), ("mid_x", "mid_y")] {
        if child.get(x).is_some() || child.get(y).is_some() {
            let [a, b] = transform(&child[x], &child[y])?;
            child[x] = json!(a);
            child[y] = json!(b);
        }
    }
    if let Some(points) = child.get_mut("points").and_then(Value::as_array_mut) {
        for p in points {
            *p = json!(transform(&p[0], &p[1])?);
        }
    }
    // Reflect the pad-local contour as well as its centre. Local rotation
    // reverses on reflection, as handled by Placement::orientation below.
    if t.mirror && child["type"] == "pad" && child["shape"] == "polygon" {
        for point in child["polygon_nm"]
            .as_array_mut()
            .ok_or("多边形焊盘缺少局部轮廓")?
        {
            let x = point[0]
                .as_i64()
                .and_then(i64::checked_neg)
                .ok_or("焊盘轮廓 X 坐标无法镜像")?;
            point[0] = json!(x);
        }
    }
    if child.get("rotation").is_some()
        || (t.degrees != 0 && matches!(child["type"].as_str(), Some("pad" | "text")))
    {
        child["rotation"] = json!(t.orientation(child));
    }
    if t.mirror
        && child["type"] == "text"
        && let Some(flag) = child["mirrored"].as_bool()
    {
        child["mirrored"] = json!(!flag);
    }
    if from["layer"] != to["layer"] {
        let face = child["layer"].as_str().unwrap_or_default();
        if matches!(layer_name(face), "F.Cu" | "B.Cu")
            && bottom(child) == bottom(from)
            && to["layer"].is_string()
        {
            child["layer"] = to["layer"].clone();
        } else if t.mirror
            && let Some(layer) = opposite(face)
        {
            child["layer"] = json!(layer);
        }
    }
    Ok(())
}
