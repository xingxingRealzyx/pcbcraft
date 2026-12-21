#![cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn board(extra: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    s.request(
        "board.outline",
        json!({"w":20_000_000,"h":10_000_000,"board_thickness_nm":1_600_000}),
    )
    .unwrap();
    legacy::populate(&mut s, json!(extra));
    s
}
fn part(name: &str, x: i64, w: i64, h: i64) -> Value {
    json!({"type":"footprint","id":format!("id-{name}"),"name":name,"layer":"Top Layer","x":x,"y":0,"w":w,"h":h})
}
fn input() -> Value {
    json!({"mode":"thermal","backend":"cpu","ambient_c":25.,"convection_w_m2k":10.,"duration_s":1000.,
        "frames":12,"heat_sources":[{"reference":"U1","watts":0.04}]})
}

#[test]
fn uniform_no_copper_step_matches_analytic_solution() {
    let mut s = board(&[part("U1", 0, 20_000_000, 10_000_000)]);
    let r = s.request("board.simulate", input()).unwrap();
    let t = &r["thermal"]["transient"];
    let capacity = 1850. * 1300. * 1.53e-3 * 0.02 * 0.01;
    let loss = 2. * 10. * 0.02 * 0.01;
    assert!((capacity - t["heat_capacity_j_k"].as_f64().unwrap()).abs() < 1e-10);
    for (i, time) in t["times_s"].as_array().unwrap().iter().enumerate() {
        let expected = 25. + 0.04 / loss * (1. - (-time.as_f64().unwrap() * loss / capacity).exp());
        for key in ["max_temp_c", "mean_temp_c"] {
            assert!((expected - t[key][i].as_f64().unwrap()).abs() < 1e-6);
        }
    }
    assert!(t["energy_balance_error_j"].as_f64().unwrap() < 1e-7);
    assert_eq!(t["times_s"][11], 1000.);
    assert_eq!(t["temperatures_c"][0][0], 25.);
    let mut p = input();
    p["heat_sources"][0]["heat_capacity_j_k"] = json!(capacity);
    let extra = s.request("board.simulate", p).unwrap();
    let slow = &extra["thermal"]["transient"];
    let warmed = 25. + 0.04 / loss * (1. - (-1000. * loss / (capacity * 2.)).exp());
    assert!((warmed - slow["mean_temp_c"][11].as_f64().unwrap()).abs() < 1e-6);
    assert_eq!(extra["thermal"]["coverage"]["samples"][0]["modeled"], true);
    assert!(
        (extra["thermal"]["coverage"]["samples"][0]["board_at_center_c"]
            .as_f64()
            .unwrap()
            - 35.)
            .abs()
            < 1e-5
    );
}

#[test]
fn hot_spot_converges_and_unmodeled_sources_remain_explicit() {
    let mut s = board(&[
        part("U1", -3_000_000, 2_000_000, 3_000_000),
        part("U2", 5_000_000, 1_000_000, 1_000_000),
    ]);
    let mut p = input();
    p["duration_s"] = json!(3600.);
    let r = s.request("board.simulate", p.clone()).unwrap();
    let heat = &r["thermal"];
    assert_eq!(heat["coverage"]["footprints"], 2);
    assert_eq!(heat["coverage"]["modeled"], 1);
    assert_eq!(heat["coverage"]["unmodeled"], json!(["U2"]));
    assert_eq!(heat["coverage"]["complete"], false);
    let t = &heat["transient"];
    let max = t["max_temp_c"].as_array().unwrap();
    for v in max.windows(2) {
        assert!(v[1].as_f64().unwrap() >= v[0].as_f64().unwrap() - 1e-7);
    }
    assert!((max[11].as_f64().unwrap() - heat["max_temp_c"].as_f64().unwrap()).abs() < 1e-4);
    let moments = t["temperatures_c"].as_array().unwrap();
    assert_eq!(moments.len(), 12);
    assert_eq!(moments[3].as_array().unwrap().len(), 64 * 32);
    p["heat_sources"][0]["watts"] = json!(0.);
    let cold = s.request("board.simulate", p.clone()).unwrap();
    assert_eq!(cold["thermal"]["transient"]["max_temp_c"][11], 25.);
    p["frames"] = json!(97);
    assert!(s.request("board.simulate", p).is_err());
    let mut dup = input();
    dup["heat_sources"]
        .as_array_mut()
        .unwrap()
        .push(json!({"reference":"U1","watts":0.1}));
    assert!(s.request("board.simulate", dup).is_err());
}

