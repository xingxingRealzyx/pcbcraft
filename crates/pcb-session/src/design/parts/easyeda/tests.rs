use super::{Loaded, Part, Value, json, load};
use crate::design::parts::{builder, mapping};
use sha2::{Digest, Sha256};
use std::fs;

fn symbol() -> Value {
    json!({"head":{"docType":2,"x":"50","y":60,"c_para":{"pre":"J?","name":"HEADER"}},"shape":[
        "R~40~50~~~20~20~#000~1~0~none",
        "P~show~1~9~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~DATA^^1~35~55~0~1^^1^^0",
        "P~show~4~2~70~65~0~p2^^70~65^^M 60 65 h 10~#000^^1~56~65~0~VCC^^1~65~65~0~2^^0^^0"
    ]})
}

fn package() -> Value {
    json!({"head":{"docType":"4","x":4000,"y":"3000","c_para":{"package":"HDR"}},"shape":[
        "TRACK~1~3~~3999 3000 4001 3000~outline",
        r#"SVGNODE~{"layerid":"19","attrs":{"c_etype":"outline3D"}}"#,
        "SOLIDREGION~99~~M0 1L1 1Z~solid",
        "PAD~RECT~4005~3002~4~2~2~~2~0~4004 3000 4006 3000 4006 3004 4004 3004~90~p2~0~~Y~0~-0.10~0.2~4005,3002",
        "PAD~ELLIPSE~3995~2998~7~7~11~~1~1.5~~0~p1~0~~Y~0~~~3995,2998",
        "PAD~OVAL~3995~3010~4~8~11~~1~1~~90~p3~6~3993 3010 3997 3010~Y",
        "HOLE~4000~2990~1.25~np"
    ]})
}

fn part(params: &Value) -> Part {
    let Loaded::Part(part) = load(params).unwrap() else {
        panic!("expected one component")
    };
    *part
}

#[test]
fn standard_two_terminal_passives_require_matching_source_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("component.json");
    let args = json!({"symbol_path":file});
    for (prefix, tag, value, code) in [
        ("R?", "Chip Resistor - Surface Mount", "0Ω", "1"),
        (
            "C?",
            "Multilayer Ceramic Capacitors MLCC - SMD/SMT",
            "4.7µF",
            "0",
        ),
        ("L?", "Inductors/Coils/Transformers", "27nH", "0"),
    ] {
        let mut sym = symbol();
        sym["head"]["c_para"] = json!({"pre":prefix, "Value":value, "name":"Demo"});
        sym["shape"] = json!([
            format!(
                "P~show~{code}~2~30~55~180~p2^^30~55^^M30,55h10~#000^^1~43~55~0~2^^1~35~55~0~2^^0^^0"
            ),
            format!(
                "P~show~{code}~1~70~65~0~p1^^70~65^^M 60 65 h 10~#000^^1~56~65~0~1^^1~65~65~0~1^^0^^0"
            ),
        ]);
        let mut fp = package();
        fp["shape"] = json!([
            "PAD~RECT~3995~3000~4~2~1~~1~0~~0~p1~0~~Y",
            "PAD~RECT~4005~3000~4~2~1~~2~0~~0~p2~0~~Y",
        ]);
        let mut raw = json!({"tags":[tag], "dataStr":sym, "packageDetail":{"dataStr":fp}});
        let source = raw.to_string();
        fs::write(&file, &source).unwrap();
        let inferred = part(&args);
        assert_eq!(
            inferred.origin.unwrap()["inputs"]["symbol"]["source_sha256"],
            format!("{:x}", Sha256::digest(source.as_bytes()))
        );
        assert_eq!(inferred.symbol["pins"][0]["id"], "2");
        assert_eq!(inferred.symbol["pins"][1]["electrical_type"], "passive");
        assert_eq!(inferred.symbol["pins"][0]["electrical_type"], "passive");
        assert!(
            inferred
                .notes
                .iter()
                .any(|note| note.contains("按无源导入"))
        );
        raw["tags"] = json!([]);
        fs::write(&file, raw.to_string()).unwrap();
        let original = part(&args);
        assert_eq!(inferred.land, original.land);
        let expected = if code == "1" { "input" } else { "unspecified" };
        assert_eq!(original.symbol["pins"][0]["electrical_type"], expected);
    }
}

