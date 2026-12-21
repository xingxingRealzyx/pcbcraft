//! Expand explicit tip offsets before hashing a study or a plan. Preserve the
//! order and all other coordinates, including the feed and short.
use super::{Candidate, FillRule, Result, Value, artwork, clip, json, nm, point, validate};
use serde::Deserialize;
use std::collections::BTreeSet;

fn move_tip(c: &Candidate, raw: &Value, offset: f64) -> Result<Value> {
    let (last_track, track) = c
        .tracks
        .iter()
        .enumerate()
        .next_back()
        .ok_or("没有末端走线")?;
    let end = track.points_mm.len() - 1;
    let start = track.points_mm[end - 1];
    let tip = track.points_mm[end];
    let delta = [tip[0] - start[0], tip[1] - start[1]];
    let len = delta[0].hypot(delta[1]);
    if len + offset < 0.000_001 || offset.abs() > 500. {
        return Err("天线末段不能缩至零、反向或超出板框".into());
    }
    let to = [0, 1].map(|i| nm(tip[i] + delta[i] / len * offset) as f64 / 1e6);
    let extension = artwork::capsule(point(tip), point(to), nm(track.width_mm))?;
    let swept = vec![extension];
    for (index, leg) in c.tracks.iter().enumerate() {
        for (i, ab) in leg.points_mm.windows(2).enumerate() {
            if index == last_track && i + 1 == end {
                continue;
            }
            let other = vec![artwork::capsule(
                point(ab[0]),
                point(ab[1]),
                nm(leg.width_mm),
            )?];
            if !clip::intersect_64(&swept, &other, FillRule::NonZero).is_empty() {
                return Err("末端扫描会触及另一段铜线，须改用独立轨迹".into());
            }
        }
    }
    if let Some([x, y, side]) = c.short_mm {
        let area = super::rect([x - side / 2., y - side / 2., x + side / 2., y + side / 2.]);
        if !clip::intersect_64(&swept, &vec![area], FillRule::NonZero).is_empty() {
            return Err("末端扫描不得改变接地短接".into());
        }
    }
    let mut option = raw.clone();
    option["name"] = json!(format!("{} {offset:+} mm", c.name));
    option["tracks"][last_track]["points_mm"][end] = json!(to);
    Ok(option)
}

pub(in crate::gate) fn expand(params: &mut Value) -> Result<()> {
    let Some(groups) = params
        .get_mut("antenna_designs")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    for design in groups {
        let Some(items) = design.get_mut("candidates").and_then(Value::as_array_mut) else {
            continue;
        };
        let offsets: Vec<_> = items
            .iter_mut()
            .map(|c| c.as_object_mut().and_then(|m| m.remove("tip_offsets_mm")))
            .collect();
        if offsets.iter().all(Option::is_none) {
            continue;
        }
        validate(design)?;
        let mut output = vec![];
        for (raw, values) in design["candidates"].as_array().unwrap().iter().zip(offsets) {
            let Some(values) = values else {
                output.push(raw.clone());
                continue;
            };
            let list = values
                .as_array()
                .filter(|a| !a.is_empty() && a.len() + output.len() <= 16)
                .ok_or("每个天线设计展开后应有 1–16 个方案")?;
            let c = Candidate::deserialize(raw).map_err(|e| e.to_string())?;
            let mut seen = BTreeSet::new();
            for v in list {
                let offset = v.as_f64().ok_or("tip_offsets_mm 应为数值数组")?;
                if !seen.insert(nm(offset)) || offset != 0. && nm(offset) == 0 {
                    return Err("末端增量在纳米精度下不可重复或归零".into());
                }
                output.push(if offset == 0. {
                    raw.clone()
                } else {
                    move_tip(&c, raw, offset)?
                });
            }
        }
        design["candidates"] = Value::Array(output);
    }
    Ok(())
}
