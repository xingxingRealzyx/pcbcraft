#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

const RHO: f64 = 1.7241e-8;
const X0: i64 = -4_125_000;
const X1: i64 = 3_875_000;
const Y: i64 = 125_000;
const MID: i64 = -125_000;

fn pad(id: &str, x: i64, layer: &str) -> Value {
    json!({"type":"pad","id":id,"name":id,"net":"SIG","x":x,"y":Y,"w":250_000,"h":250_000,"shape":"rect","layer":layer})
}
fn strip(id: &str, x: i64, x2: i64, layer: &str) -> Value {
    json!({"type":"track","id":id,"net":"SIG","x":x,"y":Y,"x2":x2,"y2":Y,"width":250_000,"layer":layer})
}
fn via(a: &str, b: &str) -> Value {
    json!({"type":"via","id":"v","net":"SIG","x":MID,"y":Y,"layers":[a,b],"diameter":500_000,"drill":200_000})
}
fn board(layers: Value, objects: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    let mut new = json!({"kind":"pcb"});
    let key = if layers.is_number() {
        "layer_count"
    } else {
        "layers"
    };
    new[key] = layers;
    s.request("document.new", new).unwrap();
    s.request("board.outline", json!({"w":16_000_000,"h":16_000_000}))
        .unwrap();
    s.request("object.add_many", json!({"objects":objects}))
        .unwrap();
    s
}
fn params(mode: &str) -> Value {
    json!({"mode":mode,"backend":"cpu","net":"SIG","source":"src","loads":[{"pad":"dst","current_a":1.}],
    "signal_net":"SIG","from_pad":"src","to_pad":"dst","ground_net":"SIG","ground_source":"src","ground_loads":[{"pad":"dst","current_a":1.}],"probe_samples":9})
}
fn sim(s: &mut DesignSession, mode: &str) -> Value {
    s.request("board.simulate", params(mode))
        .unwrap_or_else(|err| panic!("{mode}: {err}"))
}
fn close(value: &Value, want: f64) {
    assert!(
        (value.as_f64().unwrap() - want).abs() < 1e-6,
        "{value} vs {want}"
    );
}
fn flat(face: &str) -> Vec<Value> {
    vec![
        pad("src", X0, face),
        pad("dst", X1, face),
        strip("wire", X0, X1, face),
    ]
}
fn split(start: &str, end: &str, barrel: Value) -> Vec<Value> {
    vec![
        pad("src", X0, start),
        pad("dst", X1, end),
        strip("one", X0, MID, start),
        strip("two", MID, X1, end),
        barrel,
    ]
}
#[test]
fn first_last_and_internal_sheets_have_distinct_masks() {
    for (count, name) in [
        (2, "F.Cu"),
        (2, "B.Cu"),
        (4, "In2.Cu"),
        (64, "In62.Cu"),
        (64, "B.Cu"),
    ] {
        let mut s = board(json!(count), &flat(name));
        let initial = s.request("document.get", json!({})).unwrap();
        let result = sim(&mut s, "all");
        assert_eq!(result["layer_count"], count);
        assert_eq!(result["pi"]["segments"][0]["layer"], name);
        close(&result["pi"]["max_drop_mv"], 32. * RHO / 35e-6 * 1e3);
        let stack = &result["si"]["stackup"];
        assert_eq!(stack["layer"], name);
        assert_eq!(stack["reference_assumed"], true);
        if count == 64 {
            assert_eq!(result["layer_z_nm"][63], 4_800_000);
            close(
                &result["emc"]["segments_mm"][0][2],
                -stack["z_nm"].as_f64().unwrap() / 1e6,
            );
            close(
                &result["emc"]["loop_area_mm2"],
                8. * stack["dielectric_mm"].as_f64().unwrap(),
            );
        }
        let occupied: Vec<_> = result["thermal"]["layer_coverage"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["copper_area_mm2"].as_f64().unwrap() > 0.)
            .collect();
        assert_eq!(occupied.len(), 1);
        assert_eq!(occupied[0]["layer"], name);
        let ground = sim(&mut s, "ground");
        let g = &ground["ground"];
        close(&g["max_drop_mv"], 32. * RHO / 35e-6 * 1e3);
        assert_eq!(g["layer_grids"][0]["layer"], name);
        assert_eq!(g["layer_grids"].as_array().unwrap().len(), 1);
        assert_eq!(g["unreached_layers"].as_array().unwrap().len(), count - 1);
        assert_eq!(s.request("document.get", json!({})).unwrap(), initial);
    }
}
#[test]
fn mixed_copper_and_nonuniform_depth_set_resistance_and_delay_inputs() {
    let layers = json!([{"name":"F.Cu","z_nm":0},{"name":"In1.Cu","z_nm":120_000,"role":"ground"},
        {"name":"In2.Cu","z_nm":530_000,"copper_nm":70_000,"er":3.8},{"name":"B.Cu","z_nm":1_600_000}]);
    let mut s = board(layers.clone(), &flat("In2.Cu"));
    let result = sim(&mut s, "all");
    for r in [&result["pi"], &sim(&mut s, "ground")["ground"]] {
        close(&r["max_drop_mv"], 32. * RHO / 70e-6 * 1e3);
    }
    let stack = &result["si"]["stackup"];
    close(&stack["dielectric_mm"], 0.41);
    close(&stack["er"], 3.8);
    close(&stack["copper_um"], 70.);
    assert_eq!(stack["reference_layer"], "In1.Cu");
    close(&result["emc"]["loop_area_mm2"], 8. * 0.41);
    let mut crossed = board(layers, &split("In1.Cu", "In2.Cu", via("In2.Cu", "In1.Cu")));
    let r = sim(&mut crossed, "pi");
    let barrel = RHO * 0.41e-3 / (std::f64::consts::PI * 20e-6 * 220e-6);
    close(&r["pi"]["via_loss_w"], barrel);
    close(
        &r["pi"]["max_drop_mv"],
        (16. * RHO / 35e-6 + 16. * RHO / 70e-6 + barrel) * 1e3,
    );
    let r = sim(&mut crossed, "si");
    close(&r["si"]["positive"]["length_mm"], 8.41);
    assert_eq!(r["si"]["positive"]["via_count"], 1);
    assert_eq!(
        r["si"]["stackup"]["sections_by_layer"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}
#[test]
fn through_barrel_taps_intermediate_layer_without_shorting_disjoint_pairs() {
    let mut s = board(
        json!(64),
        &split("Top Layer", "In62.Cu", via("F.Cu", "B.Cu")),
    );
    let result = sim(&mut s, "pi");
    let distance = result["layer_z_nm"][62].as_f64().unwrap() * 1e-6;
    let barrel = RHO * distance * 1e-3 / (std::f64::consts::PI * 20e-6 * 220e-6);
    close(&result["pi"]["via_loss_w"], barrel);
    let result = sim(&mut s, "si");
    assert_eq!(result["si"]["positive"]["via_count"], 1);
    close(&result["si"]["positive"]["length_mm"], 8. + distance);
    let result = sim(&mut s, "ground");
    assert_eq!(result["ground"]["via_count"], 1);
    assert_eq!(
        result["ground"]["layer_grids"].as_array().unwrap().len(),
        64
    );
    for barrel in [via("F.Cu", "In61.Cu"), via("In1.Cu", "In62.Cu")] {
        let mut s = board(json!(64), &split("F.Cu", "In62.Cu", barrel));
        assert_eq!(sim(&mut s, "pi")["pi"]["connected"], false);
        for mode in ["ground", "si", "emc"] {
            assert!(s.request("board.simulate", params(mode)).is_err());
        }
    }
}
#[test]
fn multilayer_thermal_rejects_infeasible_default_copper() {
    let mut s = board(json!(64), &flat("In62.Cu"));
    let mut p = params("thermal");
    p["copper_um"] = json!(100.);
    assert!(s.request("board.simulate", p).unwrap_err().contains("铜厚"));
}
#[test]
fn crosstalk_checks_parallel_tracks_only_on_same_sheet() {
    for (face, expected) in [("In62.Cu", 1), ("In61.Cu", 0), ("F.Cu", 0)] {
        let mut objects = flat("In62.Cu");
        for mut obj in flat(face) {
            obj["id"] = json!(format!("other-{}", obj["id"].as_str().unwrap()));
            obj["net"] = json!("OTHER");
            obj["y"] = json!(Y + 400_000);
            if obj["type"] == "track" {
                obj["y2"] = obj["y"].clone();
            }
            objects.push(obj);
        }
        let mut s = board(json!(64), &objects);
        let r = s
            .request(
                "board.simulate",
                json!({"mode":"sweep","backend":"cpu","probe_samples":9}),
            )
            .unwrap();
        let hits = r["sweep"]["couplings"].as_array().unwrap();
        assert_eq!(hits.len(), expected);
        if expected > 0 {
            assert_eq!(hits[0]["layer"], "In62.Cu");
        }
    }
}

#[test]
fn legacy_single_sheet_uses_an_assumed_external_reference() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.PcbDoc");
    let mut objects = flat("F.Cu");
    objects
        .push(json!({"id":"outline","type":"outline","x":0,"y":0,"w":16_000_000,"h":16_000_000}));
    let file = json!({"format":"pcbcraft.design","version":1,"kind":"pcb","name":"legacy.PcbDoc","data":{"objects":objects,"layers":["F.Cu"],"board_thickness_nm":1_600_000}});
    std::fs::write(&path, file.to_string()).unwrap();
    let mut s = DesignSession::default();
    s.request("document.open", json!({"path":path})).unwrap();
    let result = sim(&mut s, "all");
    assert_eq!(result["layer_count"], 1);
    let stack = &result["si"]["stackup"];
    assert_eq!(stack["reference_layer"], Value::Null);
    assert_eq!(stack["reference_assumed"], true);
    close(&result["pi"]["max_drop_mv"], 32. * RHO / 35e-6 * 1e3);
    let ground = sim(&mut s, "ground");
    assert_eq!(ground["ground"]["bottom_mask"], json!([]));
    assert_eq!(ground["ground"]["layer_grids"].as_array().unwrap().len(), 1);
}

#[test]
fn reference_spacing_and_dielectrics_are_symmetric_in_physical_order() {
    let layers = json!([{"name":"F.Cu","z_nm":0},{"name":"In1.Cu","z_nm":200_000,"er":3.},
        {"name":"In2.Cu","z_nm":800_000,"er":5.},{"name":"B.Cu","z_nm":1_600_000,"er":4.}]);
    for (signal, reference) in [("F.Cu", "In2.Cu"), ("In2.Cu", "F.Cu")] {
        let mut s = board(layers.clone(), &flat(signal));
        s.request(
            "board.pour",
            json!({"net":"SIGREF","layer":reference,"remove_islands":false}),
        )
        .unwrap();
        let mut p = params("all");
        p["ground_net"] = json!("SIGREF");
        let r = s.request("board.simulate", p).unwrap();
        let stack = &r["si"]["stackup"];
        assert_eq!(stack["reference_assumed"], false);
        assert_eq!(stack["reference_layer"], reference);
        close(&stack["er"], 0.8 / (0.2 / 3. + 0.6 / 5.));
        close(&stack["dielectric_mm"], 0.8);
        close(&r["emc"]["loop_area_mm2"], 8. * 0.8);
    }
}

#[test]
fn reference_changes_require_a_stitch_between_the_actual_planes() {
    let mut s = board(json!(6), &split("F.Cu", "B.Cu", via("F.Cu", "B.Cu")));
    let mut p = params("emc");
    p["ground_net"] = json!("GND");
    let pour = |s: &mut DesignSession, layer: &str| {
        s.request(
            "board.pour",
            json!({"net":"GND","layer":layer,"remove_islands":false}),
        )
        .unwrap()
    };
    pour(&mut s, "In1.Cu");
    let r = s.request("board.simulate", p.clone()).unwrap();
    assert_eq!(r["emc"]["return"], "shared_reference_plane");
    pour(&mut s, "In4.Cu");
    let stitch = |id: &str, a: &str, b: &str, y: i64| json!({"id":id,"type":"via","net":"GND","x":MID,"y":y,"layer":a,"end_layer":b,"diameter":500_000,"drill":200_000});
    s.request(
        "object.add",
        json!({"object":stitch("near","In1.Cu","In3.Cu",Y+1_000_000)}),
    )
    .unwrap();
    assert!(
        s.request("board.simulate", p.clone())
            .unwrap_err()
            .contains("跨越两个参考层")
    );
    s.request(
        "object.add",
        json!({"object":stitch("far","In1.Cu","In4.Cu",Y+2_000_000)}),
    )
    .unwrap();
    let r = s.request("board.simulate", p).unwrap();
    assert_eq!(r["emc"]["return"], "nearest_reference_via");
    close(&r["emc"]["stitch_distance_mm"], 2.);
}

#[test]
fn rail_widths_use_layer_specific_copper_and_internal_curve() {
    let mut outer = board(json!(64), &flat("B.Cu"));
    let mut inner = board(json!(64), &flat("In62.Cu"));
    let get = |s: &mut DesignSession| {
        let mut p = params("rails");
        p["max_drop_mv"] = json!(1000.);
        let result = s.request("board.simulate", p).unwrap();
        result["rails"]["suggestions"][0]["thermal_width_nm"]
            .as_f64()
            .unwrap()
    };
    assert!((get(&mut inner) / get(&mut outer) - 2f64.powf(1. / 0.725)).abs() < 0.0001);
}

#[test]
fn plated_pad_with_only_outer_lands_spans_the_board_but_cannot_tap_an_inner_trace() {
    let mut hole = pad("pth", MID, "F.Cu");
    hole["drill"] = json!(200_000);
    hole["w"] = json!(500_000);
    hole["h"] = json!(500_000);
    hole["plated"] = json!(true);
    hole["layers"] = json!(["F.Cu", "B.Cu"]);
    let mut inner = board(json!(4), &split("F.Cu", "In2.Cu", hole.clone()));
    assert_eq!(sim(&mut inner, "pi")["pi"]["connected"], false);
    assert!(inner.request("board.simulate", params("ground")).is_err());
    let mut outer = board(json!(4), &split("F.Cu", "B.Cu", hole));
    assert_eq!(sim(&mut outer, "pi")["pi"]["connected"], true);
    let r = sim(&mut outer, "ground");
    assert_eq!(r["ground"]["unreached_layers"], json!(["In1.Cu", "In2.Cu"]));
    let r = sim(&mut outer, "thermal");
    for layer in [1, 2] {
        close(
            &r["thermal"]["layer_coverage"][layer]["copper_area_mm2"],
            0.,
        );
    }
}

#[test]
fn dc_path_uses_the_last_inner_layer_at_every_even_count() {
    for count in (4..=64).step_by(2) {
        let face = format!("In{}.Cu", count - 2);
        let mut s = board(json!(count), &split("F.Cu", &face, via("F.Cu", &face)));
        let result = sim(&mut s, "pi");
        let distance = result["layer_z_nm"][count - 2].as_f64().unwrap() * 1e-9;
        let barrel = RHO * distance / (std::f64::consts::PI * 20e-6 * 220e-6);
        close(
            &result["pi"]["max_drop_mv"],
            (32. * RHO / 35e-6 + barrel) * 1e3,
        );
        assert!(
            result["pi"]["segments"]
                .as_array()
                .unwrap()
                .iter()
                .any(|seg| seg["layer"] == face)
        );
    }
}

#[test]
fn power_optimizer_previews_inside_last_inner_layer_without_touching_board() {
    let mut objects = flat("In62.Cu");
    for o in &mut objects {
        o["net"] = json!("+5V");
    }
    let mut s = board(json!(64), &objects);
    let before = s.request("document.get", json!({})).unwrap();
    let r=s.request("board.optimize_power",json!({"preview":true,"expected_revision":before["revision"],
        "net":"+5V","source":"src","loads":[{"pad":"dst","current_a":0.5}],"max_drop_mv":5.,"backend":"cpu"})).unwrap();
    assert_eq!(r["before"][0]["passed"], false);
    assert_eq!(r["after"][0]["passed"], true);
    assert_eq!(r["changes"][0]["layer"], "In62.Cu");
    assert_eq!(r["committed"], false);
    assert_eq!(s.request("document.get", json!({})).unwrap(), before);
}