#[test]
fn standard_passive_preserves_conflicting_pin_and_package_data() {
    let tags = json!(["Chip Resistor - Surface Mount"]);
    let attrs = json!({"Value":"2.2kΩ"});
    let symbol = json!({"kind":"resistor", "pins":[
        {"id":"1", "name":"1", "electrical_type":"input"},
        {"id":"2", "name":"2", "electrical_type":"input"}]});
    let mut land = json!({"pads":[{"number":"1","mount":"smd"},{"number":"2","mount":"smd"}]});
    assert!(super::standard_passive(&tags, &attrs, &symbol, &land));
    for (key, value) in [
        ("name", json!("EN")),
        ("inverted", json!(true)),
        ("clock", json!(true)),
        ("electrical_type", json!("power_in")),
        ("electrical_type", json!("output")),
    ] {
        let mut other = symbol.clone();
        other["pins"][1][key] = value;
        assert!(!super::standard_passive(&tags, &attrs, &other, &land));
    }
    let mut multi = symbol.clone();
    multi["pins"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"3"}));
    assert!(!super::standard_passive(&tags, &attrs, &multi, &land));
    assert!(!super::standard_passive(
        &tags,
        &json!({"Value":"1uH"}),
        &symbol,
        &land
    ));
    land["pads"][1]["number"] = json!("3");
    assert!(!super::standard_passive(&tags, &attrs, &symbol, &land));
}

#[test]
fn two_files_preserve_actual_pin_number_direction_rotation_and_input_bytes() {
    let tmp = tempfile::tempdir().unwrap();
    let sym = tmp.path().join("symbol.json");
    let land = tmp.path().join("land.JSON");
    let raw = format!("\u{feff}{}\n", symbol());
    fs::write(&sym, &raw).unwrap();
    fs::write(&land, package().to_string()).unwrap();
    let args = json!({"symbol_path":sym,"footprint_path":land,"part_id":"J_TEST"});
    let p = part(&args);
    assert_eq!(p.prefix, "J");
    assert_eq!(p.symbol["pins"][0]["id"], "1");
    assert_eq!(p.symbol["pins"][0]["name"], "DATA");
    assert_eq!(p.symbol["pins"][0]["inverted"], true);
    assert_eq!(p.symbol["pins"][0]["connection_xy"], json!([-5.08, 1.27]));
    assert_eq!(p.symbol["pins"][1]["body_xy"], json!([2.54, -1.27]));
    assert_eq!(p.symbol["pins"][1]["electrical_type"], "power_in");
    assert_eq!(p.land["pin1_pad"], "1");
    let pads = &p.land["pads"];
    assert_eq!(pads[0]["xy_mm"], json!([1.27, -0.508]));
    assert_eq!(pads[0]["layer"], "bottom_copper");
    assert_eq!(pads[0]["rotation"], 90);
    assert_eq!(pads[1]["mount"], "thru_hole");
    assert_eq!(pads[1]["drill_mm"], json!(0.762));
    assert_eq!(pads[2]["drill_x_mm"], json!(0.508));
    assert_eq!(pads[2]["drill_y_mm"], json!(1.524));
    assert_eq!(pads[2]["id"], "1@2");
    assert_eq!(pads[3]["mount"], "np_thru_hole");
    assert_eq!(pads[3]["drill_mm"], json!(0.635));
    assert_eq!(mapping(&p, None).unwrap().len(), 3);
    let bundle = builder::candidate(&args).unwrap();
    let origin = &bundle["manifest"]["part"]["origin"];
    assert_eq!(origin["format"], "easyeda");
    assert_eq!(origin["inputs"]["symbol"]["source_file"], "symbol.json");
    assert_eq!(
        origin["inputs"]["symbol"]["source_sha256"],
        format!("{:x}", Sha256::digest(raw.as_bytes()))
    );
    assert_eq!(origin["inputs"]["land"]["source_file"], "land.JSON");
    for facet in ["symbol", "land"] {
        assert_eq!(
            crate::library::bundle_report(&bundle)["facet_status"][facet],
            "ready"
        );
    }
}

