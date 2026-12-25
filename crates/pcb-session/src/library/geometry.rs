use super::{Fallible, component, list, text};
use serde_json::{Value, json};
use std::path::Path;

const NM: f64 = 1_000_000.;
fn pair(v: &Value) -> Fallible<[f64; 2]> {
    Ok([
        v[0].as_f64().ok_or("invalid geometry coordinate")?,
        v[1].as_f64().ok_or("invalid geometry coordinate")?,
    ])
}
fn nm(v: f64) -> i64 {
    (v * NM).round() as i64
}
fn coord(v: &Value, k: &str) -> f64 {
    v[k].as_i64().unwrap_or(0) as f64 / NM
}
fn num(obj: &Value) -> String {
    match obj.get("number") {
        Some(Value::String(s)) => s.clone(),
        Some(v) if v.is_number() => v.to_string(),
        _ => String::new(),
    }
}
// Editing the land outline must not re-enable automatic paste underneath
// independent windows when reconstructing the geometry from library objects.
pub(crate) fn copy_pad_attributes(source: &Value, target: &mut Value) {
    for key in [
        "rotation",
        "roundrect_rratio",
        "polygon_nm",
        "paste",
        "mask",
        "solder_mask_margin",
        "solder_paste_margin",
    ] {
        if let Some(v) = source.get(key) {
            target[key] = v.clone();
        }
    }
}

