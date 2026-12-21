//! Manufacturer drawings for two opposed SMD lands often dimension the gap
//! and total span directly. Keep the independent ranges and their correlation.
use super::{BTreeMap, Fallible, Value, fields, json, pair};

#[derive(Clone, Copy)]
struct Range {
    min: i64,
    max: i64,
}

fn bounds(data: &Value, key: &str) -> Fallible<Option<Range>> {
    let Some(raw) = data.get(key) else {
        return Ok(None);
    };
    let [min, max] = pair(raw, key)?;
    if min > max {
        return Err(format!("pair_mm.{key} 下限大于上限"));
    }
    Ok(Some(Range { min, max }))
}

// Use half-nanometre units throughout the comparison. Odd land widths can
// put an edge halfway between integer nanometres.
fn record(findings: &mut Vec<Value>, id: &str, key: &str, observed: i64, range: Option<Range>) {
    let Some(Range { min, max }) = range else {
        return;
    };
    let delta = observed - observed.clamp(2 * min, 2 * max);
    if delta == 0 {
        return;
    }
    let mm = |n: i64| n as f64 / 1e6;
    let expected = if min == max {
        format!("{} mm", mm(min))
    } else {
        format!("{}–{} mm", mm(min), mm(max))
    };
    let actual = observed as f64 / 2.;
    findings.push(json!({"pad_id":id, "field":key, "actual_nm":actual,
        "expected":expected, "min_nm":min, "max_nm":max, "delta_nm":delta as f64 / 2.,
        "message":format!("焊盘 {id} 的 {key} 为 {} mm，原厂推荐 {expected}",actual / 1e6)}));
}

pub(super) fn check<'a>(
    data: &'a Value,
    actual: &mut BTreeMap<&str, &Value>,
    findings: &mut Vec<Value>,
    incomplete: &mut Vec<&'a str>,
) -> Fallible<()> {
    fields(data, &["ids", "axis", "length", "width", "gap", "span"])?;
    let Some([first, second]) = data["ids"].as_array().map(Vec::as_slice) else {
        return Err("pair_mm.ids 需要两个物理焊盘 ID".into());
    };
    let ids = [
        first.as_str().unwrap_or_default(),
        second.as_str().unwrap_or_default(),
    ];
    if ids[0] == ids[1]
        || ids.iter().any(|id| {
            id.is_empty()
                || *id != id.trim()
                || id.chars().any(char::is_control)
                || id.chars().count() > 1024
        })
    {
        return Err("pair_mm.ids 需要两个不同的有效物理焊盘 ID".into());
    }
    let axis = match data["axis"].as_str() {
        Some("x") => 0,
        Some("y") => 1,
        _ => return Err("pair_mm.axis 需要 x 或 y".into()),
    };
    let length = bounds(data, "length")?;
    let width = bounds(data, "width")?;
    let gap = bounds(data, "gap")?;
    let span = bounds(data, "span")?;
    if [length, width, gap, span].iter().all(Option::is_none) {
        return Err("pair_mm 至少需要一项图纸尺寸".into());
    }
    if let (Some(g), Some(s)) = (gap, span)
        && (s.max <= g.min
            || length.is_some_and(|l| g.min + 2 * l.min > s.max || g.max + 2 * l.max < s.min))
    {
        return Err("双焊盘间隙、长度与外跨距没有可行组合".into());
    }
    let mut lands = Vec::new();
    for id in ids {
        let Some(pad) = actual.remove(id) else {
            findings.push(json!({"pad_id":id,"field":"id","actual":null,"expected":id,
                "message":format!("封装缺少图纸中的物理焊盘 {id}")}));
            continue;
        };
        let angle = pad.get("rotation").map_or(Some(0), Value::as_i64);
        if pad["mount"] != "smd" || angle.is_none_or(|n| n % 90 != 0) {
            findings.push(
                json!({"pad_id":id,"field":"pair_mm","expected":"SMD 0°/90°",
                "actual": format!("{} {}°",pad["mount"].as_str().unwrap_or("?"),pad["rotation"]),
                "message":format!("焊盘 {id} 不适用正交贴片焊盘尺寸表")}),
            );
            continue;
        }
        let xy = pair(&pad["xy_mm"], "xy_mm")?;
        let size = pair(&pad["size_mm"], "size_mm")?;
        let along = axis ^ usize::from(angle.unwrap_or_default() % 180 != 0);
        let len = size[along];
        record(findings, id, "length", 2 * len, length);
        record(findings, id, "width", 2 * size[1 - along], width);
        lands.push((xy, len));
    }
    let &[(left, left_len), (right, right_len)] = lands.as_slice() else {
        return Ok(());
    };
    let name = ids.join("/");
    let pitch = (left[axis] - right[axis]).abs();
    if left[1 - axis] != right[1 - axis] || 2 * pitch <= left_len + right_len {
        findings.push(
            json!({"pad_id":name,"field":"axis","expected":data["axis"],"actual":"—",
            "message":format!("焊盘 {name} 没有沿指定轴对齐或间隙非正")}),
        );
        return Ok(());
    }
    record(
        findings,
        &name,
        "gap",
        2 * pitch - left_len - right_len,
        gap,
    );
    record(
        findings,
        &name,
        "span",
        2 * pitch + left_len + right_len,
        span,
    );
    // Span and gap determine each individual length only for equal lands.
    if width.is_none()
        || (gap.is_none() && span.is_none())
        || (length.is_none() && (gap.is_none() || span.is_none() || left_len != right_len))
    {
        incomplete.extend(ids);
    }
    Ok(())
}