#[test]
fn wrapped_result_and_encoded_datastr_share_the_same_source_digest() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("combined.json");
    let combined = json!({"result":{"docType":2,"dataStr":symbol().to_string(),
        "packageDetail":{"docType":4,"dataStr":package()}}});
    fs::write(&path, combined.to_string()).unwrap();
    for args in [
        json!({"symbol_path":path}),
        json!({"footprint_path":path}),
        json!({"symbol_path":path,"footprint_path":path}),
    ] {
        let p = part(&args);
        let origin = p.origin.unwrap();
        assert_eq!(origin["inputs"]["land"], origin["inputs"]["symbol"]);
        assert_eq!(p.land["footprint_id"], "HDR");
        assert_eq!(p.land["pads"][0]["solder_mask_margin"], 50_800);
        assert_eq!(p.land["pads"][0]["solder_paste_margin"], -25_400);
    }
}

#[test]
fn reject_unsafe_geometries_and_unsupported_manufacturing_objects() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("combined.json");
    for invalid in [
        "PAD~POLYGON~4000~3000~5~5~1~~1~0~~0~x",
        "PAD~ELLIPSE~4000~3000~5~3~1~~1~0~~0~x",
        "PAD~RECT~4000~3000~5~5~11~~1~1~~0~x~0~~Y~0~~~4001,3000",
        "PAD~RECT~4000~3000~5~5~11~~1~1~~0~x~0~~N",
        "PAD~RECT~4000~3000~5~5~11~~1~1~~0~x~4~3999 2999 4001 3001~Y",
        "PAD~RECT~4000~3000~5~5~11~~1~1~~0~x~4~~Y",
        "PAD~RECT~4000~3000~5~5~1~~1~0~~0~x~0~~Y~0~-393.7~0.2",
        "PAD~RECT~4000~3000~5~5~1~~1~0~~0.7~x",
        "PAD~RECT~4000~3000~5~5~11~~1~0~~0~x",
        "PAD~RECT~4000~3000~5~5~1~~1~0~1 2 3 4~0~x",
        "PAD~RECT~4000~3000~5~5~1~~1@2~0~~0~x",
        "VIA~4000~3000~1~~0.3",
        "TRACK~1~1~~0 0 3 3",
        "SOLIDREGION~5~~M0 0L1 1Z~solid",
        r#"SVGNODE~{"layerid":"1","attrs":{"c_etype":"outline3D"}}"#,
        r#"SVGNODE~{"layerid":"19","attrs":{"c_etype":"copper"}}"#,
        "SOLIDREGION~99~~M0 0L1 1Z~cutout",
        "HOLE~nan~0~1",
    ] {
        let mut fp = package();
        fp["shape"].as_array_mut().unwrap().push(json!(invalid));
        let combined = json!({"dataStr":symbol(),"packageDetail":{"dataStr":fp}});
        fs::write(&path, combined.to_string()).unwrap();
        assert!(load(&json!({"symbol_path":path})).is_err(), "{invalid}");
    }
}

const CUSTOM_PAD: &str = "PAD~RECT~4000~3000~4~6~1~~1~0~~0~p1~0~~Y~0~-393.7008~0.2000~4000,3000";
const WINDOW: &str =
    "SOLIDREGION~5~~M4000.5,2999 L4001.5,2999 L4001.5,3001 L4000.5,3001 Z~solid~gge1~~~~0";

fn convert_shapes(shapes: &[&str]) -> super::Fallible<Value> {
    let mut fp = package();
    fp["shape"] = json!(shapes);
    super::land::convert(&super::Geometry::new(&fp, "4")?, "HDR")
}

