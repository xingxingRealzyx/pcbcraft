#![cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m}: {e}"))
}

fn setup(objects: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":10_000_000,"board_thickness_nm":1_600_000}),
    );
    legacy::populate(&mut s, json!(objects));
    s
}
fn trace(id: &str, a: [i64; 2], b: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","x":a[0],"y":a[1],"x2":b[0],"y2":b[1],"net":"P","width":1_000_000,"layer":"Top Layer"})
}
fn pad(name: &str, x: i64, y: i64) -> Value {
    json!({"id":format!("p{name}"),"type":"pad","name":name,"net":"P","x":x,"y":y,"w":600_000,"h":600_000,"layer":"Top Layer","shape":"rect"})
}
fn request() -> Value {
    json!({"mode":"pi","backend":"cpu","net":"P","source":"source","loads":[{"pad":"load","current_a":1.0}],"copper_um":35.})
}
fn close(v: &Value, expected: f64) {
    assert!(
        (v.as_f64().unwrap() - expected).abs() <= 1e-8 * expected.abs().max(1.),
        "{v} != {expected}"
    );
}
fn part() -> Value {
    json!({"id":"ic","type":"footprint","name":"U1","x":-5_000_000,"y":0,"w":2_000_000,"h":3_000_000,"layer":"Top Layer"})
}

#[test]
fn rectangular_strip_matches_rho_l_over_a_and_ignores_overlap() {
    let mut s = setup(&[
        pad("source", -5_000_000, 0),
        pad("load", 5_000_000, 0),
        trace("a", [-5_000_000, 0], [5_000_000, 0]),
        trace("b", [3_000_000, 0], [-2_000_000, 0]),
    ]);
    let before = run(&mut s, "document.get", json!({}));
    let mut p = request();
    p["max_drop_mv"] = json!(4.0);
    let out = run(&mut s, "board.simulate", p);
    assert_eq!(out["passed"], false);
    let expected = 1.7241e-8 * 0.01 / (1e-3 * 35e-6);
    close(&out["pi"]["max_drop_mv"], expected * 1000.);
    close(&out["pi"]["copper_loss_w"], expected);
    assert_eq!(before, run(&mut s, "document.get", json!({})));
}

#[test]
fn taps_share_trunk_and_multiply_loaded_paths_are_not_independent() {
    let mut s = setup(&[
        pad("source", -5_000_000, 0),
        pad("load", 5_000_000, 0),
        pad("tap", 0, 3_000_000),
        trace("main", [-5_000_000, 0], [5_000_000, 0]),
        trace("tee", [0, 0], [0, 3_000_000]),
    ]);
    let mut p = request();
    p["loads"]
        .as_array_mut()
        .unwrap()
        .push(json!({"pad":"tap","current_a":2.}));
    let out = run(&mut s, "board.simulate", p);
    let sheet = 1.7241e-8 / 35e-6;
    close(
        &out["pi"]["loads"][0]["drop_mv"],
        (3. * 5. + 5.) * sheet * 1e3,
    );
    close(
        &out["pi"]["loads"][1]["drop_mv"],
        (3. * 5. + 6.) * sheet * 1e3,
    );
    close(
        &out["pi"]["copper_loss_w"],
        (9. * 5. + 5. + 4. * 3.) * sheet,
    );
}

#[test]
fn true_parallel_paths_obey_kirchhoff_and_include_via_barrels() {
    let mut bottom = trace("bottom", [-5_000_000, 0], [5_000_000, 0]);
    bottom["layer"] = json!("Bottom Layer");
    let via = |id: &str, x: i64| json!({"id":id,"type":"via","net":"P","x":x,"y":0,"layer":"Top Layer","end_layer":"Bottom Layer","drill":200_000,"diameter":500_000});
    let mut s = setup(&[
        pad("source", -5_000_000, 0),
        pad("load", 5_000_000, 0),
        bottom,
        trace("top", [-5_000_000, 0], [5_000_000, 0]),
        via("v1", -5_000_000),
        via("v2", 5_000_000),
    ]);
    let out = run(&mut s, "board.simulate", request());
    let track = 1.7241e-8 * 10. / 35e-6;
    let barrel = 1.7241e-8 * 1.6e-3 / (std::f64::consts::PI * 20e-6 * 220e-6);
    let eq = track * (track + 2. * barrel) / (2. * track + 2. * barrel);
    close(&out["pi"]["max_drop_mv"], eq * 1000.);
    close(
        &out["pi"]["via_loss_w"],
        2. * barrel * (eq / (track + 2. * barrel)).powi(2),
    );
    close(&out["pi"]["copper_loss_w"], eq);
}

#[test]
fn isolated_load_and_pour_do_not_report_zero_drop_passes() {
    let mut s = setup(&[pad("source", -5_000_000, 0), pad("load", 5_000_000, 0)]);
    let out = run(&mut s, "board.simulate", request());
    assert_eq!(out["pi"]["unconnected_pads"], json!(["load"]));
    assert_eq!(out["passed"], false);
    assert!(out["pi"]["max_drop_mv"].is_null());
    let mut invalid = request();
    invalid["loads"][0]["current_a"] = json!(-1.);
    assert!(s.request("board.simulate", invalid).is_err());
    run(&mut s, "board.pour", json!({"net":"P","layer":"Top Layer"}));
    let filled = run(&mut s, "board.simulate", request());
    assert_eq!(filled["pi"]["model"], "sheet_dc");
    assert_eq!(filled["pi"]["connected"], true);
    assert!(filled["pi"]["max_drop_mv"].as_f64().unwrap() > 0.);
    assert_eq!(filled["passed"], true);
}

#[test]
fn board_conserves_input_power_and_heat_stays_local() {
    let mut s = setup(&[part()]);
    let mut p = json!({"mode":"thermal","backend":"cpu","ambient_c":25.,"convection_w_m2k":10.,
        "max_temp_c":30.,"heat_sources":[{"reference":"U1","watts":0.04}]});
    let out = run(&mut s, "board.simulate", p.clone());
    let heat = &out["thermal"];
    assert_eq!(out["passed"], false);
    close(
        &heat["mean_temp_c"],
        25. + 0.04 / (2. * 10. * 0.020 * 0.010),
    );
    assert!(heat["max_temp_c"].as_f64().unwrap() > 35.);
    assert!(heat["hotspot_mm"][0].as_f64().unwrap() < -3.);
    assert!(heat["balance_error_w"].as_f64().unwrap() < 1e-8);
    assert_eq!(heat["temperatures_c"].as_array().unwrap().len(), 64 * 32);
    p["heat_sources"][0]["watts"] = json!(0.);
    let cold = run(&mut s, "board.simulate", p);
    close(&cold["thermal"]["max_temp_c"], 25.);
}

#[test]
fn total_heat_includes_spatially_distributed_copper_losses() {
    let mut s = setup(&[
        part(),
        pad("source", -5_000_000, 0),
        pad("load", 5_000_000, 0),
        trace("main", [-5_000_000, 0], [5_000_000, 0]),
    ]);
    let mut p = request();
    p["mode"] = json!("thermal");
    p["heat_sources"] = json!([{"reference":"U1","watts":0.05}]);
    let out = run(&mut s, "board.simulate", p.clone());
    let watts = 0.05 + 1.7241e-8 * 10. / 35e-6;
    close(&out["thermal"]["total_power_w"], watts);
    close(&out["thermal"]["mean_temp_c"], 25. + watts / 0.004);
    p["heat_sources"][0]["reference"] = json!("MISSING");
    assert!(s.request("board.simulate", p).is_err());
}
