#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn board(objects: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    call(
        &mut s,
        "document.new",
        json!({"kind":"pcb","layer_count":4}),
    );
    call(
        &mut s,
        "board.outline",
        json!({"w":12_000_000,"h":5_000_000}),
    );
    call(&mut s, "object.add_many", json!({"objects":objects}));
    s
}
fn pad(name: &str, x: i64, layer: &str) -> Value {
    json!({"id":name,"type":"pad","name":name,"net":"AUX","x":x,"y":0,
      "w":400_000,"h":400_000,"layer":layer,"shape":"rect"})
}
fn strip(id: &str, x: i64, x2: i64) -> Value {
    json!({"type":"track","id":id,"net":"AUX","layer":"F.Cu","x":x,"x2":x2,"y":0,"y2":0,"width":400_000})
}
fn zone(s: &mut DesignSession, layer: &str, x: i64, x2: i64, half: i64) {
    call(
        s,
        "board.pour",
        json!({"net":"AUX","layer":layer,
        "points":[[x,-half],[x2,-half],[x2,half],[x,half]],"thermal":{"pads":"solid"}}),
    );
}
fn case(mode: &str) -> Value {
    json!({"mode":mode,"backend":"cpu","net":"AUX","source":"VIN",
        "loads":[{"pad":"OUT","current_a":1.}],"copper_um":35.,"max_drop_mv":15.})
}
fn number(v: &Value) -> f64 {
    v.as_f64().unwrap_or_else(|| panic!("{v}"))
}

#[test]
fn sheet_unions_overlapping_copper_and_preserves_supply_budget() {
    let mut s = board(&[
        pad("VIN", -4_000_000, "F.Cu"),
        pad("OUT", 4_000_000, "F.Cu"),
        strip("trunk", -4_000_000, 4_000_000),
    ]);
    let mut request = case("pi");
    let line = call(&mut s, "board.simulate", request.clone());
    assert_eq!(line["pi"]["model"], "centerline_dc");
    request["pi_model"] = json!("sheet");
    let trace = call(&mut s, "board.simulate", request.clone());
    let original = number(&trace["pi"]["max_drop_mv"]);
    // 20 squares, minus the two finite contacts. This bound also detects
    // accidental shorts from collapsing the full width of a trace.
    let theoretical = 1.7241e-8 / 35e-6 * 20. * 1e3;
    assert!((original / theoretical - 1.).abs() < 0.08, "{original}");
    zone(&mut s, "F.Cu", -3_000_000, 3_000_000, 200_000);
    let identical = call(&mut s, "board.simulate", case("pi"));
    assert_eq!(identical["pi"]["model"], "sheet_dc");
    assert!((number(&identical["pi"]["max_drop_mv"]) - original).abs() < 1e-7);
    zone(&mut s, "F.Cu", -3_500_000, 3_500_000, 1_000_000);
    let before = call(&mut s, "document.get", json!({}));
    let poured = call(&mut s, "board.simulate", case("pi"));
    let pi = &poured["pi"];
    assert_eq!(pi["plane_count"], 2);
    assert_eq!(pi["pitch_mm"], trace["pi"]["pitch_mm"]);
    assert!(number(&pi["max_drop_mv"]) < original * 0.65);
    let hot = &pi["current_hotspot"];
    let density = number(&hot["current_a"]) / number(&hot["area_mm2"]);
    assert!((density - number(&pi["peak_current_density_a_mm2"])).abs() < 1e-6);
    assert!(density > 1. / (0.4 * 0.035) * 0.95);
    assert!(number(&pi["residual_a"]) < 1e-8);
    request["max_drop_mv"] = json!(0.01);
    request["sheet_cells"] = json!(240);
    let refined = call(&mut s, "board.simulate", request);
    assert_eq!(refined["passed"], false);
    assert_eq!(refined["pi"]["cols"], 240);
    assert!((number(&pi["max_drop_mv"]) / number(&refined["pi"]["max_drop_mv"]) - 1.).abs() < 0.1);
    let mut scan = case("rails");
    scan["rail_min_width_nm"] = json!(500_000);
    let rails = call(&mut s, "board.simulate", scan);
    assert_eq!(rails["rails"]["scenarios"][0]["model"], "sheet_dc");
    assert_eq!(rails["rails"]["suggestions"][0]["width_check"], "rule_only");
    assert_eq!(rails["passed"], false);
    let thermal = call(&mut s, "board.simulate", case("thermal"));
    assert!(
        (number(&thermal["thermal"]["copper_loss_w"]) - number(&pi["copper_loss_w"])).abs() < 1e-10
    );
    assert_eq!(before, call(&mut s, "document.get", json!({})));
}