#[test]
fn independent_paste_preserves_split_concave_contours_and_mixed_pads() {
    let land = convert_shapes(&[
        "SOLIDREGION~5~~M 3998.8750 2997.25 L 3999.9999 2997.25 L 3999.9999 2998 L 3999.5 2998 L 3999.5 3001 L 3998.8750 3001 Z ~solid~gge3~~~~0",
        CUSTOM_PAD,
        WINDOW,
        "PAD~RECT~4005~3002~4~2~2~~2~0~~90~p2~0~~Y~0~-393.7008~0.2000~4005,3002",
        "PAD~RECT~4009~3000~4~2~1~~3~0~~0~p3~0~~Y~0~-0.10~0.2",
        "SOLIDREGION~6~~M4004.5,3001L4005.5 3001 4005.5 3003 4004.5,3003 4004.5,3001z~solid",
    ]).unwrap();
    let pads = land["pads"].as_array().unwrap();
    assert_eq!(pads.len(), 3);
    assert_eq!(pads[0]["size_mm"], json!([1.016, 1.524]));
    assert_eq!(pads[1]["rotation"], 90);
    for pad in &pads[..2] {
        assert_eq!(pad["mask"], true);
        assert_eq!(pad["solder_mask_margin"], 50_800);
        assert_eq!(pad["paste"], false);
        assert!(pad.get("solder_paste_margin").is_none());
    }
    assert_eq!(pads[2]["paste"], true);
    assert_eq!(pads[2]["solder_paste_margin"], -25_400);
    assert_eq!(
        land["paste_apertures"],
        json!([
            {"layer":"F.Paste","points_nm":[[-285_750,698_500],[-25,698_500],[-25,508_000],
                [-127_000,508_000],[-127_000,-254_000],[-285_750,-254_000]]},
            {"layer":"F.Paste","points_nm":[[127_000,254_000],[381_000,254_000],
                [381_000,-254_000],[127_000,-254_000]]},
            {"layer":"B.Paste","points_nm":[[1_143_000,-254_000],[1_397_000,-254_000],
                [1_397_000,-762_000],[1_143_000,-762_000]]}
        ])
    );
}

#[test]
fn suppressed_paste_requires_a_replacement_on_the_correct_side_and_pad() {
    assert!(convert_shapes(&[CUSTOM_PAD]).is_err());
    let back = WINDOW.replace("~5~", "~6~");
    let remote = CUSTOM_PAD.replace("4000", "4010");
    let tangent = "SOLIDREGION~5~~M4002 3000L4003 3000L4002 3001Z~solid";
    for shapes in [
        [CUSTOM_PAD, back.as_str()],
        [CUSTOM_PAD, tangent],
        [remote.as_str(), WINDOW],
    ] {
        assert!(convert_shapes(&shapes).is_err(), "{shapes:?}");
    }
    assert!(convert_shapes(&[CUSTOM_PAD, WINDOW, &remote]).is_err());
    for margin in ["-2", "-393.69999", "-393.7001", "-393.70081"] {
        let invalid = CUSTOM_PAD.replace("-393.7008", margin);
        assert!(convert_shapes(&[&invalid, WINDOW]).is_err(), "{margin}");
    }
    let normal = CUSTOM_PAD.replace("-393.7008", "0");
    let land = convert_shapes(&[&normal, WINDOW]).unwrap();
    assert_eq!(land["pads"][0]["paste"], true);
    assert_eq!(land["paste_apertures"].as_array().unwrap().len(), 1);
}

#[test]
fn standard_suppression_markers_require_the_same_physical_checks() {
    for margin in ["-393.7008", "-393.7", "-393.7000"] {
        let pad = CUSTOM_PAD.replace("-393.7008", margin);
        let land = convert_shapes(&[WINDOW, &pad]).unwrap();
        assert_eq!(land["pads"][0]["paste"], false);
        assert!(land["pads"][0].get("solder_paste_margin").is_none());
        assert_eq!(land["pads"][0]["solder_mask_margin"], 50_800);
        assert!(convert_shapes(&[&pad]).is_err());
        assert!(convert_shapes(&[&pad, &WINDOW.replace("~5~", "~6~")]).is_err());
        let tangent = "SOLIDREGION~5~~M4002 3000L4003 3000L4002 3001Z~solid";
        assert!(convert_shapes(&[&pad, tangent]).is_err());
        assert!(convert_shapes(&[&pad, &pad.replace("4000", "4010"), WINDOW]).is_err());
        assert!(convert_shapes(&[&pad.replace("0.2000", margin), WINDOW]).is_err());
    }
}

