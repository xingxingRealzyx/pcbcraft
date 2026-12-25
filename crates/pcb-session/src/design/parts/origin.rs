//! Trace the bytes used by a design. A digest establishes identity, not approval.
//! No network, file lookup, or interpretation of library text during inspection.
use super::{Fallible, Value, digest, json, rows};
use crate::design::{exchange, geometry};
use crate::library::bundle_geometry;
use crate::library::{FACETS, bundle_report};
use std::{collections::BTreeMap, sync::OnceLock};

pub(super) fn baseline() -> &'static Value {
    static LIBRARY: OnceLock<Value> = OnceLock::new();
    LIBRARY.get_or_init(|| {
        serde_json::from_str(include_str!("../../../../../library/baseline.json"))
            .expect("embedded native part baseline")
    })
}

const DESCRIPTORS: [&str; 8] = [
    "library_id",
    "revision",
    "category",
    "manufacturer",
    "mpn",
    "lcsc",
    "evidence",
    "notes",
];

// These are portable logical folders, never paths to open on this machine.
pub(super) fn category(value: &Value) -> Fallible<&str> {
    value
        .as_str()
        .filter(|s| {
            s.chars().count() <= 1024
                && !s.chars().any(char::is_control)
                && !s.contains(['\\', ':'])
                && s.split('/')
                    .all(|part| !matches!(part, "" | "." | "..") && part.trim() == part)
        })
        .ok_or_else(|| "category 需要以 / 分隔的相对分类目录，不能含空层级、. 或 ..".into())
}

// Manufacturing corrections are tied to the same sealed library revision as
// the pad stack. A job may refine placement but cannot replace the part number.
pub(in crate::design) fn validate_placement(v: &Value, library: bool) -> Fallible<()> {
    let fields = v
        .as_object()
        .filter(|m| !m.is_empty())
        .ok_or("贴装参数需为非空对象")?;
    for (k, value) in fields {
        let valid = match k.as_str() {
            "mount" if library => matches!(value.as_str(), Some("smt" | "exclude")),
            "center_mm" => value.as_array().is_some_and(|p| {
                p.len() == 2
                    && p.iter()
                        .all(|n| n.as_f64().is_some_and(|x| x.abs() <= 2000.))
            }),
            "rotation_offset_deg" => value.as_f64().is_some_and(|v| {
                let milli = v * 1000.;
                v.abs() <= 360. && (milli - milli.round()).abs() < 1e-7
            }),
            "polarity_pad" => value.as_str().is_some_and(|s| {
                !s.is_empty() && s.trim() == s && !s.chars().any(char::is_control)
            }),
            _ => false,
        };
        if !valid {
            return Err(format!(
                "贴装参数 {k} 不支持或取值无效，请核对局部中心、补偿角度及极性焊盘"
            ));
        }
    }
    Ok(())
}

pub(super) fn check_polarity(origin: &Value, land: &Value) -> Fallible<()> {
    if let Some(id) = origin["assembly"]["polarity_pad"].as_str()
        && !rows(land, "pads").any(|p| p["id"] == id && p["mount"] != "np_thru_hole")
    {
        return Err(format!("极性基准 {id} 需要指定实际导电焊盘的物理 ID"));
    }
    Ok(())
}

pub(in crate::design) fn valid_lcsc(s: &str) -> bool {
    s.strip_prefix('C')
        .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()))
}

pub(super) fn declaration(params: &Value) -> Fallible<Value> {
    let mut out = json!({"kind":"imported"});
    if let Some(origin) = params.get("origin") {
        let fields = origin.as_object().ok_or("origin 必须是来源对象")?;
        for (key, v) in fields {
            if key == "assembly" {
                validate_placement(v, true)?;
                out[key] = v.clone();
                continue;
            }
            if key == "category" {
                out[key] = json!(category(v)?);
                continue;
            }
            let s = v
                .as_str()
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty() && s.chars().count() <= 1024 && !s.chars().any(char::is_control)
                })
                .ok_or_else(|| format!("origin.{key} 需要 1 到 1024 字符的单行文字"))?;
            if key == "lcsc" && !valid_lcsc(s) {
                return Err("origin.lcsc 需要以 C 开头的立创商城元件编号".into());
            }
            if !(DESCRIPTORS.contains(&key.as_str())
                || key == "kind" && matches!(s, "generated" | "imported"))
            {
                return Err(format!("不允许声明 origin.{key} 或该字段的值"));
            }
            out[key] = json!(s);
        }
        if !out["library_id"].is_string()
            || !out["revision"].is_string()
            || out["library_id"] == baseline()["library_id"]
        {
            return Err("请指定独立的来源库 library_id 和修订号 revision，内置库标识保留".into());
        }
    }
    let provenance = if out["kind"] == "generated" {
        "Generated library geometry"
    } else {
        "Imported library geometry"
    };
    out["inputs"] = json!({"symbol":{"provenance":provenance},"land":{"provenance":provenance}});
    Ok(out)
}

