//! Independent paste regions in the footprint's local frame. The layer is a
//! physical face on the board, and the original face in a library model.
use super::{exchange::nm, geometry};
use serde_json::{Value, json};

pub(crate) const MAX_VERTICES: usize = 1024;
pub(crate) const MAX_APERTURES: usize = 4096;
pub(crate) const MAX_TOTAL_VERTICES: usize = 32_768;

type Point = [i64; 2];

pub(crate) struct Aperture {
    pub bottom: bool,
    pub points: Vec<Point>,
}

// Local coordinates are limited to ±2 m and Gerber coordinates to 4.6 mm
// format. Cross products and accumulated areas fit in i128 in either frame.
fn turn(a: Point, b: Point, c: Point) -> i128 {
    let delta = |p: Point, i: usize| i128::from(p[i]) - i128::from(a[i]);
    delta(b, 0) * delta(c, 1) - delta(b, 1) * delta(c, 0)
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    (0..2).all(|i| a[i].min(b[i]) <= c[i].max(d[i]) && c[i].min(d[i]) <= a[i].max(b[i]))
        && turn(a, b, c).signum() * turn(a, b, d).signum() <= 0
        && turn(c, d, a).signum() * turn(c, d, b).signum() <= 0
}

pub(crate) fn validate_polygon(points: &[Point]) -> Result<(), String> {
    let n = points.len();
    if !(3..=MAX_VERTICES).contains(&n) {
        return Err(format!("钢网轮廓需要 3 至 {MAX_VERTICES} 个顶点"));
    }
    let mut area = 0;
    for (i, &a) in points.iter().enumerate() {
        let b = points[(i + 1) % n];
        let c = points[(i + 2) % n];
        if a == b || (turn(a, b, c) == 0 && !(a < b && b < c || c < b && b < a)) {
            return Err("钢网轮廓包含零长度边或折返边".into());
        }
        area += turn([0, 0], a, b);
        for j in i + 2..n {
            if (i != 0 || j + 1 != n) && intersects(a, b, points[j], points[(j + 1) % n]) {
                return Err("钢网轮廓自交或顶点重复".into());
            }
        }
    }
    if area == 0 {
        return Err("钢网轮廓面积为零".into());
    }
    Ok(())
}

pub(crate) fn apertures(owner: &Value) -> Result<Vec<Aperture>, String> {
    let Some(raw) = owner.get("paste_apertures") else {
        return Ok(vec![]);
    };
    let list = raw
        .as_array()
        .filter(|v| v.len() <= MAX_APERTURES)
        .ok_or("paste_apertures 需要有界的钢网开窗数组")?;
    let mut total = 0;
    let mut out = Vec::with_capacity(list.len());
    for item in list {
        let bottom = match item["layer"].as_str() {
            Some("F.Paste") => false,
            Some("B.Paste") => true,
            _ => return Err("钢网开窗层必须是 F.Paste 或 B.Paste".into()),
        };
        let raw = item["points_nm"]
            .as_array()
            .filter(|v| v.len() <= MAX_VERTICES && item.as_object().is_some_and(|o| o.len() == 2))
            .ok_or("钢网开窗仅支持 layer 和单条 points_nm 轮廓")?;
        total += raw.len();
        if total > MAX_TOTAL_VERTICES {
            return Err("钢网开窗顶点总数过多".into());
        }
        let mut points = Vec::with_capacity(raw.len());
        for xy in raw {
            let [x, y] = <Point as serde::Deserialize>::deserialize(xy)
                .map_err(|_| "钢网顶点必须是两个整数纳米坐标")?;
            if x.unsigned_abs().max(y.unsigned_abs()) > 2_000_000_000 {
                return Err("钢网局部坐标超出 ±2 m".into());
            }
            points.push([x, y]);
        }
        validate_polygon(&points)?;
        out.push(Aperture { bottom, points });
    }
    Ok(out)
}

pub(crate) fn overlaps(pad: &Value, aperture: &Aperture) -> Result<bool, String> {
    if pad["mount"] != "smd"
        || pad["layer"]
            != if aperture.bottom {
                "bottom_copper"
            } else {
                "top_copper"
            }
    {
        return Ok(false);
    }
    let local = json!({
        "shape":pad["shape"], "rotation":pad["rotation"], "polygon_nm":pad["polygon_nm"],
        "x":nm(&pad["xy_mm"][0])?, "y":nm(&pad["xy_mm"][1])?,
        "w":nm(&pad["size_mm"][0])?, "h":nm(&pad["size_mm"][1])?
    });
    geometry::pad_overlaps_polygon(&local, &aperture.points)
        .ok_or_else(|| "无法核对钢网与焊盘的重叠区域".into())
}

