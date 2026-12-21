use super::{Value, build, check, json, validate};

fn design() -> Value {
    json!({
        "name":"edge test","net":"RF","ground_net":"REF",
        "board_mm":[20,10],"ground_inset_mm":0.1, "keepout_mm":[0,2,6,8],
        "reference_layer":"B.Cu","port_mm":[8,5],"port_width_mm":0.2,
        "layers":[
            {"name":"F.Cu","depth_mm":0,"er":4.1,"copper_um":35},
            {"name":"B.Cu","depth_mm":1.6,"er":4.1,"copper_um":35}],
        "mesh":"standard","start_mhz":2000,"stop_mhz":3000,"target_mhz":2450,
        "points":101,"loss_tangent":0.02,"reference_ohm":50,"max_s11_db":-10,
        "candidates":[{"name":"arm","tracks":[{"width_mm":0.2,"points_mm":[[8,5],[2,5]]}]}]
    })
}

fn track(layer: &str, net: &str, start: [i64; 2], end: [i64; 2]) -> Value {
    json!({"type":"track","layer":layer,"net":net,"width":200_000,
        "x":start[0],"y":start[1],"x2":end[0],"y2":end[1]})
}

// Translate the whole board by (+1,-1) mm. The port lies in a track,
// and a vertex introduced during routing divides the original centerline.
fn board() -> Value {
    json!({"data":{
        "board_thickness_nm":1_600_000,
        "layers":[{"name":"F.Cu","z_nm":0,"er":4.1,"copper_nm":35_000},
                  {"name":"B.Cu","z_nm":1_600_000,"er":4.1,"copper_nm":35_000}],
        "objects":[
            {"type":"outline","points":[[1_000_000,-1_000_000],[21_000_000,-1_000_000],[21_000_000,9_000_000],[1_000_000,9_000_000]]},
            track("Top Layer","RF",[3_000_000,4_000_000],[5_000_000,4_000_000]),
            track("F.Cu","RF",[9_500_000,4_000_000],[5_000_000,4_000_000]),
            {"type":"zone","layer":"B.Cu","net":"REF","filled":true,
                "filled_polygons":[[[1_100_000,-900_000],[20_900_000,-900_000],[20_900_000,8_900_000],[1_100_000,8_900_000],
                                    [1_100_000,7_000_000],[7_000_000,7_000_000],[7_000_000,1_000_000],[1_100_000,1_000_000]]]},
            {"type":"keepout","layer":"F.Cu","x":4_000_000,"y":4_000_000,"w":6_000_000,"h":6_000_000},
            {"type":"text","layer":"F.SilkS","x":4_000_000,"y":4_000_000}
        ]
    }})
}

fn matches(b: &Value) -> bool {
    let d = design();
    check(b, &d, &d["candidates"][0]).is_ok()
}