#[test]
fn circular_stencil_retains_endpoints_sweep_area_and_layer() {
    let pad = CUSTOM_PAD
        .replace("-393.7008", "-393.7")
        .replace("~1~~1~", "~2~~1~");
    let region =
        "SOLIDREGION~6~~M3999,3001A1,1 0 0 1 3999,2999L4001 2999A1 1 0 0 1 4001 3001Z~solid";
    let land = convert_shapes(&[&pad, region]).unwrap();
    assert_eq!(land["pads"][0]["paste"], false);
    let windows = crate::design::paste::apertures(&land).unwrap();
    assert_eq!(windows.len(), 1);
    assert!(windows[0].bottom);
    let points = &windows[0].points;
    assert_eq!(points[0], [-254_000, -254_000]);
    assert_eq!(points.last(), Some(&[254_000, -254_000]));
    assert!(points.contains(&[-254_000, 254_000]));
    assert!(points.contains(&[254_000, 254_000]));
    // Arc chords must stay within 100 nm plus integer rounding of the cap.
    let mut area2 = 0_i64;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        area2 += a[0] * b[1] - b[0] * a[1];
        if a[0].signum() == b[0].signum() {
            let x = ((a[0] + b[0]).abs() as f64) / 2. - 254_000.;
            let y = (a[1] + b[1]) as f64 / 2.;
            assert!((x.hypot(y) - 254_000.).abs() <= 101.);
        }
    }
    let expected = (4. + std::f64::consts::PI) * 254_000_f64.powi(2);
    assert!((-area2 as f64 / 2. / expected - 1.).abs() < 0.0003);
}

#[test]
fn rotated_elliptical_arcs_handle_repetition_and_large_arc_selection() {
    // Two half-ellipses share one A command. Start and end coincide only
    // across the two arcs, so the explicit closing vertex must be removed.
    let oval = "SOLIDREGION~5~~M4000,2998A2 1 90 0 0 4000 3002 2 1 90 0 0 4000 2998z~solid";
    let land = convert_shapes(&[CUSTOM_PAD, oval]).unwrap();
    let windows = crate::design::paste::apertures(&land).unwrap();
    let points = &windows[0].points;
    assert_eq!(points[0], [0, 508_000]);
    assert!(points[1][0] < 0);
    assert!(points.contains(&[0, -508_000]));
    assert!(
        points
            .iter()
            .all(|&[x, y]| ((2. * x as f64).hypot(y as f64) - 508_000.).abs() < 2.)
    );
    let sector = "SOLIDREGION~5~~M4001 3000A1 1 0 1 1 4000 2999Z~solid";
    let land = convert_shapes(&[CUSTOM_PAD, sector]).unwrap();
    let windows = crate::design::paste::apertures(&land).unwrap();
    assert!(
        windows[0]
            .points
            .iter()
            .any(|&[x, y]| x < -253_899 && y.abs() < 8_000)
    );
}

#[test]
fn invalid_arcs_cannot_silently_become_straight_lines_or_partial_windows() {
    for arc in [
        "0 1 0 0 1 4001 3000",
        "-1 1 0 0 1 4001 3000",
        "1 1 0 0 1 3999 3000",
        "1 1 0 0 2 4001 3000",
        "1 1 0 0.5 0 4001 3000",
        "1 1 0 0 1 4001",
        "1 1 0 0 1 4001 3000,",
        "10000 10000 0 1 1 4001 3000",
    ] {
        let region = format!("SOLIDREGION~5~~M3999 3000A{arc}L4000 3001Z~solid");
        assert!(convert_shapes(&[CUSTOM_PAD, &region]).is_err(), "{arc}");
    }
}