// Instances store the physical face and local top-view points prior to rotation.
// Reflect them exactly once here so every exporter can use the same polygon.
pub(super) fn flip(owner: &mut Value) -> Result<(), String> {
    if let Some(raw) = owner.get_mut("paste_apertures") {
        for region in raw.as_array_mut().ok_or("钢网开窗必须为数组")? {
            for point in region["points_nm"].as_array_mut().ok_or("钢网轮廓无效")? {
                point[0] = json!(
                    point[0]
                        .as_i64()
                        .and_then(i64::checked_neg)
                        .ok_or("钢网坐标越界")?
                );
            }
            region["layer"] = match region["layer"].as_str() {
                Some("F.Paste") => json!("B.Paste"),
                Some("B.Paste") => json!("F.Paste"),
                _ => return Err("无法翻转无效钢网层".into()),
            };
        }
    }
    Ok(())
}

pub(super) fn project(model: &Value, footprint: &mut Value) -> Result<(), String> {
    if let Some(regions) = model.get("paste_apertures") {
        apertures(model)?;
        footprint["paste_apertures"] = regions.clone();
        if geometry::bottom(model) != geometry::bottom(footprint) {
            flip(footprint)?;
        }
    } else if let Some(fields) = footprint.as_object_mut() {
        fields.remove("paste_apertures");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_simple_unambiguous_integer_contours() {
        assert!(apertures(&json!({})).unwrap().is_empty());
        for invalid in [
            Value::Null,
            json!({"layer":"F.Paste","points_nm":[[0,0],[4,0],[4,4]]}),
            json!([{"layer":"F.Cu","points_nm":[[0,0],[4,0],[4,4]]}]),
            json!([{"layer":"F.Paste","points_nm":[[0,0],[4,0],[4,4]],"holes":[]}]),
            json!([{"layer":"B.Paste","points_nm":[[0,0],[4,0],[4.5,4]]}]),
            json!([{"layer":"B.Paste","points_nm":[[0,0],[4,0],[4,4,5]]}]),
            json!([{"layer":"B.Paste","points_nm":[[0,0],[4,0],[4,2_000_000_001_i64]]}]),
        ] {
            assert!(
                apertures(&json!({"paste_apertures":invalid})).is_err(),
                "{invalid}"
            );
        }
        for points in [
            vec![[0, 0], [3, 0], [3, 0], [3, 3]],
            vec![[0, 0], [3, 0], [2, 0], [2, 2]],
            vec![[0, 0], [3, 0], [2, 2], [1, 0], [0, 2]],
            vec![[0, 0], [4, 3], [0, 2], [5, 0]],
            vec![[0, 0], [1, 1], [2, 2]],
            vec![[0, 0]; MAX_VERTICES + 1],
        ] {
            assert!(validate_polygon(&points).is_err(), "{points:?}");
        }
        let mut concave = [[0, 0], [1, 0], [4, 0], [4, 4], [2, 1], [0, 4]];
        validate_polygon(&concave).unwrap();
        concave.reverse();
        validate_polygon(&concave).unwrap();
    }

    #[test]
    fn positive_intersection_uses_real_rotated_pad_outline() {
        let window = |x, y| Aperture {
            bottom: true,
            points: vec![[x, y], [x + 100, y], [x + 100, y + 100], [x, y + 100]],
        };
        let mut pad = json!({"mount":"smd","layer":"bottom_copper","rotation":90,
            "xy_mm":[0.,0.],"size_mm":[2.,1.],"shape":"rect"});
        assert!(overlaps(&pad, &window(499_999, 900_000)).unwrap());
        assert!(!overlaps(&pad, &window(500_000, 900_000)).unwrap());
        pad["shape"] = json!("oval");
        assert!(!overlaps(&pad, &window(499_999, 900_000)).unwrap());
        assert!(overlaps(&pad, &window(0, 999_999)).unwrap());
        pad["shape"] = json!("circle");
        pad["size_mm"] = json!([1., 1.]);
        assert!(overlaps(&pad, &window(0, 499_999)).unwrap());
        assert!(!overlaps(&pad, &window(0, 500_000)).unwrap());
    }
}
