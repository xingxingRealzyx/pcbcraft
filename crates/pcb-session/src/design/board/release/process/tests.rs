use super::*;

fn board(items: &Value) -> Value {
    let mut data = json!({"objects":[{"type":"outline","id":"edge","x":0,"y":0,"w":20_000_000,"h":10_000_000}]});
    data["objects"]
        .as_array_mut()
        .unwrap()
        .extend(rows(items).iter().cloned());
    data
}

fn codes(report: &Value) -> Vec<&str> {
    rows(&report["diagnostics"])
        .iter()
        .map(|d| d["code"].as_str().unwrap())
        .collect()
}

#[test]
fn inputs_are_validated_before_drawing() {
    for invalid in [
        json!(null),
        json!({"cost":42}),
        json!({"mask":"bogus"}),
        json!({"finish":true}),
        json!({"via_fill":"tented"}),
        json!({"impedance":[{"net":"A","layer":"F.Cu","target_ohm":50}]}),
        json!({"impedance":[{"net":"A","negative_net":"A","layer":"F.Cu","reference_layer":"B.Cu","target_ohm":50}]}),
        json!({"impedance":[{"net":"A","layer":"F.Cu","reference_layer":"B.Cu","target_ohm":50,"er":7}]}),
    ] {
        assert!(validate(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn checks_layer_specific_floors_without_mutating_design() {
    let mut data = board(&json!([
        {"type":"track","id":"a","x":0,"y":0,"x2":2_000_000,"y2":0,"width":100_000,"net":"A"},
        {"type":"track","id":"b","x":0,"y":200_000,"x2":2_000_000,"y2":200_000,"width":100_000,"net":"B"}
    ]));
    let config = json!({});
    let report = inspect(&data, &config).unwrap();
    assert_eq!(report["board_size_nm"], json!([20_000_000, 10_000_000]));
    assert_eq!(report["limits"]["min_trace_nm"], json!([100_000, 100_000]));
    assert_eq!(codes(&report), Vec::<&str>::new());
    data["layers"] = json!([{"name":"F.Cu","copper_nm":70_000},"In1.Cu","In2.Cu",{"name":"B.Cu","copper_nm":70_000}]);
    let frozen = data.clone();
    let r = inspect(&data, &config).unwrap();
    assert_eq!(data, frozen);
    assert_eq!(
        r["limits"]["min_trace_nm"],
        json!([150_000, 90_000, 90_000, 150_000])
    );
    assert_eq!(codes(&r), vec!["JLC_TRACE", "JLC_TRACE", "JLC_SPACING"]);
    data["objects"][1]["layer"] = json!("In1.Cu");
    data["objects"][2]["layer"] = json!("In1.Cu");
    assert!(codes(&inspect(&data, &config).unwrap()).is_empty());
}

#[test]
fn stack_and_routing_size_are_checked() {
    let mut data = board(&json!([]));
    data["layers"] = json!(stackup::canonical(6));
    data["board_thickness_nm"] = json!(300_000);
    data["objects"][0]["w"] = json!(600_000_000);
    let r = inspect(&data, &json!({"finish":"lead_free_hasl"})).unwrap();
    assert!(codes(&r).contains(&"JLC_FINISH"));
    assert!(codes(&r).contains(&"JLC_SIZE"));
    assert!(codes(&r).contains(&"JLC_THICKNESS"));
    data["layers"] = json!([{"name":"F.Cu","copper_nm":12_000},"B.Cu"]);
    let r = inspect(&data, &json!({"mask":"pink"})).unwrap();
    assert!(codes(&r).contains(&"JLC_COPPER"));
    assert!(
        rows(&r["diagnostics"])
            .iter()
            .any(|d| d["code"] == "JLC_MASK_REVIEW" && d["severity"] == "warning")
    );
}

#[test]
fn a_missing_color_threshold_is_an_order_note_without_an_invented_limit() {
    let mut data = board(&json!([
        {"type":"pad","id":"a","x":0,"y":0,"w":500_000,"h":500_000,"net":"A"},
        {"type":"pad","id":"b","x":620_000,"y":0,"w":500_000,"h":500_000,"net":"A"}
    ]));
    for color in ["pink", "matte_green", "matte_black"] {
        let result = inspect(&data, &json!({"mask":color})).unwrap();
        assert!(result["limits"]["mask_gap_nm"].is_null());
        assert!(!codes(&result).contains(&"JLC_MASK_GAP"));
        assert!(
            rows(&result["diagnostics"])
                .iter()
                .any(|d| d["code"] == "JLC_MASK_REVIEW"
                    && d["severity"] == "info"
                    && d["reason"] == "order_option")
        );
    }
    data["layers"] = json!([{"name":"F.Cu","copper_nm":70_000},{"name":"B.Cu","copper_nm":70_000}]);
    let known = inspect(&data, &json!({"mask":"pink"})).unwrap();
    assert_eq!(known["limits"]["mask_gap_nm"], 200_000);
    assert!(!codes(&known).contains(&"JLC_MASK_REVIEW"));
    assert!(codes(&known).contains(&"JLC_MASK_GAP"));
}

#[test]
fn drill_not_annulus_requires_filling_even_for_tented_and_same_net() {
    let mut data = board(&json!([
        {"type":"pad","id":"ep","x":0,"y":0,"w":1_000_000,"h":2_000_000,"rotation":90,"net":"GND"},
        {"type":"via","id":"center","x":900_000,"y":0,"drill":300_000,"diameter":500_000,"net":"GND","tented":true},
        {"type":"via","id":"adjacent","x":0,"y":700_000,"drill":300_000,"diameter":500_000,"net":"GND"}
    ]));
    let r = inspect(&data, &json!({})).unwrap();
    assert_eq!(codes(&r), vec!["JLC_VIA_IN_PAD"]);
    assert_eq!(r["via_in_pad"][0]["object_id"], "center");
    assert_eq!(r["via_in_pad"][0]["pad_id"], "ep");
    assert_eq!(r["via_in_pad"][0]["drill_nm"], 300_000);
    let r = inspect(&data, &json!({"via_fill":"resin_cap"})).unwrap();
    assert!(codes(&r).is_empty());
    data["objects"][2]["drill"] = json!(600_000);
    data["objects"][2]["diameter"] = json!(700_000);
    let r = inspect(&data, &json!({"via_fill":"copper_cap"})).unwrap();
    assert!(codes(&r).contains(&"JLC_VIA_FILL"));
}

#[test]
fn holes_are_checked_across_nets_and_slot_rotation() {
    let data = board(&json!([
        {"type":"via","id":"v1","x":4_000_000,"y":0,"net":"GND"},
        {"type":"via","id":"v2","x":4_499_999,"y":0,"net":"GND"},
        {"type":"pad","id":"p1","x":0,"y":0,"w":1_200_000,"h":800_000,"drill_x":900_000,"drill_y":400_000,"drill":400_000,"rotation":90,"net":"GND"},
        {"type":"pad","id":"p2","x":0,"y":1_000_000,"w":900_000,"h":900_000,"drill":400_000,"net":"GND"}
    ]));
    let r = inspect(&data, &json!({})).unwrap();
    assert_eq!(
        codes(&r).iter().filter(|&&c| c == "JLC_HOLE_GAP").count(),
        2
    );
    assert!(codes(&r).contains(&"JLC_RING"));
    assert!(codes(&r).contains(&"JLC_SLOT_WIDTH"));
    assert!(codes(&r).contains(&"JLC_SLOT_LENGTH"));
}

#[test]
fn edge_mask_and_silk_are_physical() {
    let data = board(&json!([
        {"type":"pad","id":"p1","x":0,"y":0,"w":500_000,"h":500_000,"net":"A"},
        {"type":"pad","id":"p2","x":620_000,"y":0,"w":500_000,"h":500_000,"net":"A"},
        {"type":"track","id":"rim","x":0,"y":4_760_000,"x2":4_000_000,"y2":4_760_000,"width":100_000,"net":"A"},
        {"type":"text","id":"label","x":0,"y":0,"size":600_000,"thickness":90_000,"text":"X","layer":"F.SilkS"}
    ]));
    let r = inspect(&data, &json!({"mask":"black"})).unwrap();
    for expected in [
        "JLC_SILK_HEIGHT",
        "JLC_SILK_WIDTH",
        "JLC_SILK_GAP",
        "JLC_MASK_GAP",
        "JLC_EDGE",
    ] {
        assert!(codes(&r).contains(&expected), "{expected}: {r}");
    }
    assert!(!codes(&inspect(&data, &json!({"mask":"green"})).unwrap()).contains(&"JLC_MASK_GAP"));
}

#[test]
fn segmented_ground_ring_has_one_mask_opening() {
    let mut data = board(&json!([{"type":"footprint","id":"mic","x":0,"y":0}]));
    let pads = data["objects"].as_array_mut().unwrap();
    for i in 0..36 {
        let angle = i * 10;
        let (s, c) = f64::from(angle).to_radians().sin_cos();
        pads.push(
            json!({"type":"pad","id":format!("g{i}"),"parent":"mic","number":"5","net":"GND",
            "x":(810_000.0*c).round() as i64,"y":(810_000.0*s).round() as i64,
            "shape":"oval","w":460_000,"h":602_000,"rotation":angle}),
        );
    }
    let frozen = data.clone();
    let r = inspect(&data, &json!({})).unwrap();
    assert_eq!(data, frozen);
    assert!(!codes(&r).contains(&"JLC_MASK_GAP"), "{r}");
    // A real adjacent opening remains subject to web spacing.
    data["objects"].as_array_mut().unwrap().push(json!({
        "type":"pad","id":"rim","parent":"mic","number":"6","net":"GND",
        "x":1_200_000,"y":0,"shape":"circle","w":200_000,"h":200_000
    }));
    assert!(codes(&inspect(&data, &json!({})).unwrap()).contains(&"JLC_MASK_GAP"));
}

#[test]
fn mask_groups_require_matching_pin_and_actual_overlap_on_the_same_face() {
    let count = |data: &Value| {
        let r = inspect(data, &json!({})).unwrap();
        codes(&r).iter().filter(|&&c| c == "JLC_MASK_GAP").count()
    };
    let data = board(&json!([
        {"type":"footprint","id":"m","x":0,"y":0},
        {"type":"footprint","id":"n","x":4_000_000,"y":0},
        {"type":"pad","id":"a","parent":"m","number":"5","net":"GND","x":0,"y":0,"w":500_000,"h":500_000},
        {"type":"pad","id":"b","parent":"m","number":"5","net":"GND","x":550_000,"y":0,"w":500_000,"h":500_000},
        {"type":"pad","id":"link","parent":"m","number":"5","net":"GND","x":275_000,"y":0,"w":200_000,"h":500_000}
    ]));
    // a and b have a narrow gap but "link" makes one continuous opening.
    assert_eq!(count(&data), 0);
    for (field, value) in [
        ("layer", json!("B.Cu")),
        ("number", json!("6")),
        ("parent", json!("n")),
        ("number", json!("")),
        ("parent", json!(null)),
        ("net", json!("VDD")),
        ("mask", json!(false)),
        ("solder_mask_margin", json!(-80_000)),
        ("w", json!(50_000)), // exactly tangent to both openings
    ] {
        let mut disconnected = data.clone();
        disconnected["objects"][5][field] = value;
        assert!(count(&disconnected) > 0, "{disconnected}");
    }
}

#[test]
fn impedance_uses_routed_gap_width_and_actual_reference() {
    let mut data = board(&json!([
        {"type":"track","id":"u","net":"D+","x":0,"y":0,"x2":2_000_000,"y2":0,"width":180_000},
        {"type":"track","id":"v","net":"D-","x":0,"y":350_000,"x2":2_000_000,"y2":350_000,"width":180_000},
        {"type":"zone","id":"g","layer":"In1.Cu","x":0,"y":0,"net":"GND","filled":true,"filled_polygons":[[[-4_000_000,-2_000_000],[4_000_000,-2_000_000],[1_000_000,3_000_000]]]}
    ]));
    data["layers"] = json!([{"name":"F.Cu","z_nm":0},{"name":"In1.Cu","z_nm":125_000,"er":4.2},{"name":"In2.Cu","z_nm":1_475_000},{"name":"B.Cu","z_nm":1_600_000}]);
    let mut options = json!({"impedance":[{"net":"D+","negative_net":"D-","gap":170_000,"layer":"F.Cu","reference_layer":"In1.Cu","target_ohm":90,"tolerance_pct":10}]});
    let r = inspect(&data, &options).unwrap();
    let m = &r["impedance"][0]["measurements"][0];
    assert_eq!(m["width_nm"], 180_000);
    assert_eq!(m["gap_nm"], 170_000);
    assert!(m["estimated_ohm"].is_f64());
    assert!(!codes(&r).contains(&"JLC_REFERENCE"), "{r}");
    data["objects"][3]["layer"] = json!("In2.Cu");
    options["impedance"][0]["target_ohm"] = json!(45);
    options["impedance"][0]["gap"] = json!(200_000);
    let r = inspect(&data, &options).unwrap();
    for expected in ["JLC_REFERENCE", "JLC_IMPEDANCE", "JLC_PAIR_GAP"] {
        assert!(codes(&r).contains(&expected), "{expected}: {r}");
    }
}

#[test]
fn pad_spacing_relaxation_only_applies_to_bga() {
    let mut data = board(&json!([
        {"type":"footprint","id":"pkg","x":0,"y":0,"library":"QFN64"},
        {"type":"pad","id":"land","x":0,"y":0,"w":240_000,"h":240_000,"net":"P","parent":"pkg"},
        {"type":"track","id":"signal","x":-1_000_000,"y":260_000,"x2":1_000_000,"y2":260_000,"width":90_000,"net":"S"}
    ]));
    data["layers"] = json!(stackup::canonical(4));
    let report = inspect(&data, &json!({})).unwrap();
    assert_eq!(codes(&report), vec!["JLC_PAD_TRACE"]);
    data["objects"][1]["library"] = json!("BGA64");
    assert!(codes(&inspect(&data, &json!({})).unwrap()).is_empty());
    assert_eq!(
        codes(&inspect(&data, &json!({"finish":"osp"})).unwrap()),
        vec!["JLC_BGA_FINISH"]
    );
    data["objects"][2]["w"] = json!(190_000);
    assert_eq!(codes(&inspect(&data, &json!({})).unwrap()), vec!["JLC_BGA"]);
}

#[test]
fn special_drilling_is_explicit() {
    let mut data = board(&json!([
        {"type":"via","id":"v","x":0,"y":0,"drill":100_000,"diameter":200_000,"mask":true,"net":"GND"}
    ]));
    let report = inspect(&data, &json!({"via_fill":"ink"})).unwrap();
    for expected in ["JLC_DRILL", "JLC_INK_MASK", "JLC_VIA_FILL"] {
        assert!(codes(&report).contains(&expected), "{report}");
    }
    data["board_thickness_nm"] = json!(1_000_000);
    assert_eq!(
        codes(&inspect(&data, &json!({})).unwrap()),
        vec!["JLC_SMALL_DRILL"]
    );
    data["layers"] = json!(stackup::canonical(4));
    data["objects"][1]["end_layer"] = json!("In1.Cu");
    data["objects"][1]["via_type"] = json!("micro");
    assert!(codes(&inspect(&data, &json!({})).unwrap()).contains(&"JLC_HDI"));
}

#[test]
fn split_pair_tracks_retain_each_measured_width_and_gap() {
    let data = board(&json!([
        {"type":"track","id":"a","net":"P","x":0,"y":0,"x2":2_000_000,"y2":0,"width":160_000},
        {"type":"track","id":"b1","net":"N","x":0,"y":350_000,"x2":1_000_000,"y2":350_000,"width":180_000},
        {"type":"track","id":"b2","net":"N","x":1_000_000,"y":400_000,"x2":2_000_000,"y2":400_000,"width":180_000}
    ]));
    let options = json!({"impedance":[{"net":"P","negative_net":"N","layer":"F.Cu","reference_layer":"B.Cu","target_ohm":90}]});
    let r = inspect(&data, &options).unwrap();
    let m = rows(&r["impedance"][0]["measurements"]);
    assert_eq!(m.len(), 4, "{r}");
    assert_eq!(m[0]["gap_nm"], 180_000);
    assert_eq!(m[1]["gap_nm"], 230_000);
    assert_eq!(m[2]["width_nm"], 180_000);
    assert_eq!(r["impedance"][0]["uncoupled"], 0);
}

#[test]
fn copper_graphic_bridge_blocks_release_even_when_warnings_are_allowed() {
    let (_home, mut session) = crate::design::parts::fixture();
    session
        .request("document.new", json!({"kind":"pcb","name":"Bridge"}))
        .unwrap();
    session.request("object.add_many",board(&json!([
        {"type":"track","id":"gnd","layer":"F.Cu","x":-4_000_000,"y":0,"x2":-2_000_000,"y2":0,"net":"GND"},
        {"type":"track","id":"a","layer":"F.Cu","x":2_000_000,"y":0,"x2":4_000_000,"y2":0,"net":"A"},
        {"type":"silk","id":"bridge","layer":"F.Cu","x":-3_000_000,"y":0,"x2":3_000_000,"y2":0,"net":"GND"}
    ]))).unwrap();
    let request = json!({"format":"release","manufacturing":{"profile":"jlcpcb"},"preview":true,"block_warnings":false});
    let r = session.request("board.export", request).unwrap();
    let manifest = &r["manifest"];
    assert_eq!(
        manifest["manufacturing"]["geometry"]["valid"], true,
        "{}",
        manifest["inspection"]
    );
    assert_eq!(r["ready"], false);
    let hits: Vec<_> = rows(&manifest["inspection"]["diagnostics"])
        .iter()
        .filter(|h| h["code"] == "JLC_COPPER_GRAPHIC")
        .collect();
    assert_eq!(hits.len(), 2, "{}", manifest["inspection"]);
    assert!(
        hits.iter()
            .all(|h| h["severity"] == "error" && h["reason"] == "COPPER_SHORT")
    );
}

#[test]
fn copper_text_and_graphics_use_plotted_face_and_real_bounds() {
    let mut data = board(&json!([
        {"type":"pad","id":"pad","x":0,"y":0,"w":1_500_000,"h":1_500_000,"net":"GND","layer":"F.Cu"},
        {"type":"text","id":"mark","text":"X","size":1_000_000,"x":0,"y":0,"layer":"Bottom Layer"}
    ]));
    assert!(codes(&inspect(&data, &json!({})).unwrap()).is_empty());
    data["objects"][2]["layer"] = json!("Top Layer");
    assert!(codes(&inspect(&data, &json!({})).unwrap()).contains(&"JLC_COPPER_GRAPHIC"));
    data["objects"][2]["x"] = json!(14_000_000);
    assert!(codes(&inspect(&data, &json!({})).unwrap()).contains(&"JLC_EDGE"));
    data["objects"][2]["hidden"] = json!(true);
    assert!(codes(&inspect(&data, &json!({})).unwrap()).is_empty());
    data["objects"][2] = json!({"type":"silk","id":"stroke","x":850_000,"y":-1_000_000,"x2":850_000,"y2":1_000_000,"layer":"F.Cu","width":70_000});
    let r = inspect(&data, &json!({})).unwrap();
    assert!(codes(&r).contains(&"JLC_TRACE"));
    assert!(
        rows(&r["diagnostics"])
            .iter()
            .any(|d| d["reason"] == "COPPER_CLEARANCE")
    );
    data["objects"][2]["mid_x"] = json!(0);
    let r = inspect(&data, &json!({})).unwrap();
    assert!(
        rows(&r["diagnostics"])
            .iter()
            .any(|d| d["code"] == "JLC_COPPER_GRAPHIC" && d["severity"] == "error")
    );
}

fn source_grid_board(decimals: Option<u32>) -> Value {
    use crate::library::{new_bundle, set_bundle_resource};
    use sha2::{Digest, Sha256};
    let mut model = new_bundle("socket", "Demo");
    let mut raw = json!({"id":"S","number":"S","shape":"oval","mount":"thru_hole",
        "xy_mm":[0.,0.],"size_mm":[0.799_998_4,1.799_996_4],
        "drill_mm":0.500_024_4,"drill_x_mm":0.500_024_4,"drill_y_mm":1.499_997});
    if let Some(n) = decimals {
        raw["dimension_decimals"] = json!(n);
    }
    let land = json!({"footprint_id":"Demo","pads":[raw]});
    set_bundle_resource(
        &mut model,
        "land",
        "resources/footprint.json",
        &land.to_string(),
        json!({"source":{"provenance":"EasyEDA Standard JSON"}}),
    )
    .unwrap();
    let initial = json!({"kind":"imported","format":"easyeda",
        "inputs":{"land":{"source_sha256":"a".repeat(64),"provenance":"EasyEDA Standard JSON"}}});
    model["manifest"]["part"]["origin"] = json!({"kind":"native","previous":initial});
    model["manifest"]["integrated_source"] = json!({"source_sha256":"b".repeat(64)});
    let key = format!("{:x}", Sha256::digest(model.to_string()));
    let mut data = board(&json!([
        {"type":"footprint","id":"fp","name":"X","x":0,"y":0,"rotation":270,
         "library":"Demo","model_key":key,"layer":"Top Layer"},
        {"type":"pad","id":"p","parent":"fp","name":"X-S","number":"S","land_id":"S","x":0,"y":0,
         "w":799_998,"h":1_799_996,"shape":"oval","mount":"thru_hole","layer":"Top Layer",
         "rotation":270,"plated":true,"drill":500_024,"drill_x":500_024,"drill_y":1_499_997}
    ]));
    data["models"][key] = model;
    data["layers"] = json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    data
}

fn ring(data: &Value) -> Value {
    let report = inspect(data, &json!({})).unwrap();
    rows(&report["diagnostics"])
        .iter()
        .find(|d| d["code"] == "JLC_RING")
        .unwrap()
        .clone()
}

#[test]
fn source_rounding_preserves_measurements_and_never_lowers_the_profile() {
    for precision in [None, Some(4)] {
        let data = source_grid_board(precision);
        let original = data.clone();
        let item = ring(&data);
        assert_eq!(data, original);
        assert_eq!(item["severity"], "warning", "{item}");
        assert_eq!(item["actual_nm"], 149_987);
        assert_eq!(item["required_nm"], 150_000);
        assert_eq!(item["reason"], "source_quantization");
        assert_eq!(item["quantization"]["inferred"], precision.is_none());
        assert_eq!(item["quantization"]["shortfall_nm"], 13);
        assert_eq!(item["quantization"]["upper_bound_pm"], 150_006_050);
    }
}

#[test]
fn precision_cannot_mask_a_real_deficit_a_stale_model_or_an_edited_pad() {
    assert_eq!(ring(&source_grid_board(Some(5)))["severity"], "error");
    let mut data = source_grid_board(None);
    data["layers"] = json!(["F.Cu", "B.Cu"]);
    assert_eq!(ring(&data)["severity"], "error");
    let mut data = source_grid_board(None);
    data["objects"][2]["w"] = json!(799_997);
    data["objects"][2]["dimension_decimals"] = json!(4);
    assert_eq!(ring(&data)["severity"], "error");
    let mut data = source_grid_board(None);
    let key = data["objects"][1]["model_key"].as_str().unwrap().to_owned();
    data["models"][&key]["manifest"]["revision"] = json!("changed");
    assert_eq!(ring(&data)["severity"], "error");
    data["models"] = json!({});
    assert_eq!(ring(&data)["severity"], "error");
}

#[test]
fn project_gap_is_opt_in_and_checks_tool_not_annulus() {
    for invalid in [
        json!(0),
        json!(-1),
        json!(1_000_001),
        json!(0.1),
        json!(null),
        json!("50000"),
    ] {
        assert!(validate(&json!({"via_mask_gap_nm":invalid})).is_err());
    }
    let mut data = board(&json!([
        {"type":"footprint","id":"f","name":"C8"},
        {"type":"pad","id":"p","parent":"f","number":"1","x":0,"y":0,"w":1_000_000,"h":2_000_000,
          "rotation":90,"net":"GND","solder_mask_margin":50_000},
        {"type":"via","id":"v","x":1_300_000,"y":0,"drill":300_000,"diameter":700_000,"net":"GND","tented":true}
    ]));
    data["rules"]["solder_mask_margin"] = json!(125_000);
    let base = inspect(&data, &json!({})).unwrap();
    assert!(base.get("via_mask").is_none() && base["settings"].get("via_mask_gap_nm").is_none());
    let limit = json!({"via_mask_gap_nm":100_000});
    let exact = inspect(&data, &limit).unwrap();
    assert_eq!(exact["via_mask"]["below_limit"], 0);
    data["objects"][3]["x"] = json!(1_299_999);
    let snapshot = data.clone();
    let r = inspect(&data, &limit).unwrap();
    assert_eq!(snapshot, data);
    assert_eq!(
        r["via_mask"],
        json!({"required_nm":100_000,"smd_openings":1,"surface_vias":1,"below_limit":1})
    );
    let d = rows(&r["diagnostics"])
        .iter()
        .find(|d| d["code"] == "VIA_MASK_CLEARANCE")
        .unwrap();
    assert_eq!(d["severity"], "warning");
    assert_eq!(d["actual_nm"], 99_999);
    assert_eq!(d["required_nm"], 100_000);
    assert_eq!(d["pad_label"], "C8.1");
    assert_eq!(d["mask_layer"], "F.Mask");
    assert_eq!(d["object_ids"], json!(["v", "p"]));
    assert_eq!(d["locations_nm"], json!([[1_299_999, 0], [0, 0]]));
    assert_eq!(r["via_in_pad"], json!([]));
    data["objects"][2]
        .as_object_mut()
        .unwrap()
        .remove("solder_mask_margin");
    assert_eq!(
        inspect(&data, &limit).unwrap()["diagnostics"][0]["actual_nm"],
        24_999
    );
    data["objects"][2]["mask"] = json!(false);
    assert_eq!(
        inspect(&data, &limit).unwrap()["via_mask"]["smd_openings"],
        0
    );
}

#[test]
fn rectangular_mask_expands_both_axes_at_the_corner() {
    let data = board(&json!([
        {"type":"pad","id":"p","x":0,"y":0,"w":799_998,"h":899_998,"rotation":90,
         "shape":"rect","solder_mask_margin":50_800},
        {"type":"via","id":"v","x":690_000,"y":499_976,"diameter":500_000,"drill":300_000}
    ]));
    // The rotated Gerber aperture ends at (500799, 450799) nm. Subtracting
    // the expansion radially from the copper distance misses this violation.
    let r = inspect(&data, &json!({"via_mask_gap_nm":50_000})).unwrap();
    let d = rows(&r["diagnostics"])
        .iter()
        .find(|d| d["code"] == "VIA_MASK_CLEARANCE")
        .unwrap();
    assert_eq!(d["actual_nm"], 45_487);
    assert_eq!(r["via_in_pad"], json!([]));
}

#[test]
fn mask_gap_uses_expanded_gerber_corner_and_rotated_tool_path() {
    let mut data = board(&json!([
        {"type":"pad","id":"p","x":0,"y":0,"w":1_000_000,"h":1_000_000,"shape":"roundrect",
        "roundrect_rratio":250_000,"solder_mask_margin":50_000},
        {"type":"via","id":"v","x":580_000,"y":690_000,"diameter":500_000,"drill":300_000}
    ]));
    // Expanded radius 300 um around the original corner center (250,250).
    // Diagonal is 550 um. The hole radius is 150 um.
    let r = inspect(&data, &json!({"via_mask_gap_nm":100_001})).unwrap();
    assert_eq!(r["via_mask"]["below_limit"], 1);
    let gap = |r: &Value| {
        rows(&r["diagnostics"])
            .iter()
            .find(|d| d["code"] == "VIA_MASK_CLEARANCE")
            .unwrap()["actual_nm"]
            .as_i64()
            .unwrap()
    };
    assert_eq!(gap(&r), 100_000);
    assert_eq!(
        inspect(&data, &json!({"via_mask_gap_nm":100_000})).unwrap()["via_mask"]["below_limit"],
        0
    );
    data["objects"][1]["shape"] = json!("circle");
    data["objects"][2] = json!({"type":"via","id":"v","x":0,"y":825_000,"drill":300_000,
        "drill_x":500_000,"rotation":90,"diameter":700_000});
    assert_eq!(
        gap(&inspect(&data, &json!({"via_mask_gap_nm":50_000})).unwrap()),
        25_000
    );
    data["objects"][2]["y"] = json!(600_000);
    let r = inspect(&data, &json!({"via_mask_gap_nm":50_000})).unwrap();
    assert_eq!(gap(&r), 0);
    assert!(codes(&r).contains(&"JLC_VIA_IN_PAD"));
}

#[test]
fn via_mask_respects_faces_skips_buried_holes_and_measures_all_pairs() {
    let mut data = board(&json!([
       {"type":"pad","id":"top","x":0,"y":0,"w":500_000,"h":500_000,"layer":"F.Cu"},
       {"type":"pad","id":"bottom","x":0,"y":0,"w":500_000,"h":500_000,"layer":"B.Cu"},
       {"type":"via","id":"blind","x":450_000,"y":0,"layer":"B.Cu","end_layer":"In2.Cu"},
       {"type":"via","id":"buried","x":-450_000,"y":0,"layer":"In1.Cu","end_layer":"In2.Cu"}
    ]));
    data["layers"] = json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    let r = inspect(&data, &json!({"via_mask_gap_nm":51_000})).unwrap();
    assert_eq!(r["via_mask"]["below_limit"], 1);
    assert_eq!(r["via_mask"]["surface_vias"], 1);
    let issue = rows(&r["diagnostics"])
        .iter()
        .find(|d| d["code"] == "VIA_MASK_CLEARANCE")
        .unwrap();
    assert_eq!(issue["related_id"], "bottom");
    assert_eq!(issue["mask_layer"], "B.Mask");
    let mut data = board(&json!([]));
    for i in 0..70 {
        let x = i * 2_000_000;
        data["objects"].as_array_mut().unwrap().extend([
            json!({"type":"pad","id":format!("pad{i}"),"x":x,"y":0,"shape":"oval","w":800_000,"h":400_000}),
            json!({"type":"via","id":format!("via{i}"),"x":x+600_000,"y":0})
        ]);
    }
    let mut diagnostics = vec![];
    let result =
        via_mask::inspect(&data, &stackup::names(&data), 60_000, &mut diagnostics).unwrap();
    assert_eq!(result["below_limit"], 70);
    assert!(diagnostics.iter().all(|d| d["actual_nm"] == 50_000));
}