#[test]
fn reject_unrepresentable_or_malformed_stencil_regions_without_approximating() {
    let normal = CUSTOM_PAD.replace("-393.7008", "0");
    for invalid in [
        WINDOW.replace("~solid", "~cutout"),
        WINDOW.replace("~5~~", "~5~GND~"),
        WINDOW.replace("~~~~0", "~~extra~~0"),
        WINDOW.replace(" Z", ""),
        WINDOW.replace(" Z", " Z M4000 3000 L3999 3000 L4000 2999 Z"),
        WINDOW.replace(" L4001.5,2999", " Q4001,2998 4001.5,2999"),
        WINDOW.replace("4000.5,2999", "4000.5,,2999"),
        WINDOW.replace("4000.5,2999", "NaN,2999"),
        WINDOW.replace("4000.5,2999", "4000.5"),
        "SOLIDREGION~5~~M4000 3000L4001 3001L4000 3001L4001 3000Z~solid".into(),
        "SOLIDREGION~5~~M4000 3000L4001 3000L4002 3000Z~solid".into(),
    ] {
        assert!(convert_shapes(&[&normal, &invalid]).is_err(), "{invalid}");
    }
}

#[test]
fn reject_boards_subparts_ambiguous_ids_and_unmatched_mappings() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("combined.json");
    let mut value = json!({"dataStr":symbol(),"packageDetail":{"dataStr":package()}});
    let params = json!({"symbol_path":path,"part_id":"J"});
    let invalid = |data: &Value| {
        fs::write(&path, data.to_string()).unwrap();
        assert!(builder::candidate(&params).is_err());
    };
    for (field, change) in [
        ("/packageDetail/dataStr/head/docType", json!(3)),
        ("/dataStr/head/docType", json!(1)),
        ("/dataStr/shape/2", value["dataStr"]["shape"][1].clone()),
        ("/dataStr/shape/2", json!("P~show~0~2~1~2")),
        (
            "/dataStr/shape/2",
            json!("P~show~2~2^^0~0^^M0 0v10^^1~0~0~0~O^^1~0~0~0~3"),
        ),
        ("/packageDetail/dataStr/head/y", Value::Null),
    ] {
        let mut changed = value.clone();
        *changed.pointer_mut(field).unwrap() = change;
        invalid(&changed);
    }
    value["dataStr"]["head"]["puuid"] = json!("one");
    value["packageDetail"]["uuid"] = json!("two");
    invalid(&value);
    value["packageDetail"]["uuid"] = json!("one");
    value["subparts"] = json!([{}]);
    invalid(&value);
}

