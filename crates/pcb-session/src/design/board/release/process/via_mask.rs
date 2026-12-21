//! Optional project review. A foil web and a drill-to-mask clearance are
//! different measurements, even for a tented via on the same net as the pad.
use super::{Value, geometry, json, number, objects, stackup};
use crate::design::board::fabrication;
use std::collections::BTreeMap;

pub(super) fn inspect(
    data: &Value,
    layers: &[String],
    required_nm: i64,
    out: &mut Vec<Value>,
) -> Result<Value, String> {
    let mut cuts = vec![];
    let mut openings = vec![];
    let mut pads = vec![];
    let mut refs = BTreeMap::new();
    for o in objects(data) {
        match o["type"].as_str() {
            Some("footprint") => {
                if let (Some(id), Some(name)) = (o["id"].as_str(), o["name"].as_str()) {
                    refs.insert(id, name);
                }
            }
            Some("via") => {
                let (a, b) = stackup::span(o, layers).ok_or("过孔层对无效")?;
                let faces: Vec<_> = [a, b]
                    .into_iter()
                    .filter(|i| *i == 0 || *i + 1 == layers.len())
                    .map(|i| &layers[i])
                    .collect();
                if faces.is_empty() {
                    continue;
                }
                // Project the actual NC tool path, including rotated slots.
                let d = number(o, "drill", 300_000);
                let (start, end) = fabrication::drill_path(o, d)?;
                cuts.push(json!({"type":"track","id":o["id"],"x":start.0,"y":start.1,
                    "x2":end.0,"y2":end.1,"width":d,"layers":faces}));
            }
            Some("pad") if number(o, "drill", 0) == 0 && o["mask"] != false => {
                let (a, b) = stackup::span(o, layers).ok_or("贴片焊盘层无效")?;
                if a != b || (a != 0 && a + 1 != layers.len()) {
                    return Err("贴片焊盘必须位于单一外层".into());
                }
                let (mut core, radius) = fabrication::mask_core(o, &data["rules"])?;
                core["layer"] = json!(layers[a]);
                openings.push((core, radius));
                pads.push((o, if a == 0 { "F.Mask" } else { "B.Mask" }));
            }
            _ => {}
        }
    }
    let before = out.len();
    geometry::projected_gaps(&cuts, &openings, required_nm, |i, j, actual_nm| {
        let (pad, mask_layer) = pads[j];
        let reference = pad["parent"].as_str().and_then(|id| refs.get(id).copied());
        let pin = pad["number"].as_str().unwrap_or_default();
        let label = match reference {
            Some(name) if !pin.is_empty() => format!("{name}.{pin}"),
            Some(name) => name.to_owned(),
            None => pad["id"].as_str().unwrap_or_default().to_owned(),
        };
        let message = format!(
            "{label} · {mask_layer} · 钻孔至贴片开窗净距 {} µm，小于项目值 {} µm",
            actual_nm as f64 / 1000.,
            required_nm as f64 / 1000.
        );
        out.push(json!({"code":"VIA_MASK_CLEARANCE","severity":"warning",
            "message":message,"object_id":cuts[i]["id"],"related_id":pad["id"],
            "mask_layer":mask_layer,"pad_label":label,"actual_nm":actual_nm,"required_nm":required_nm}));
    })?;
    Ok(json!({"required_nm":required_nm,"surface_vias":cuts.len(),
        "smd_openings":openings.len(),"below_limit":out.len()-before}))
}