pub(super) fn objects(facet: &str, geo: &Value) -> Fallible<Value> {
    let mut objs = vec![];
    if facet == "symbol" {
        let a = &geo["body"]["bounds_xy"];
        let x1 = a[0].as_f64().ok_or("invalid symbol body")?;
        let y1 = a[1].as_f64().ok_or("invalid symbol body")?;
        let x2 = a[2].as_f64().ok_or("invalid symbol body")?;
        let y2 = a[3].as_f64().ok_or("invalid symbol body")?;
        objs.push(json!({"id":"symbol-body","type":"body","x":nm(x1.midpoint(x2)),"y":nm(y1.midpoint(y2)),"w":nm(x2-x1),"h":nm(y2-y1),"name":geo["symbol_id"]}));
        for p in list(geo, "pins") {
            let [x, y] = pair(&p["connection_xy"])?;
            let [x2, y2] = pair(&p["body_xy"])?;
            objs.push(json!({"id":format!("pin-{}",text(p,"id")?),"type":"pin","number":p["id"],"name":p["name"],"electrical_type":p["electrical_type"],"x":nm(x),"y":nm(y),"x2":nm(x2),"y2":nm(y2)}));
        }
    } else {
        let [w, h] = pair(&geo["outline_size_mm"])?;
        objs.push(json!({"id":"footprint-outline","type":"outline","x":0,"y":0,"w":nm(w),"h":nm(h),"name":geo["footprint_id"],"layer":"Top Overlay"}));
        // Keep the legacy projection for existing saved documents. A mixed
        // footprint must project every pad in the same frame when edited.
        let exact = geo.get("paste_apertures").is_some()
            || list(geo, "pads").any(|pad| pad["shape"] == "polygon");
        for p in list(geo, "pads") {
            let [x, y] = pair(&p["xy_mm"])?;
            let [w, h] = pair(&p["size_mm"])?;
            let layer = match p["layer"].as_str() {
                Some("bottom_copper" | "Bottom Layer" | "B.Cu") if exact => "Bottom Layer",
                _ => "Top Layer",
            };
            let mut pad = json!({"id":format!("pad-{}",text(p,"id")?),"type":"pad","number":p["id"],"name":p["id"],"x":nm(x),"y":nm(y),"w":nm(w),"h":nm(h),"layer":layer,"shape":p["shape"],"mount":p["mount"]});
            if exact {
                copy_pad_attributes(p, &mut pad);
            }
            objs.push(pad);
        }
    }
    Ok(json!(objs))
}
fn bounds(data: &Value, pads: bool) -> [f64; 4] {
    let objects: Vec<_> = list(data, "objects").collect();
    if let Some(o) = objects.iter().find(|v| {
        v["type"] == if pads { "outline" } else { "body" }
            && v["w"].as_i64().unwrap_or(0) > 0
            && v["h"].as_i64().unwrap_or(0) > 0
    }) {
        let x = coord(o, "x");
        let y = coord(o, "y");
        let w = coord(o, "w") / 2.;
        let h = coord(o, "h") / 2.;
        return [x - w, y - h, x + w, y + h];
    }
    let mut ext = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for o in objects {
        let x = coord(o, "x");
        let y = coord(o, "y");
        let w = coord(o, "w").abs() / 2.;
        let h = coord(o, "h").abs() / 2.;
        ext[0] = ext[0].min(x - w);
        ext[1] = ext[1].min(y - h);
        ext[2] = ext[2].max(x + w);
        ext[3] = ext[3].max(y + h);
    }
    if !ext[0].is_finite() {
        return [0., 0., 0., 0.];
    }
    ext
}
fn from_objects(data: &Value, key: &str, name: &str, previous: Option<&Value>) -> Value {
    if key == "symbol" {
        let pins:Vec<_>=list(data,"objects").filter(|o|o["type"]=="pin").map(|o|{
            json!({"id":num(o),"name":o["name"].as_str().unwrap_or("PIN"),"electrical_type":o["electrical_type"].as_str().unwrap_or("passive"),"connection_xy":[coord(o,"x"),coord(o,"y")],"body_xy":[coord(o,"x2"),coord(o,"y2")]})
        }).collect();
        return json!({"format":"pcbcraft.symbol/1","symbol_id":name,"unit":"mm","frame":"+X right, +Y up","body":{"shape":"rectangle","bounds_xy":bounds(data,false)},"pins":pins});
    }
    let pads: Vec<_> = list(data, "objects").filter(|o|o["type"]=="pad").map(|o| {
        let bottom = o["layer"] == "B.Cu" || o["layer"].as_str().is_some_and(|l|l.to_lowercase().contains("bottom"));
        let mut pad = json!({"id":num(o),"shape":o["shape"].as_str().unwrap_or("rect"),"mount":o["mount"].as_str().unwrap_or("smd"),"layer":if bottom {"bottom_copper"}else{"top_copper"},"xy_mm":[coord(o,"x"),coord(o,"y")],"size_mm":[coord(o,"w"),coord(o,"h")]});
        copy_pad_attributes(o, &mut pad);
        pad
    }).collect();
    let b = bounds(data, true);
    let mut geo = previous.cloned().unwrap_or_else(
        || json!({"format":"pcbcraft.land/1","unit":"mm","frame":"top view, +X right, +Y up"}),
    );
    geo["footprint_id"] = json!(name);
    geo["outline_size_mm"] = json!([b[2] - b[0], b[3] - b[1]]);
    if geo["pin1_pad"].is_null() {
        geo["pin1_pad"] = pads.first().map_or_else(|| json!("1"), |p| p["id"].clone());
    }
    // Regular pitch is optional information. Irregular layouts are represented by
    // the individual pad coordinates; never assign a made-up nominal pitch.
    geo["pads"] = json!(pads);
    geo
}
pub(super) fn identity(kind: &str, data: &Value, path: Option<&Path>) -> String {
    let key = if kind == "schlib" { "symbol" } else { "land" };
    data["asset_name"]
        .as_str()
        .or_else(|| {
            data["component"]["manifest"]["facets"][key][if key == "symbol" {
                "symbol_id"
            } else {
                "footprint_id"
            }]
            .as_str()
        })
        .or_else(|| path.and_then(Path::file_stem).and_then(|s| s.to_str()))
        .unwrap_or("Untitled")
        .to_owned()
}
pub(super) fn source_bundle(kind: &str, data: &Value, path: Option<&Path>) -> Fallible<Value> {
    let key = if kind == "schlib" { "symbol" } else { "land" };
    let name = identity(kind, data, path);
    let mut b = data
        .get("component")
        .cloned()
        .unwrap_or_else(|| component::empty(&name, &name));
    let meta = b["manifest"]["facets"][key].clone();
    if data["component"].is_object() && meta["status"] != "ready" {
        return Ok(b);
    }
    if data["component"].is_null() && list(data, "objects").next().is_none() {
        return Ok(b);
    }
    let prev = if meta["status"] == "ready" {
        match component::object(&b, key) {
            Ok(geometry) => Some(geometry),
            Err(_) => return Ok(b), // Never regenerate and bless corrupted resource bytes.
        }
    } else {
        None
    };
    if let Some(g) = &prev {
        if objects(key, g).ok().as_ref() == data.get("objects") {
            return Ok(b);
        }
    }
    let geo = from_objects(data, key, &name, prev.as_ref());
    let mut props = meta.clone();
    props[if key == "symbol" {
        "symbol_id"
    } else {
        "footprint_id"
    }] = json!(name);
    if key == "land" && !props["pin_pad_map"].is_array() {
        props["pin_pad_map"] = json!(
            list(&geo, "pads")
                .map(|p| json!({"symbol_pin":p["id"],"land_pad":p["id"]}))
                .collect::<Vec<_>>()
        );
    }
    let fallback = if key == "symbol" {
        "resources/symbol.json"
    } else {
        "resources/footprint.json"
    };
    let path = meta["source"]["path"].as_str().unwrap_or(fallback);
    component::set_resource(
        &mut b,
        key,
        path,
        &serde_json::to_string_pretty(&geo).map_err(|e| e.to_string())?,
        props,
    )?;
    Ok(b)
}