#[test]
fn managed_workflow_preserves_per_pad_openings_and_rechecks_import_fingerprint() {
    use crate::design::DesignSession;
    let tmp = tempfile::tempdir().unwrap();
    let source = tmp.path().join("fixture.json");
    let mut mixed = package();
    mixed["shape"].as_array_mut().unwrap().push(json!(
        "PAD~POLYGON~4010~3000~4~4~1~~2~0~4008 2998 4012 2998 4012 2999 4011 2999 4011 3001 4012 3001 4012 3002 4008 3002~0~c"
    ));
    let combined = json!({"dataStr":symbol(),"packageDetail":{"dataStr":mixed}});
    fs::write(&source, combined.to_string()).unwrap();
    let mut s = DesignSession::with_library_home(tmp.path().join("sandbox"));
    let preview = s
        .request(
            "parts.import",
            json!({"format":"easyeda","part_id":"TEST","symbol_path":source,"preview":true}),
        )
        .unwrap();
    let path = tmp.path().join("demo.IntLib");
    let build = json!({"library_id":"demo","path":path,"items":[{"part_id":"TEST","symbol_path":source,"expected_model_key":preview["model_key"]}]});
    fs::write(&source, format!("{combined}\n")).unwrap();
    assert!(s.request("parts.build", build.clone()).is_err());
    assert!(!path.exists());
    fs::write(&source, combined.to_string()).unwrap();
    let candidate = s.request("parts.build", build).unwrap();
    s.request("parts.install",json!({"path":path,"preview":false,"expected_sha256":candidate["sha256"],"expected_current":"none"})).unwrap();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    s.request("parts.place", json!({"part_id":"TEST","reference":"J1"}))
        .unwrap();
    s.request("sheet.to_pcb", json!({})).unwrap();
    let doc = s.request("document.get", json!({})).unwrap();
    let objects = doc["data"]["objects"].as_array().unwrap();
    let smd = objects.iter().find(|o| o["land_id"] == "2").unwrap();
    assert_eq!(smd["layer"], "Bottom Layer");
    assert_eq!(smd["solder_mask_margin"], 50_800);
    assert_eq!(smd["solder_paste_margin"], -25_400);
    let slot = objects.iter().find(|o| o["land_id"] == "1@2").unwrap();
    assert_eq!(slot["drill_x"], 508_000);
    assert_eq!(slot["drill_y"], 1_524_000);
    assert_eq!(slot["rotation"], 90);
    let contour = objects.iter().find(|o| o["land_id"] == "2@2").unwrap();
    assert_eq!(contour["polygon_nm"][3], json!([254_000, 254_000]));
    let id = objects.iter().find(|o| o["type"] == "footprint").unwrap()["id"].clone();
    s.request(
        "object.update",
        json!({"id":id,"changes":{"layer":"B.Cu","rotation":90}}),
    )
    .unwrap();
    let flipped = s.request("object.list", json!({})).unwrap();
    let back = flipped["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["land_id"] == "2@2")
        .unwrap();
    assert_eq!(back["polygon_nm"][3], json!([-254_000, 254_000]));
    assert_eq!(back["rotation"], 90);
    assert_eq!(
        s.request("parts.audit", json!({})).unwrap()["counts"]["baseline"],
        1
    );
}

#[test]
fn cutouts_may_only_be_omitted_on_the_declared_lead_illustration_layer() {
    let mut fp = package();
    fp["shape"]
        .as_array_mut()
        .unwrap()
        .push(json!("SOLIDREGION~100~~M1 1L2 2Z~cutout"));
    for (layer, permitted) in [
        ("100~LeadShapeLayer~#CC9999", true),
        ("100~BoardOutLine~#FF0000", false),
        ("10~LeadShapeLayer~#CC9999", false),
    ] {
        fp["layers"] = json!([layer]);
        let geo = super::Geometry::new(&fp, "4").unwrap();
        assert_eq!(super::land::convert(&geo, "HDR").is_ok(), permitted);
    }
}

#[test]
fn preview_matches_reopened_native_geometry_after_unit_conversion() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("header.json");
    let output = dir.path().join("header.PcbPart");
    let mut fp = package();
    fp["shape"][4] = json!("PAD~ELLIPSE~3995~2998~7~7~11~~1~1.9685~~0~p1~0~~Y~0~~~3995,2998");
    let raw = json!({"dataStr":symbol(),"packageDetail":{"dataStr":fp}});
    fs::write(&file, raw.to_string()).unwrap();
    let mut spec = json!({"part_id":"Port","symbol_path":file,"preview":true});
    let view = builder::preview(&spec).unwrap();
    spec.as_object_mut().unwrap().remove("preview");
    spec["expected_model_key"] = view["model_key"].clone();
    builder::build(&json!({"library_id":"Lab","items":[spec],"path":output})).unwrap();
    let restored = builder::preview(
        &json!({"part_id":"Port","format":"pcbcraft","path":output,"preview":true}),
    )
    .unwrap();
    for candidate in [&view, &restored] {
        assert_eq!(candidate["origin"]["status"], "unreviewed");
        assert_eq!(candidate["origin"]["baseline"], false);
    }
    for key in ["pins", "pads", "pin_pad_map"] {
        assert_eq!(view[key], restored[key]);
    }
}

