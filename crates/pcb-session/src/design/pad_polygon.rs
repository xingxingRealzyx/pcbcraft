//! One filled copper contour in the pad's unrotated, right-handed local frame.
//! The centre is the routing anchor. Width and height only bound the contour.
use super::{exchange, paste};
use clipper2_rust::{self as clip, EndType, JoinType, Path64, Point64};
use serde_json::Value;

type Point = [i64; 2];

fn path(points: &[Point]) -> Path64 {
    points.iter().map(|&[x, y]| Point64::new(x, y)).collect()
}

pub(super) fn local(pad: &Value) -> Result<Vec<Point>, String> {
    let points = pad["polygon_nm"]
        .as_array()
        .filter(|a| (3..=paste::MAX_VERTICES).contains(&a.len()))
        .ok_or("多边形焊盘需要 3 到 1024 个顶点")?;
    points
        .iter()
        .map(|xy| {
            let p = <Point as serde::Deserialize>::deserialize(xy)
                .map_err(|_| "多边形焊盘的局部坐标必须是整数纳米对")?;
            if p.iter().any(|v| v.unsigned_abs() > 1_000_000_000) {
                return Err("多边形焊盘局部坐标超出范围".into());
            }
            Ok(p)
        })
        .collect()
}

pub(super) fn envelope(points: &[Point]) -> Point {
    [0, 1].map(|i| points.iter().map(|p| p[i].abs() * 2).max().unwrap_or(0))
}

fn check(points: &[Point]) -> Result<(), String> {
    paste::validate_polygon(points).map_err(|e| e.replace("钢网", "焊盘"))
}

pub(crate) fn count_vertices(count: &mut usize, pad: &Value) -> Result<(), String> {
    if let Some(ring) = pad["polygon_nm"].as_array() {
        *count = count.saturating_add(ring.len());
        if *count > paste::MAX_TOTAL_VERTICES {
            return Err("单个封装的焊盘轮廓顶点总数过多".into());
        }
    }
    Ok(())
}

pub(crate) fn validate_land(pad: &Value) -> Result<(), String> {
    if pad["shape"] == "polygon" || pad.get("polygon_nm").is_some() {
        validate(
            pad,
            exchange::nm(&pad["size_mm"][0])?,
            exchange::nm(&pad["size_mm"][1])?,
        )?;
    }
    Ok(())
}

pub(super) fn validate(pad: &Value, w: i64, h: i64) -> Result<(), String> {
    if pad["shape"] != "polygon" {
        return if pad.get("polygon_nm").is_some() {
            Err("只有多边形焊盘可声明 polygon_nm".into())
        } else {
            Ok(())
        };
    }
    if pad.get("mount").is_some_and(|v| v != "smd")
        || [
            "drill",
            "drill_x",
            "drill_y",
            "drill_mm",
            "drill_x_mm",
            "drill_y_mm",
            "roundrect_rratio",
            "contours",
            "points",
        ]
        .iter()
        .any(|k| pad.get(k).is_some())
    {
        return Err("多边形焊盘仅支持无孔的单轮廓贴片铜盘".into());
    }
    let points = local(pad)?;
    check(&points)?;
    if envelope(&points) != [w, h] {
        return Err("多边形焊盘尺寸与局部顶点包络不一致".into());
    }
    if clip::point_in_polygon(Point64::new(0, 0), &path(&points))
        != clip::PointInPolygonResult::IsInside
    {
        return Err("多边形焊盘的布线锚点必须位于铜内".into());
    }
    for key in ["solder_mask_margin", "solder_paste_margin"] {
        if let Some(value) = pad.get(key) {
            offset(
                &points,
                value.as_i64().ok_or("多边形开窗扩展量须为整数纳米")?,
            )?;
        }
    }
    Ok(())
}

/// CAM and mask DFM must use precisely the same offset. Never reinterpret
/// split paths or holes as positive copper. Integer nm up to the final plot.
pub(super) fn offset(points: &[Point], margin: i64) -> Result<Vec<Point>, String> {
    if margin == 0 {
        return Ok(points.to_vec());
    }
    if margin.unsigned_abs() >= 5_000_000_000 {
        return Err("多边形开窗扩展量越界".into());
    }
    let mut paths = clip::inflate_paths_64(
        &vec![path(points)],
        margin as f64,
        JoinType::Round,
        EndType::Polygon,
        2.,
        100.,
    );
    if paths.len() != 1 {
        return Err("多边形开窗消失、分裂或形成内孔".into());
    }
    let outline: Vec<_> = paths
        .pop()
        .unwrap()
        .into_iter()
        .map(|p| [p.x, p.y])
        .collect();
    check(&outline)?;
    Ok(outline)
}

/// Return a pad-shaped mask/paste projection for distance predicates.
/// An expanded contour may be asymmetric or no longer contain the original
/// routing anchor. This is an analysis shape, not an editable copper pad.
pub(super) fn expanded(pad: &Value, margin: i64) -> Result<Value, String> {
    let points = offset(&local(pad)?, margin)?;
    let [w, h] = envelope(&points);
    let mut result = pad.clone();
    result["polygon_nm"] = serde_json::json!(points);
    result["w"] = w.into();
    result["h"] = h.into();
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_contours_refuse_invalid_frames_and_ambiguous_geometry() {
        let pad = json!({"shape":"polygon","mount":"smd","size_mm":[2,1],
            "polygon_nm":[[-1_000_000,-500_000],[1_000_000,0],[-1_000_000,500_000]]});
        validate_land(&pad).unwrap();
        for (key, invalid) in [
            ("size_mm", json!([2, 2])),
            ("mount", json!("thru_hole")),
            ("drill_mm", json!(0.2)),
            ("shape", json!("rect")),
            ("polygon_nm", json!([[0.5, 1], [1, 0], [0, 0]])),
            ("polygon_nm", json!([[0, 1, 2], [1, 0], [0, 0]])),
            ("solder_paste_margin", json!(-600_000)),
        ] {
            let mut p = pad.clone();
            p[key] = invalid;
            assert!(validate_land(&p).is_err(), "{key}");
        }
    }

    #[test]
    fn shrinking_a_narrow_bridge_cannot_silently_discard_an_island() {
        let path = [
            [-400_000, -300_000],
            [-100_000, -300_000],
            [-100_000, -10_000],
            [100_000, -10_000],
            [100_000, -300_000],
            [400_000, -300_000],
            [400_000, 300_000],
            [100_000, 300_000],
            [100_000, 10_000],
            [-100_000, 10_000],
            [-100_000, 300_000],
            [-400_000, 300_000],
        ];
        assert!(offset(&path, -5_000).is_ok());
        assert!(offset(&path, -15_000).is_err());
    }
}