#[test]
fn editing_library_outline_preserves_split_paste_and_pad_flags() {
    let land = json!({
        "footprint_id":"Split","outline_size_mm":[3,3],"pin1_pad":"1",
        "paste_apertures":[
            {"layer":"B.Paste","points_nm":[[-200_000,0],[-100_000,0],[-100_000,100_000]]},
            {"layer":"B.Paste","points_nm":[[200_000,0],[100_000,0],[100_000,100_000]]}
        ],
        "pads":[{"id":"1","layer":"bottom_copper","shape":"rect","mount":"smd",
             "xy_mm":[0.0,0.0],"size_mm":[2.0,1.0],"rotation":90,"paste":false,"mask":true,"solder_mask_margin":50_800}]
    });
    let mut data = json!({"objects":objects("land",&land).unwrap()});
    data["objects"][0]["w"] = json!(4_000_000);
    let updated = from_objects(&data, "land", "Split", Some(&land));
    assert_eq!(updated["outline_size_mm"][0], 4.0);
    assert_eq!(updated["paste_apertures"], land["paste_apertures"]);
    assert_eq!(updated["pads"], land["pads"]);
}

#[test]
fn mixed_polygon_footprint_edit_preserves_ordinary_pad_frames() {
    let land = json!({
        "footprint_id":"Mixed","outline_size_mm":[4,4],"pin1_pad":"1",
        "pads":[
            {"id":"1","layer":"bottom_copper","shape":"polygon","mount":"smd",
             "xy_mm":[0.0,0.0],"size_mm":[2.0,1.0],"rotation":90,
             "polygon_nm":[[-1_000_000,-500_000],[1_000_000,0],[-1_000_000,500_000]]},
            {"id":"2","layer":"bottom_copper","shape":"rect","mount":"smd",
             "xy_mm":[1.0,0.0],"size_mm":[0.5,1.0],"rotation":30,"solder_mask_margin":50_000}
        ]
    });
    let mut data = json!({"objects":objects("land",&land).unwrap()});
    data["objects"][0]["w"] = json!(5_000_000);
    let updated = from_objects(&data, "land", "Mixed", Some(&land));
    assert_eq!(updated["pads"], land["pads"]);
}