#[test]
fn shared_catalog_designator_and_value_keep_source_geometry() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("header.json");
    let mut sym = symbol();
    sym["head"]["c_para"]["pre"] = json!("USB?");
    let raw = json!({"dataStr":sym,"packageDetail":{"dataStr":package()}});
    fs::write(&path, raw.to_string()).unwrap();
    let mut p = json!({"format":"easyeda","part_id":"Header","symbol_path":path,"preview":true});
    let original = builder::preview(&p).unwrap();
    assert_eq!(original["prefix"], "USB");
    p["prefix"] = json!("J");
    p["name"] = json!("HDR-2");
    p["value"] = json!("1x02");
    let candidate = builder::preview(&p).unwrap();
    assert_eq!(candidate["prefix"], "J");
    assert_eq!(candidate["reference"], "J1");
    assert_eq!(candidate["symbol_kind"], "connector");
    assert_eq!(candidate["value"], "1x02");
    assert_eq!(candidate["name"], "HDR-2");
    for key in ["pads", "pins", "pin_pad_map"] {
        assert_eq!(candidate[key], original[key]);
    }
    assert_eq!(
        candidate["origin"]["facets"]["land"]["source_sha256"],
        original["origin"]["facets"]["land"]["source_sha256"]
    );
    for invalid in ["", "J1", "J?", "../U"] {
        p["prefix"] = json!(invalid);
        assert!(builder::preview(&p).is_err());
    }
}

#[test]
fn standard_records_written_precision_before_converting_dimensions() {
    let mut package = package();
    package["shape"] = json!([
        "PAD~ELLIPSE~3995~2998~3.1496~3.1496~11~~1~0.9843~~0~p1~0~~Y",
        "PAD~ELLIPSE~4005~2998~3.14960~3.14960~11~~2~0.98430~~0~p2~0~~Y",
        "HOLE~4000~2990~1.2795~np"
    ]);
    let geo = super::Geometry::new(&package, "4").unwrap();
    let land = super::land::convert(&geo, "Demo").unwrap();
    assert_eq!(land["pads"][0]["dimension_decimals"], 4);
    assert_eq!(land["pads"][1]["dimension_decimals"], 5);
    assert_eq!(land["pads"][2]["dimension_decimals"], 4);
    assert_eq!(land["pads"][0]["size_mm"], land["pads"][1]["size_mm"]);
}

#[test]
fn polygon_pad_uses_local_unrotated_nm_even_when_size_fields_are_stale() {
    let raw = "PAD~POLYGON~4000~3000~8~7~1~~1~0~3999 2998 4001 2998 4001 3002 4001 3002 4000 3002 4000 3001 3999 3001 3999 2998~90~a~0~~Y~0~0~0.2";
    let land = convert_shapes(&[raw]).unwrap();
    let p = &land["pads"][0];
    assert_eq!(p["shape"], "polygon");
    assert_eq!(p["rotation"], 90);
    assert_eq!(p["size_mm"], json!([1.016, 0.508]));
    assert_eq!(
        p["polygon_nm"],
        json!([
            [508_000, 254_000],
            [508_000, -254_000],
            [-508_000, -254_000],
            [-508_000, 0],
            [-254_000, 0],
            [-254_000, 254_000]
        ])
    );
    assert_eq!(p["solder_mask_margin"], 50800);
    assert!(convert_shapes(&[&raw.replace("~1~~1~0~", "~11~~1~0.1~")]).is_err());
}

#[test]
fn polygon_copper_must_be_simple_with_a_usable_anchor_and_real_paste_contact() {
    for points in [
        "3999 2999 4001 3001 4001 2999 3999 3001",
        "4000 3000 4002 3000 4000 3002",
        "4001 3001 4002 3001 4001 3002",
        "3999 2999 4001 2999 4001 3001 3999",
    ] {
        let raw = format!("PAD~POLYGON~4000~3000~2~2~1~~1~0~{points}~0~pad");
        assert!(convert_shapes(&[&raw]).is_err(), "{points}");
    }
    let pad = "PAD~POLYGON~4000~3000~4~4~1~~1~0~3998 2998 4002 2998 4002 2999 4001 2999 4001 3001 4002 3001 4002 3002 3998 3002~0~p~0~~Y~0~-393.7008~0.2";
    let notch = "SOLIDREGION~5~~M4001.2 3000 L4001.8 3000 L4001.8 3000.8 Z~solid";
    assert!(convert_shapes(&[pad, notch]).is_err());
    assert!(convert_shapes(&[pad, &notch.replace("4001.", "4000.")]).is_ok());
}