#[test]
fn horizontal_feed_rotates_every_layer_and_short() {
    let mut d = design();
    d["candidates"][0]["short_mm"] = json!([7, 5, 0.2]);
    validate(&d).unwrap();
    let m = build(&d, &d["candidates"][0]).unwrap();
    assert_eq!(m["substrate"]["width_mm"], 10.);
    assert_eq!(m["substrate"]["height_mm"], 20.);
    assert_eq!(m["port_mm"], json!([5., 8.]));
    assert_eq!(m["shorts_mm"], json!([[5., 7., 0.2]]));
    assert_eq!(
        m["layers"][1]["polygons"][0]["outer"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    let mut b = board();
    assert!(check(&b, &d, &d["candidates"][0]).is_err());
    b["data"]["objects"].as_array_mut().unwrap().push(json!({
        "type":"via","x":8_000_000,"y":4_000_000,"diameter":400_000,"drill":200_000,"net":"REF"
    }));
    check(&b, &d, &d["candidates"][0]).unwrap();
}

#[test]
fn resegmented_centerlines_and_unrelated_routes_match() {
    let mut b = board();
    assert!(matches(&b));
    for y in [500_000, 3_000_000, 8_000_000] {
        b["data"]["objects"].as_array_mut().unwrap().push(track(
            "F.Cu",
            "unrelated",
            [12_000_000, y],
            [14_000_000, y + 100_000],
        ));
        assert!(matches(&b));
    }
    for (key, value) in [
        ("width", json!(210_000)),
        ("y", json!(4_000_001)),
        ("layer", json!("B.Cu")),
    ] {
        let mut drift = b.clone();
        drift["data"]["objects"][1][key] = value;
        assert!(!matches(&drift));
    }
    b["data"]["objects"].as_array_mut().unwrap().push(track(
        "F.Cu",
        "RF",
        [3_000_000, 4_000_000],
        [3_000_000, 5_000_000],
    ));
    assert!(!matches(&b));
}

#[test]
fn all_layer_intrusions_include_width_pad_edges_and_pour() {
    for item in [
        track(
            "B.Cu",
            "other",
            [6_000_000, 7_050_000],
            [7_000_000, 7_050_000],
        ),
        json!({"type":"pad","layer":"B.Cu","x":7_050_000,"y":5_000_000,"w":200_000,"h":200_000}),
        json!({"type":"via","x":5_000_000,"y":2_000_000,"diameter":400_000,"drill":200_000}),
        json!({"type":"zone","layer":"F.Cu","net":"GND","filled":true,"filled_polygons":[
            [[2_000_000,2_000_000],[3_000_000,2_500_000],[2_000_000,2_500_000]]]}),
    ] {
        let mut b = board();
        b["data"]["objects"].as_array_mut().unwrap().push(item);
        assert!(!matches(&b));
    }
}

#[test]
fn real_reference_fill_must_reach_feed_without_entering_keepout() {
    for x in [6_990_000, 7_200_000] {
        let mut b = board();
        let fill = &mut b["data"]["objects"][3]["filled_polygons"][0];
        fill[5][0] = json!(x);
        fill[6][0] = json!(x);
        assert!(!matches(&b));
    }
    for key in ["er", "z_nm", "copper_nm"] {
        let mut b = board();
        b["data"]["layers"][1][key] = json!(1);
        assert!(!matches(&b));
    }
    let mut b = board();
    b["data"]["objects"][3]["net"] = json!("OTHER");
    assert!(!matches(&b));
}

#[test]
fn reject_incomplete_or_disconnected_designs() {
    let d = design();
    let b = board();
    assert!(check(&Value::Null, &d, &d["candidates"][0]).is_err());
    for field in [
        "candidates",
        "layers",
        "board_mm",
        "reference_layer",
        "port_mm",
    ] {
        let mut invalid = d.clone();
        invalid.as_object_mut().unwrap().remove(field);
        assert!(validate(&invalid).is_err());
        assert!(check(&b, &invalid, &d["candidates"][0]).is_err());
    }
    for tracks in [
        json!([]),
        json!([{"width_mm":0.2,"points_mm":[]}]),
        json!([{"width_mm":0.2,"points_mm":[[8,5],[2,5]]},{"width_mm":0.2,"points_mm":[[3,7],[4,7]]}]),
    ] {
        let mut invalid = d.clone();
        invalid["candidates"][0]["tracks"] = tracks;
        assert!(validate(&invalid).is_err());
    }
    let mut duplicate = d.clone();
    duplicate["candidates"]
        .as_array_mut()
        .unwrap()
        .push(d["candidates"][0].clone());
    assert!(validate(&duplicate).is_err());
    let mut unknown = d;
    unknown["candidates"][0]["unexpected"] = json!(true);
    assert!(validate(&unknown).is_err());
}

#[test]
fn frozen_keepout_metadata_uses_the_actual_board_origin() {
    let mut b = board();
    b["data"]["objects"][2]["antenna_keepout_nm"] =
        json!([1_000_000, 1_000_000, 7_000_000, 7_000_000]);
    assert!(matches(&b));
    b["data"]["objects"][2]["antenna_keepout_nm"][1] = json!(1_100_000);
    assert!(!matches(&b));
}

#[test]
fn intervening_copper_changes_the_feed_reference() {
    let mut b = board();
    let mut d = design();
    for (name, depth) in [("In1.Cu", 0.2), ("In2.Cu", 1.4)] {
        let layers = d["layers"].as_array_mut().unwrap();
        layers.insert(
            layers.len() - 1,
            json!({"name":name,"depth_mm":depth,"er":4.1,"copper_um":35}),
        );
        let raw = b["data"]["layers"].as_array_mut().unwrap();
        raw.insert(
            raw.len() - 1,
            json!({"name":name,"z_nm":super::nm(depth),"er":4.1,"copper_nm":35_000}),
        );
    }
    check(&b, &d, &d["candidates"][0]).unwrap();
    b["data"]["objects"].as_array_mut().unwrap().push(track(
        "In1.Cu",
        "signal",
        [8_000_000, 3_000_000],
        [8_000_000, 5_000_000],
    ));
    assert!(check(&b, &d, &d["candidates"][0]).is_err());
}

#[test]
fn confirmed_design_needs_matching_geometry_but_no_physical_measurement_before_prototyping() {
    use super::super::summarize;
    // The selection stage consumes assessments independently recomputed from
    // field reports. This fixture covers handoff and layout invalidation only.
    let d = design();
    let mut alternative = design();
    alternative["candidates"][0]["name"] = json!("second");
    alternative["candidates"][0]["tracks"][0]["points_mm"][1][0] = json!(2.5);
    let cases = json!({"cases":[
        {"config":d,"recorded":true,"assessment":{"screening_only":true,"design_passed":true}},
        {"config":alternative,"recorded":true,"assessment":{"screening_only":true,"design_passed":true}}
    ]});
    let start = summarize(cases.clone(), None);
    assert_eq!(start["status"], "READY_FOR_LAYOUT");
    assert_eq!(start["layout"].as_array().unwrap().len(), 1);
    assert_eq!(start["layout"][0]["candidates"][0]["name"], "arm");
    let end = summarize(cases.clone(), Some(&board()));
    assert_eq!(end["status"], "PASS");
    assert_eq!(end["physical_validation"], "UNMEASURED");
    assert_eq!(end["conditions_passed"], true);
    let mut changed = board();
    changed["data"]["objects"]
        .as_array_mut()
        .unwrap()
        .push(track(
            "B.Cu",
            "AUX",
            [4_000_000, 3_000_000],
            [4_000_000, 6_000_000],
        ));
    let stale = summarize(cases.clone(), Some(&changed));
    assert_eq!(stale["status"], "CONDITIONS_CHANGED");
    assert_eq!(stale["conditions_passed"], false);
    let mut failed = cases;
    failed["cases"][0]["assessment"]["design_passed"] = json!(false);
    let next = summarize(failed.clone(), Some(&board()));
    assert_eq!(next["status"], "CONDITIONS_CHANGED");
    assert_eq!(next["layout"][0]["candidates"][0]["name"], "second");
    failed["cases"][1]["assessment"]["design_passed"] = json!(false);
    assert_eq!(summarize(failed, None)["status"], "NO_ELIGIBLE_DESIGN");
}