fn facets(bundle: &Value, inputs: &Value) -> (Value, bool) {
    let check = bundle_report(bundle);
    let mut invalid = rows(&check, "diagnostics").any(|d| d["code"] == "SCHEMA_INVALID");
    let mut views = json!({});
    for key in FACETS {
        let source = &bundle["manifest"]["facets"][key]["source"];
        let status = match check["facet_status"][key].as_str() {
            Some("ready") => "ready",
            Some("missing") if !matches!(key, "symbol" | "land") => "missing",
            _ => {
                invalid = true;
                "invalid"
            }
        };
        views[key] = json!({"status":status});
        for (data, names) in [
            (source, &["provenance", "sha256"][..]),
            (
                &inputs[key],
                &[
                    "source_file",
                    "source_sha256",
                    "builtin_id",
                    "member_path",
                    "member_sha256",
                    "device_id",
                ][..],
            ),
        ] {
            for name in names {
                if let Some(s) = data[*name].as_str() {
                    views[key][*name] = json!(s);
                }
            }
        }
    }
    (views, invalid)
}

fn source(bundle: &Value, key: &str, lib: &Value) -> Value {
    if !bundle.is_object() {
        return json!({"kind":"unbound","status":"unbound","baseline":false,"facets":{}});
    }
    let manifest = &bundle["manifest"];
    let declared = &manifest["part"]["origin"];
    let integrated = &manifest["integrated_source"];
    let id = manifest["id"].as_str().unwrap_or("");
    let hash = digest(bundle);
    let (views, invalid) = facets(bundle, &declared["inputs"]);
    let mut out = json!({"baseline":false,"part_id":id,"facets":views,
        "footprint":manifest["facets"]["land"]["footprint_id"],
        "bundle_revision":manifest["revision"],"actual_sha256":hash,"status":"unknown"});
    if let Some(assembly) = declared.get("assembly") {
        out["assembly"] = assembly.clone();
    }
    for k in DESCRIPTORS {
        if let Some(s) = declared[k].as_str() {
            out[k] = json!(s);
        }
    }
    out["kind"] = declared["kind"]
        .as_str()
        .map_or_else(|| json!("unknown"), |s| json!(s));
    out["source_format"] = declared["format"].clone();
    if declared["previous"].is_object() {
        let prior = &declared["previous"];
        out["previous"] = json!({"kind":prior["kind"],"format":prior["format"],"library_id":prior["library_id"],"revision":prior["revision"],"inputs":prior["inputs"]});
    }
    let mut mismatch = false;
    if integrated.is_object() {
        out["kind"] = json!("integrated");
        out["original_kind"] = declared["kind"]
            .as_str()
            .map_or_else(|| json!("native"), |s| json!(s));
        out["original_library_id"] = declared["library_id"].clone();
        out["original_revision"] = declared["revision"].clone();
        out["library_id"] = integrated["library_id"].clone();
        out["revision"] = integrated["revision"].clone();
        out["library_sha256"] = integrated["source_sha256"].clone();
        if let Some(e) = super::indexed::entry(lib, id) {
            mismatch = !super::indexed::compare(lib, e, bundle, &hash, &mut out);
        } else if let Ok(raw) = super::raw_part(lib, id) {
            let expected = digest(&super::bound(lib, raw));
            let local = &lib["local_bodies"]["items"][id];
            let matches_local = super::bodies::matches(lib, raw, bundle, &hash);
            if matches_local {
                out["local_body_sha256"] = local["body"]["source"]["sha256"].clone();
            }
            mismatch = hash != expected && !matches_local;
            out["expected_model_key"] = if matches_local {
                local["model_key"].clone()
            } else {
                json!(expected)
            };
        }
        if !mismatch && out["expected_model_key"] == hash && hash == key && !invalid {
            out["baseline"] = json!(true);
            out["status"] = json!("unreviewed");
        }
    } else if let Some(template) =
        rows(baseline(), "items").find(|v| v["part_id"] == id && v["model_key"] == hash)
    {
        out["kind"] = json!("builtin");
        out["definition"] = template["definition"].clone();
        out["library_id"] = baseline()["library_id"].clone();
    }
    let reason = if hash != key {
        Some("model_key_mismatch")
    } else if invalid {
        Some("invalid_resource")
    } else if mismatch {
        Some("baseline_mismatch")
    } else {
        None
    };
    if let Some(r) = reason {
        out["status"] = json!("changed");
        out["reason"] = json!(r);
    } else if out["baseline"] != true && lib.is_object() {
        out["reason"] = json!(if lib["sha256"].is_null() {
            "library_not_configured"
        } else {
            "outside_library"
        });
    }
    out
}

