//! Project each tool's swept volume onto its physical drilling intervals.
//! Adjacent stacked microvias may share an end foil without sharing a cut.
use super::{Value, advisory, geometry, issue, json, limit, minimum, number, objects, stackup};
use std::collections::BTreeMap;

fn slot_and_ring(o: &Value, limits: &Value, out: &mut Vec<Value>) -> Value {
    let via = o["type"] == "via";
    let plated = o["plated"] != false && o["mount"] != "np_thru_hole";
    let d = number(o, "drill", if via { 300_000 } else { 0 });
    let (x, y) = (number(o, "drill_x", d), number(o, "drill_y", d));
    if x != y {
        if plated {
            let slot = &limits["plated_slot_nm"];
            minimum(
                out,
                "JLC_SLOT_WIDTH",
                "有铜槽宽",
                o,
                d,
                slot[0].as_i64().unwrap(),
            );
            minimum(
                out,
                "JLC_SLOT_LENGTH",
                "有铜槽长",
                o,
                x.max(y),
                slot[1].as_i64().unwrap(),
            );
            if x.max(y) < d.saturating_mul(2) {
                out.push(advisory(
                    "JLC_SLOT_RATIO",
                    "槽长不足两倍槽宽，请确认钻偏风险",
                    o,
                ));
            }
        } else {
            minimum(
                out,
                "JLC_SLOT_WIDTH",
                "无铜槽宽",
                o,
                d,
                limit("unplated_slot_nm"),
            );
        }
    }
    if plated {
        let margin = if via {
            number(o, "diameter", 600_000) - d
        } else {
            (number(o, "w", 1_800_000) - x).min(number(o, "h", 650_000) - y)
        };
        let key = if via { "via_ring_nm" } else { "pth_ring_nm" };
        minimum(
            out,
            "JLC_RING",
            "孔环宽",
            o,
            margin / 2,
            limits[key].as_i64().unwrap(),
        );
    }
    json!({"type":"pad","id":o["id"],"net":o["id"],"shape":"oval",
        "x":o["x"],"y":o["y"],"w":x,"h":y,"rotation":number(o,"rotation",0)})
}

fn check_gap(holes: &[Value], required: i64, out: &mut Vec<Value>) {
    let mut hits = vec![];
    geometry::check_copper(holes, &json!({"clearance":required}), &mut hits);
    for mut hit in hits {
        hit["code"] = json!("JLC_HOLE_GAP");
        hit["message"] = json!(format!("孔壁间距应至少为 {required} nm"));
        out.push(hit);
    }
}

fn via_hits(shapes: &[Value], settings: &Value, out: &mut Vec<Value>) -> Vec<Value> {
    let vias: BTreeMap<_, _> = shapes
        .iter()
        .filter(|s| s["type"] == "via")
        .map(|s| (s["id"].as_str().unwrap_or(""), s))
        .collect();
    let mut hits = vec![];
    let mut result = vec![];
    geometry::check_copper(shapes, &json!({"forbid_via_in_pad":true}), &mut hits);
    for hit in hits.into_iter().filter(|h| h["code"] == "VIA_IN_PAD") {
        let (a, b) = (&hit["object_id"], &hit["related_id"]);
        let (via, pad) = if let Some(via) = vias.get(a.as_str().unwrap_or("")) {
            (*via, b)
        } else if let Some(via) = vias.get(b.as_str().unwrap_or("")) {
            (*via, a)
        } else {
            continue;
        };
        result.push(json!({"object_id":via["id"],"pad_id":pad,"x_nm":via["x"],"y_nm":via["y"],"drill_nm":via["diameter"]}));
        if !matches!(
            settings["via_fill"].as_str(),
            Some("resin_cap" | "copper_cap")
        ) {
            let mut d = issue(
                "JLC_VIA_IN_PAD",
                "钻孔侵入贴片焊盘，需选树脂或铜浆塞孔并电镀盖帽，或移出焊盘",
                via,
            );
            d["related_id"] = pad.clone();
            out.push(d);
        }
    }
    result
}