#[test]
fn copper_temperature_applies_to_traces_vias_and_heat_deposition() {
    let pad = |id: &str, x: i64, layer: &str| json!({"id":id,"type":"pad","name":id,"layer":layer,"x":x,"y":0,"net":"P","w":500_000,"h":500_000,"shape":"rect"});
    let trace = |id: &str, a: i64, b: i64, layer: &str| json!({"id":id,"type":"track","layer":layer,"x":a,"y":0,"x2":b,"y2":0,"net":"P","width":500_000});
    let mut s = board(&[
        pad("A", -4_000_000, "Top Layer"),
        pad("B", 4_000_000, "Bottom Layer"),
        trace("top", -4_000_000, 0, "Top Layer"),
        trace("bottom", 0, 4_000_000, "Bottom Layer"),
        json!({"id":"via","type":"via","net":"P","x":0,"y":0,"layer":"Top Layer","end_layer":"Bottom Layer","drill":200_000,"diameter":500_000}),
    ]);
    let mut p = json!({"mode":"thermal","backend":"cpu","duration_s":30,"frames":4,"net":"P","source":"A","loads":[{"pad":"B","current_a":1.}]});
    let reference = s.request("board.simulate", p.clone()).unwrap();
    p["copper_temp_c"] = json!(100.);
    let hot = s.request("board.simulate", p.clone()).unwrap();
    let scaled = |a: &Value, b: &Value| {
        assert!((b.as_f64().unwrap() / a.as_f64().unwrap() - (1. + 80. * 0.00393)).abs() < 1e-8);
    };
    scaled(
        &reference["thermal"]["transient"]["input_j"],
        &hot["thermal"]["transient"]["input_j"],
    );
    p["mode"] = json!("pi");
    let hot = s.request("board.simulate", p.clone()).unwrap();
    p["copper_temp_c"] = json!(20.);
    let reference = s.request("board.simulate", p.clone()).unwrap();
    for key in [
        "trace_loss_w",
        "via_loss_w",
        "max_drop_mv",
        "resistivity_ohm_m",
    ] {
        scaled(&reference["pi"][key], &hot["pi"][key]);
    }
    p["copper_temp_c"] = json!(550.);
    assert!(s.request("board.simulate", p).is_err());
}

#[test]
#[ignore = "Optional cross-check against the independent F405-A2 SciPy result"]
fn compare_f405_reference() {
    let path = std::path::PathBuf::from(std::env::var_os("PCB_THERMAL_FIXTURE").unwrap());
    let read = |file: &str| {
        serde_json::from_slice::<Value>(&std::fs::read(path.join(file)).unwrap()).unwrap()
    };
    let mut s = DesignSession::default();
    s.request(
        "document.open",
        json!({"path":path.join("SwiftF405.PcbDoc")}),
    )
    .unwrap();
    let reference = read("motion/work/transient.json");
    let mut p = read("source/case.json");
    p["mode"] = json!("thermal");
    p["backend"] = json!("cpu");
    p["duration_s"] = json!(1800.);
    p["frames"] = json!(96);
    let t = std::time::Instant::now();
    let response = s.request("board.simulate", p).unwrap();
    let heat = &response["thermal"];
    let series = &heat["transient"];
    assert_eq!(
        response["board_data_sha256"],
        reference["board_data_sha256"]
    );
    let mut error = 0.0_f64;
    for i in 0..96 {
        for j in 0..4096 {
            error = error.max(
                (series["temperatures_c"][i][j].as_f64().unwrap()
                    - reference["temperatures_c"][i][j].as_f64().unwrap())
                .abs(),
            );
        }
    }
    eprintln!(
        "{} ms, {} modes, {} °C worst cell error, {} J imbalance",
        t.elapsed().as_millis(),
        series["modes"],
        error,
        series["energy_balance_error_j"]
    );
    assert!(error < 0.0001);
}