pub(super) fn describe(details: &mut Value, bundle: &Value, lib: &Value) {
    let key = digest(bundle);
    details["origin"] = source(bundle, &key, lib);
    details["model_key"] = json!(key);
}

// Compare placed primitives as well as the stored model. An edited pad can
// keep its original model_key. A rigid transform is not a footprint edit.
pub(super) fn pad_matches(fp: &Value, pad: &Value, land: &Value) -> Fallible<bool> {
    let nm = exchange::nm;
    let angle = |o: &Value| o["rotation"].as_i64().unwrap_or_default().rem_euclid(360);
    let placement = geometry::Placement::of(fp);
    let (dx, dy) = placement.offset((
        i128::from(nm(&land["xy_mm"][0])?),
        i128::from(nm(&land["xy_mm"][1])?),
    ));
    let near = |k: &str, delta: i128| {
        fp[k]
            .as_i64()
            .zip(pad[k].as_i64())
            .is_some_and(|(a, b)| (i128::from(b) - i128::from(a) - delta).abs() <= 2)
    };
    let number = land["number"].as_str().or_else(|| land["id"].as_str());
    let layer = if geometry::bottom(land) ^ geometry::bottom(fp) {
        "B.Cu"
    } else {
        "F.Cu"
    };
    for drill in ["drill", "drill_x", "drill_y"] {
        let expected = land.get(format!("{drill}_mm")).map(nm).transpose()?;
        if pad[drill].as_i64() != expected {
            return Ok(false);
        }
    }
    if geometry::bottom(fp) && land["shape"] == "polygon" {
        let mut points = crate::design::pad_polygon::local(land)?;
        for point in &mut points {
            point[0] = -point[0];
        }
        if pad["polygon_nm"] != json!(points) {
            return Ok(false);
        }
    } else if pad.get("polygon_nm") != land.get("polygon_nm") {
        return Ok(false);
    }
    let plated = pad["drill"]
        .as_i64()
        .is_some_and(|d| d > 0)
        .then_some(land["mount"] != "np_thru_hole");
    Ok(pad.get("plated").map(Value::as_bool) == plated.map(Some)
        && near("x", dx)
        && near("y", dy)
        && pad["number"].as_str() == number
        && pad["w"] == nm(&land["size_mm"][0])?
        && pad["h"] == nm(&land["size_mm"][1])?
        && layer == geometry::layer_name(pad["layer"].as_str().unwrap_or_default())
        && angle(pad) == placement.orientation(land)
        && [
            "shape",
            "mount",
            "roundrect_rratio",
            "paste",
            "mask",
            "solder_mask_margin",
            "solder_paste_margin",
        ]
        .into_iter()
        .all(|k| pad[k] == land[k]))
}

pub(in crate::design) fn instance_matches(
    o: &Value,
    model: &Value,
    pads: &[&Value],
) -> Fallible<bool> {
    if o["type"] == "component" {
        return Ok(o["component_id"] == model["manifest"]["id"]
            && o["pins"] == json!(exchange::instance_pins(&bundle_geometry(model, "symbol")?)?));
    }
    let mut land = bundle_geometry(model, "land")?;
    if geometry::bottom(o) {
        crate::design::paste::flip(&mut land)?;
    }
    if o["library"] != land["footprint_id"]
        || o.get("paste_apertures") != land.get("paste_apertures")
        || pads.len() != rows(&land, "pads").count()
    {
        return Ok(false);
    }
    let mut expected = rows(&land, "pads")
        .filter_map(|p| Some((p["id"].as_str()?, p)))
        .collect::<BTreeMap<_, _>>();
    for pad in pads {
        let Some(p) = pad["land_id"].as_str().and_then(|id| expected.remove(id)) else {
            return Ok(false);
        };
        if !pad_matches(o, pad, p)? {
            return Ok(false);
        }
    }
    Ok(expected.is_empty())
}