fn via_fill(
    o: &Value,
    settings: &Value,
    limits: &Value,
    d: i64,
    double: bool,
    out: &mut Vec<Value>,
) {
    let kind = &settings["via_fill"];
    let range = if kind == "ink" {
        if o["mask"].as_bool().unwrap_or(o["tented"] == false) {
            out.push(issue(
                "JLC_INK_MASK",
                "塞油墨需要双面阻焊盖油，请核对过孔开窗",
                o,
            ));
        }
        Some("ink_fill_nm")
    } else if kind == "none" {
        None
    } else {
        Some("cap_fill_nm")
    };
    if let Some(key) = range {
        let r = &limits[key];
        if d < r[0].as_i64().unwrap() || d > r[1].as_i64().unwrap() {
            out.push(issue(
                "JLC_VIA_FILL",
                format!("塞孔工艺允许孔径 {} 至 {} nm，实际 {d} nm", r[0], r[1]),
                o,
            ));
        }
    }
    if double && (150_000..200_000).contains(&d) && kind == "none" {
        out.push(issue("JLC_VIA_FILL", "双面板非常规小孔应指定塞孔工艺", o));
    }
}

pub(super) fn inspect(
    data: &Value,
    layers: &[String],
    limits: &Value,
    profile: &Value,
    settings: &Value,
    out: &mut Vec<Value>,
) -> Vec<Value> {
    let mut holes = vec![];
    let mut pins = vec![];
    let mut shapes = vec![];
    let small = layers.len() <= 12
        && number(profile, "board_thickness_nm", 0) <= 1_000_000
        && matches!(settings["finish"].as_str(), Some("enig" | "osp"));
    let mut hdi = false;
    for o in objects(data)
        .iter()
        .filter(|o| matches!(o["type"].as_str(), Some("pad" | "via")))
    {
        let via = o["type"] == "via";
        let d = number(o, "drill", if via { 300_000 } else { 0 });
        if !via && d == 0 {
            let mut land = o.clone();
            land["net"] = json!("land");
            shapes.push(land);
            continue;
        }
        let Some((a, b)) = stackup::span(o, layers) else {
            out.push(issue("JLC_DRILL_SPAN", "无有效钻孔层对", o));
            continue;
        };
        let mut hole = slot_and_ring(o, limits, out);
        if via {
            if a != 0 || b + 1 != layers.len() || o["via_type"] == "micro" {
                if !hdi {
                    out.push(issue(
                        "JLC_HDI",
                        "盲埋孔或激光微孔需 HDI 叠构与钻孔工序，超出常规 FR-4 预设",
                        o,
                    ));
                }
                hdi = true;
            }
            // Only test the physical drill, not the larger via annulus.
            let mut bore = o.clone();
            bore["diameter"] = json!(d);
            bore["net"] = json!("land");
            shapes.push(bore);
            via_fill(o, settings, limits, d, layers.len() == 2, out);
        } else {
            pins.push(hole.clone());
        }
        let range = &limits["drill_nm"];
        let min = if via && small {
            100_000
        } else {
            range[0].as_i64().unwrap()
        };
        minimum(out, "JLC_DRILL", "孔径", o, d, min);
        if d > range[1].as_i64().unwrap() {
            out.push(issue(
                "JLC_DRILL",
                "常规机械钻孔最大直径 6.3 mm，大孔请改锣边成型",
                o,
            ));
        } else if via && d < 200_000 && d >= min {
            out.push(advisory(
                "JLC_SMALL_DRILL",
                "非常规小孔，请确认板厚、表面处理、塞孔工艺及附加费用",
                o,
            ));
        }
        hole["layers"] = json!(layers[a..b]);
        holes.push(hole);
    }
    // Pin/pin pairs use the stronger 450 um rule. Avoid duplicate findings.
    check_gap(&pins, limit("pth_gap_nm"), out);
    let via_ids: std::collections::BTreeSet<_> = shapes
        .iter()
        .filter(|o| o["type"] == "via")
        .map(|o| o["id"].as_str())
        .collect();
    let mut mixed = vec![];
    check_gap(&holes, limit("via_gap_nm"), &mut mixed);
    out.extend(mixed.into_iter().filter(|d| {
        ["object_id", "related_id"]
            .iter()
            .any(|k| via_ids.contains(&d[*k].as_str()))
    }));
    via_hits(&shapes, settings, out)
}
