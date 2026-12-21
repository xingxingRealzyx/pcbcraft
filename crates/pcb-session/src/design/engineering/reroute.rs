//! Explicit local replacement after a rejected drag. The drag solver never
//! calls this code. An isolated reroute can only replace one unbranched line.
use super::{
    Document, Result, Value, dim, end, geometry, items, json, layer, n, quality, routing, rows,
    text, traces, xy,
};
type Point = [i64; 2];

fn waypoint(a: Point, b: Point, params: &Value) -> Result<Point> {
    // JS rounds half-nm ties toward positive infinity.
    if params["dx"] == 0 && params["dy"] == 0 {
        return Err("请选择非零偏移量".into());
    }
    let x = (a[0] + b[0] + 1).div_euclid(2) + dim(params, "dx", i64::MAX)?;
    let y = (a[1] + b[1] + 1).div_euclid(2) + dim(params, "dy", i64::MAX)?;
    if x.abs().max(y.abs()) > 2_000_000_000 {
        return Err("必经点超出坐标范围".into());
    }
    if i128::from(x - a[0]) * i128::from(b[1] - a[1])
        == i128::from(y - a[1]) * i128::from(b[0] - a[0])
    {
        return Err("请将必经点移离原走线所在直线".into());
    }
    Ok([x, y])
}

// The two legs are solved independently. Reject a return along the previous
// leg, or a new connection across nonadjacent edges of this replacement.
fn check_path(xs: &[Value], a: Point, b: Point) -> Result<()> {
    if xs.first().map(xy) != Some(a) || xs.last().map(end) != Some(b) || xs.len() < 2 {
        return Err("请检查已有重叠铜线，候选路径没有完整保留原端点".into());
    }
    for pair in xs.windows(2) {
        let joint = end(&pair[0]);
        let from = xy(&pair[0]);
        let to = end(&pair[1]);
        let (u, v) = (
            [joint[0] - from[0], joint[1] - from[1]],
            [to[0] - joint[0], to[1] - joint[1]],
        );
        if joint != xy(&pair[1])
            || (i128::from(u[0]) * i128::from(v[1]) == i128::from(u[1]) * i128::from(v[0])
                && i128::from(u[0]) * i128::from(v[0]) + i128::from(u[1]) * i128::from(v[1]) <= 0)
        {
            return Err("局部重布路径不连续或发生回折，请调整必经点".into());
        }
    }
    for (i, segment) in xs.iter().enumerate().skip(2) {
        let mut probe = segment.clone();
        probe["net"] = json!("");
        let scene = json!({"objects":&xs[..i-1]});
        if !geometry::route_blockers(&scene, &[probe], &super::HashSet::new(), 0).is_empty() {
            return Err("局部重布路径自交，请调整必经点".into());
        }
    }
    Ok(())
}

pub(super) fn run(d: &mut Document, params: &Value) -> Result<Value> {
    d.writable()?;
    if d.kicad_source.is_some() {
        return Err("局部重布仅支持原生 PCB".into());
    }
    let preview = params["preview"]
        .as_bool()
        .ok_or("局部重布需要显式传入 preview")?;
    if !preview && params.get("expected_revision").is_none() {
        return Err("应用局部重布需要预览时的 expected_revision".into());
    }
    let data = &d.file.data;
    crate::design::stackup::validate(data)?;
    traces::safe_coords(data)?;
    let id = text(params, "id")?;
    let o = rows(data)
        .find(|o| o["id"] == id && o["type"] == "track")
        .ok_or("所选走线已不存在")?;
    if !quality::editable(o) || !routing::replaceable(data, o) {
        return Err("局部重布仅支持未锁定、没有中途连接的普通直线段".into());
    }
    let a = xy(o);
    let b = end(o);
    let mid = waypoint(a, b, params)?;
    let net = text(o, "net")?;
    let style = params
        .get("style")
        .map_or(Some("45"), Value::as_str)
        .ok_or("请选择走线角度")?;
    let mut trial = d.preview_copy();
    items(&mut trial.file.data)?.retain(|o| o["id"] != id);
    let mut result = routing::request(
        &mut trial,
        &json!({
            "start":{"x":a[0],"y":a[1]},"end":{"x":b[0],"y":b[1]},"waypoints":[{"x":mid[0],"y":mid[1]}],
            "width":n(o,"width",250_000),"width_locked":true,"style":style,"net":net,"layer":layer(o),"mode":"walkaround","preview":true
        }),
    )?;
    result["removed_ids"] = json!([]);
    if result["routed"] != true {
        return Ok(result);
    }
    let segments = result["segments"].as_array().ok_or("没有可用的候选路径")?;
    check_path(segments, a, b)?;
    items(&mut trial.file.data)?.extend_from_slice(segments);
    let (prepared, source) = d.prepare_change(trial.file.data)?;
    super::check_changes(data, &prepared)?;
    result["removed_ids"] = json!([id]);
    result["waypoint_nm"] = json!(mid);
    if !preview {
        d.publish_change(prepared, source)?;
        result["revision"] = json!(d.file.revision);
        result["committed"] = json!(true);
    }
    Ok(result)
}
