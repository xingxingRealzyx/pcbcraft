use super::{Value, json, solve};

fn zone(layer: &str, net: &str, start: i64, stop: i64) -> Value {
    let (a, b) = (start * 1_000_000, stop * 1_000_000);
    json!({"type":"zone","layer":layer,"net":net,"filled":true,
        "filled_polygons":[[[a,-3_000_000],[b,-3_000_000],[b,3_000_000]],
                          [[a,-3_000_000],[a,3_000_000],[b,3_000_000]]]})
}

fn sample() -> (Value, Value) {
    let (mut data, mut params) = super::tests::differential();
    data["board_thickness_nm"] = json!(1_600_000);
    data["layers"] = json!([
        {"name":"F.Cu","role":"signal","z_nm":0},
        {"name":"In1.Cu","role":"power","z_nm":135_000},
        {"name":"In2.Cu","role":"ground","z_nm":1_465_000},
        {"name":"B.Cu","role":"signal","z_nm":1_600_000}]);
    data["objects"].as_array_mut().unwrap().extend([
        zone("In2.Cu", "GND", -1, 13),
        zone("In1.Cu", "RAIL", -1, 13),
    ]);
    params["branch_load_pf"] = json!(0.);
    (data, params)
}

#[test]
fn full_coverage_matches_independent_ideal_reference_but_never_overrides_the_nominal() {
    let (mut data, mut params) = sample();
    let nominal = solve(&data, &params).unwrap();
    let analysis = &nominal["reference_analysis"];
    assert_eq!(analysis["regions"].as_array().unwrap().len(), 2);
    assert_eq!(analysis["regions"][0]["coverage_pct"], 100.);
    let mut ideal = params.clone();
    ideal["ground_net"] = json!("RAIL");
    let control = solve(&data, &ideal).unwrap();
    let alt = &analysis["alternative"];
    for key in ["skew_ps", "delay_ps", "overshoot_pct", "passed"] {
        assert_eq!(alt[key], control[key], "{key}");
    }
    // A skew-limit crossing matters even if the overshoot verdict is unchanged.
    let a = nominal["skew_ps"].as_f64().unwrap();
    let b = alt["skew_ps"].as_f64().unwrap();
    assert!((a - b).abs() > 1e-5);
    params["max_skew_ps"] = json!(a.midpoint(b));
    let changed = solve(&data, &params).unwrap();
    assert_eq!(changed["reference_analysis"]["status"], "sensitive");
    data["objects"].as_array_mut().unwrap().pop();
    let baseline = solve(&data, &params).unwrap();
    assert_eq!(baseline["voltage_v"], changed["voltage_v"]);
    assert_eq!(baseline["passed"], changed["passed"]);
    assert!(baseline["reference_analysis"]["alternative"].is_null());
}

#[test]
fn union_of_coverage_intervals_splits_only_the_overlapping_section() {
    let (mut data, _) = sample();
    let p = json!({"signal_net":"P","from_pad":"P1","to_pad":"P2"});
    let objects = data["objects"].as_array_mut().unwrap();
    objects.pop();
    objects.extend([zone("In1.Cu", "RAIL", 1, 4), zone("In1.Cu", "RAIL", 2, 6)]);
    let report = solve(&data, &p).unwrap();
    let analysis = &report["reference_analysis"];
    let region = &analysis["regions"][0];
    assert_eq!(region["net"], "RAIL");
    assert_eq!(region["covered_mm"], 5.);
    assert_eq!(region["coverage_pct"], 50.);
    let mut all = p.clone();
    all["ground_net"] = json!("RAIL");
    let full = solve(&data, &all).unwrap();
    let expected = full["delay_ps"]
        .as_f64()
        .unwrap()
        .midpoint(report["delay_ps"].as_f64().unwrap());
    assert!((analysis["alternative"]["delay_ps"].as_f64().unwrap() - expected).abs() < 1e-9);
}

#[test]
fn projection_on_reversed_branch_preserves_tree_orientation_and_open_load() {
    let (mut data, _) = sample();
    let p = json!({"signal_net":"P","from_pad":"P1","to_pad":"P2","branch_load_pf":0.});
    let objects = data["objects"].as_array_mut().unwrap();
    let mut zone = objects.pop().unwrap();
    zone["filled_polygons"] = json!([[
        [4_000_000, -125_000],
        [6_000_000, -125_000],
        [6_000_000, -625_000],
        [4_000_000, -625_000]
    ]]);
    objects.push(zone);
    let report = solve(&data, &p).unwrap();
    let analysis = &report["reference_analysis"];
    assert_eq!(analysis["regions"][0]["covered_mm"], 0.5);
    assert_eq!(analysis["regions"][0]["length_mm"], 11.);
    assert_eq!(analysis["alternative"]["delay_ps"], report["delay_ps"]);
    assert_ne!(analysis["alternative"]["peak_v"], report["peak_v"]);
    data["objects"][6]["y"] = json!(-1_000_000);
    data["objects"][6]["y2"] = json!(0);
    assert_eq!(solve(&data, &p).unwrap()["reference_analysis"], *analysis);
}

#[test]
fn ignores_unfilled_and_signal_copper_but_detects_an_actual_supply_net_and_ground_gap() {
    let (mut data, _) = sample();
    let p = json!({"signal_net":"P","from_pad":"P1","to_pad":"P2"});
    data["layers"][1]["role"] = json!("signal");
    assert!(solve(&data, &p).unwrap()["reference_analysis"]["alternative"].is_null());
    data["objects"][8]["net"] = json!("1V8");
    assert!(solve(&data, &p).unwrap()["reference_analysis"]["alternative"].is_object());
    data["objects"][8]["filled"] = json!(false);
    data["objects"][7] = zone("In2.Cu", "GND", -1, 9);
    let report = solve(&data, &p).unwrap();
    let analysis = &report["reference_analysis"];
    assert_eq!(analysis["status"], "uncertain");
    assert!(analysis["alternative"].is_null());
    assert!(analysis["reasons"].to_string().contains("未完全覆盖"));
}

#[test]
fn missing_ground_invalid_alternative_and_internal_layers_are_uncertain() {
    let (mut data, _) = sample();
    let p = json!({"signal_net":"P","from_pad":"P1","to_pad":"P2"});
    // Only the nearer reference puts width/height beyond the strip model.
    data["objects"][4]["width"] = json!(14_000_000);
    let report = solve(&data, &p).unwrap();
    let r = &report["reference_analysis"];
    assert_eq!(r["status"], "uncertain");
    assert_eq!(r["alternative_failed"], true);
    assert!(r["alternative"].is_null());
    assert!(r["reasons"].to_string().contains("未能求解"));
    data["objects"][4]["width"] = json!(150_000);
    data["objects"][7]["filled"] = json!(false);
    let report = solve(&data, &p).unwrap();
    assert!(
        report["reference_analysis"]["reasons"]
            .to_string()
            .contains("假定值")
    );
    for o in data["objects"].as_array_mut().unwrap().iter_mut().take(7) {
        o["layer"] = json!("In1.Cu");
    }
    let report = solve(&data, &p).unwrap();
    assert!(
        report["reference_analysis"]["reasons"]
            .to_string()
            .contains("内层")
    );
}