pub(super) fn audit(kind: &str, revision: u64, data: &Value, lib: &Value) -> Fallible<Value> {
    let target = match kind {
        "sch" => "component",
        "pcb" => "footprint",
        _ => return Err("器件溯源仅适用于原理图或 PCB".into()),
    };
    let mut counts = BTreeMap::from([
        ("baseline", 0_usize),
        ("unreviewed", 0),
        ("unknown", 0),
        ("unbound", 0),
        ("changed", 0),
    ]);
    let mut children: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for pad in rows(data, "objects").filter(|o| o["type"] == "pad") {
        if let Some(fp) = pad["parent"].as_str() {
            children.entry(fp).or_default().push(pad);
        }
    }
    let mut cache = BTreeMap::new();
    let mut reviews = BTreeMap::<&str, Value>::new();
    let mut items = Vec::new();
    let mut lock = BTreeMap::new();
    let mut unique = true;
    for o in rows(data, "objects").filter(|o| o["type"] == target) {
        let key = o["model_key"].as_str().unwrap_or("");
        let mut origin = cache
            .entry(key)
            .or_insert_with(|| source(&data["models"][key], key, lib))
            .clone();
        let reference = o["name"].as_str().unwrap_or("");
        let pads = children
            .get(o["id"].as_str().unwrap_or_default())
            .map_or(&[][..], Vec::as_slice);
        if !matches!(origin["status"].as_str(), Some("unbound" | "changed"))
            && !instance_matches(o, &data["models"][key], pads).unwrap_or(false)
        {
            origin["status"] = json!("changed");
            origin["reason"] = json!("instance_mismatch");
            origin["baseline"] = json!(false);
        }
        if origin["baseline"] == true {
            *counts.get_mut("baseline").unwrap() += 1;
        }
        let status = origin["status"].as_str().unwrap_or("unknown");
        if let Some(n) = counts.get_mut(status) {
            *n += 1;
        }
        if reference.trim().is_empty()
            || !o["value"].is_string()
            || matches!(status, "unbound" | "changed" | "unknown")
            || lock
                .insert(reference, json!({"model_key":key,"value":o["value"]}))
                .is_some()
        {
            unique = false;
        }
        // Only attribute a drawing comparison to an intact placed instance.
        // This audit never follows a path back into a candidate directory.
        let land_review = if origin["baseline"] == true {
            if !reviews.contains_key(key) {
                reviews.insert(key, super::reference::report(&data["models"][key])?);
            }
            reviews[key].clone()
        } else {
            json!({"status":"unverified","reason":"instance_not_verified"})
        };
        items.push(json!({"id":o["id"],"reference":reference,"value":o["value"].as_str().unwrap_or(""),"model_key":key,"origin":origin,"land_review":land_review}));
    }
    Ok(
        json!({"format":"pcbcraft.part-origins/1","revision":revision,
        "baseline":super::info(lib),"library":super::info(lib),"managed_by":lib["managed_by"],
        "library_revision":lib["release_revision"],
        "commit":lib["commit"],"repository":lib["repository"],"library_error":lib["error"],
        "total":items.len(),"counts":counts,"items":items,
        "part_lock":(unique && !items.is_empty()).then_some(lock)}),
    )
}

#[test]
fn polygon_audit_distinguishes_flip_from_a_one_nm_copper_edit() {
    let land = json!({"id":"1","layer":"top_copper","shape":"polygon","mount":"smd",
        "xy_mm":[0,0],"size_mm":[2,1],"rotation":30,
        "polygon_nm":[[-1_000_000,-500_000],[1_000_000,0],[-1_000_000,500_000]]});
    let fp = json!({"type":"footprint","x":0,"y":0,"rotation":90,"layer":"B.Cu"});
    let mut pad = json!({"type":"pad","number":"1","x":0,"y":0,"w":2_000_000,"h":1_000_000,
        "shape":"polygon","mount":"smd","layer":"B.Cu","rotation":60,
        "polygon_nm":[[1_000_000,-500_000],[-1_000_000,0],[1_000_000,500_000]]});
    assert!(pad_matches(&fp, &pad, &land).unwrap());
    pad["polygon_nm"][1][1] = 1.into();
    assert!(!pad_matches(&fp, &pad, &land).unwrap());
}