#[test]
fn subpixel_gap_and_copper_on_another_layer_cannot_bridge_a_load() {
    let mut s = board(&[
        pad("VIN", -4_000_000, "F.Cu"),
        pad("OUT", 4_000_000, "F.Cu"),
    ]);
    zone(&mut s, "In1.Cu", -5_000_000, 5_000_000, 1_000_000);
    zone(&mut s, "F.Cu", -5_000_000, 40_000, 1_000_000);
    zone(&mut s, "F.Cu", 41_000, 5_000_000, 1_000_000);
    let mut p = case("pi");
    p["sheet_cells"] = json!(64);
    let result = call(&mut s, "board.simulate", p.clone());
    assert_eq!(result["passed"], false);
    assert_eq!(result["pi"]["status"], "disconnected");
    assert!(result["pi"]["max_drop_mv"].is_null());
    assert_eq!(result["pi"]["unconnected_pads"], json!(["OUT"]));
    for bad in [json!(0), json!(513), json!(160.5)] {
        p["sheet_cells"] = bad;
        assert!(s.request("board.simulate", p.clone()).is_err());
    }
}

#[test]
fn via_barrels_and_multi_load_sheet_power_are_conservative() {
    let mut s = board(&[
        pad("VIN", -4_000_000, "F.Cu"),
        pad("OUT", 4_000_000, "B.Cu"),
        pad("TAP", 0, "B.Cu"),
        strip("head", -4_000_000, -2_000_000),
        json!({"id":"link","type":"via","x":-2_000_000,"y":0,"net":"AUX","layer":"F.Cu","end_layer":"B.Cu",
            "drill":300_000,"diameter":600_000}),
    ]);
    zone(&mut s, "B.Cu", -3_000_000, 5_000_000, 800_000);
    let mut p = case("pi");
    p["loads"] = json!([{"pad":"OUT","current_a":0.35},{"pad":"TAP","current_a":0.65}]);
    let solution = call(&mut s, "board.simulate", p.clone());
    let pi = &solution["pi"];
    assert_eq!(pi["via_count"], 1);
    let via = 1.7241e-8 * 1.6e-3 / (std::f64::consts::PI * 20e-6 * 320e-6);
    assert!((number(&pi["via_loss_w"]) - via).abs() < 1e-8);
    let expected = pi["loads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| number(&v["current_a"]) * number(&v["drop_mv"]) * 1e-3)
        .sum::<f64>();
    assert!((number(&pi["copper_loss_w"]) - expected).abs() < 1e-10);
    p["copper_temp_c"] = json!(70.);
    let hot = call(&mut s, "board.simulate", p);
    assert!(
        (number(&hot["pi"]["max_drop_mv"]) / number(&pi["max_drop_mv"]) - (1. + 50. * 0.00393))
            .abs()
            < 1e-7
    );
}

#[test]
fn only_an_actual_annulus_can_tap_a_sheet_and_via_in_pad_is_supported() {
    let mut input = pad("VIN", -4_000_000, "F.Cu");
    input["drill"] = json!(200_000);
    input["plated"] = json!(true);
    input["layers"] = json!(["F.Cu", "B.Cu"]);
    let mut open = board(&[input, pad("OUT", 4_000_000, "In1.Cu")]);
    zone(&mut open, "In1.Cu", -5_000_000, 5_000_000, 700_000);
    let disconnected = call(&mut open, "board.simulate", case("pi"));
    assert_eq!(disconnected["pi"]["status"], "disconnected");

    let mut exposed = pad("VIN", -4_000_000, "F.Cu");
    exposed["w"] = json!(1_600_000);
    exposed["h"] = json!(1_600_000);
    let mut closed = board(&[
        exposed,
        pad("OUT", 4_000_000, "In1.Cu"),
        json!({"id":"in_pad","type":"via","x":-3_700_000,"y":0,"net":"AUX",
            "layer":"F.Cu","end_layer":"B.Cu","drill":200_000,"diameter":500_000}),
    ]);
    zone(&mut closed, "In1.Cu", -5_000_000, 5_000_000, 700_000);
    let report = call(&mut closed, "board.simulate", case("pi"));
    assert_eq!(report["passed"], true);
    assert!(number(&report["pi"]["via_loss_w"]) > 0.);
}
