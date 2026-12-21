#![cfg(not(target_arch = "wasm32"))]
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
        json!({"w":30_000_000,"h":20_000_000,"board_thickness_nm":1_600_000}),
    );
    run(&mut s, "object.add_many", json!({"objects":objects}));
    s
}
fn pad(net: &str, name: &str, x: i64, y: i64) -> Value {
    json!({"id":format!("pin-{name}"),"type":"pad","net":net,"name":name,"x":x,"y":y,"w":300_000,"h":300_000,"shape":"rect","layer":"Top Layer"})
}
fn trace(net: &str, id: &str, from: [i64; 2], to: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","layer":"Top Layer","net":net,"width":150_000,"x":from[0],"y":from[1],"x2":to[0],"y2":to[1]})
}
fn sweep(s: &mut DesignSession, p: Value) -> Value {
    let mut request =
        json!({"mode":"sweep","probe_samples":33,"backend":"cpu","max_field_ut":100.});
    request.as_object_mut().unwrap().extend(match p {
        Value::Object(o) => o,
        _ => panic!("工况必须是对象"),
    });
    run(s, "board.simulate", request)["sweep"].clone()
}
fn parallel() -> DesignSession {
    setup(&[
        pad("P", "U1-A", -8_000_000, 0),
        pad("P", "J1-A", 8_000_000, 0),
        pad("N", "U1-B", -8_000_000, 500_000),
        pad("N", "J1-B", 8_000_000, 500_000),
        trace("P", "p", [-8_000_000, 0], [8_000_000, 0]),
        trace("N", "n1", [-8_000_000, 500_000], [0, 500_000]),
        trace("N", "n2", [8_000_000, 500_000], [0, 500_000]),
        pad("GND", "G", 9_000_000, 6_000_000),
        pad("+3V3", "V", 9_000_000, -6_000_000),
    ])
}
fn net<'a>(r: &'a Value, key: &str) -> &'a Value {
    r["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["net"] == key)
        .unwrap()
}
#[test]
fn split_tracks_share_one_risk_and_explicit_pairs_close_exactly_once() {
    let mut s = parallel();
    let before = run(&mut s, "document.get", json!({}));
    let r = sweep(&mut s, json!({"coupling_length_mm":15.}));
    assert_eq!(r["signal_nets"], 2);
    assert_eq!(r["excluded"].as_array().unwrap().len(), 2);
    assert_eq!(r["si_nets"], 2);
    assert_eq!(r["emc_paths"], 2);
    assert_eq!(r["complete"], true, "{}", r["couplings"]);
    let hits = r["couplings"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["length_mm"], 16.);
    assert!(hits[0]["crosstalk"]["next_mv"].as_f64().unwrap() > 0.);
    assert!(hits[0]["crosstalk"]["fext_mv"].as_f64().unwrap() > 0.);
    assert_eq!(hits[0]["object_ids"].as_array().unwrap().len(), 3);
    assert_eq!(net(&r, "N")["source_assumed"], true);
    assert_eq!(net(&r, "P")["status"], "review");
    assert_eq!(r["combined"]["loop_count"], 2);
    let case = json!({"signal_net":"P","from_pad":"pin-U1-A","to_pad":"J1-A",
      "negative_net":"N","negative_from_pad":"U1-B","negative_to_pad":"J1-B"});
    let r = sweep(&mut s, json!({"signal_cases":[case]}));
    assert_eq!(r["complete"], true);
    assert_eq!(r["combined"]["loop_count"], 1);
    assert_eq!(r["couplings"], json!([]));
    assert_eq!(net(&r, "P")["source_assumed"], false);
    assert_eq!(net(&r, "N")["source_assumed"], false);
    assert_eq!(net(&r, "N")["paths"][0]["return"], "differential_path");
    assert_eq!(r["combined"]["peak_ut"], net(&r, "P")["peak_ut"]);
    assert_eq!(before, run(&mut s, "document.get", json!({})));
}

#[test]
fn field_is_vector_sum_not_sum_of_scalar_peaks() {
    let mut s = parallel();
    let forward = sweep(&mut s, json!({}));
    let reverse = sweep(
        &mut s,
        json!({"signal_cases":[{"signal_net":"N","from_pad":"J1-B","to_pad":"U1-B"}]}),
    );
    let f = forward["combined"]["peak_ut"].as_f64().unwrap();
    let r = reverse["combined"]["peak_ut"].as_f64().unwrap();
    assert!(f > r && r > 0.);
    let failed = sweep(&mut s, json!({"max_field_ut":0.0}));
    assert_eq!(failed["passed"], false);
    assert_eq!(failed["combined"]["passed"], false);
    assert_eq!(net(&failed, "P")["status"], "failed");
}

#[test]
fn open_tap_and_shunt_capacitance_change_the_waveform() {
    let mut s = setup(&[
        pad("CLK", "S", -11_000_000, 0),
        pad("CLK", "L", 11_000_000, 0),
        pad("CLK", "T", 0, 8_000_000),
        trace("CLK", "line", [-11_000_000, 0], [11_000_000, 0]),
        trace("CLK", "tap", [0, 0], [0, 8_000_000]),
    ]);
    let mut p = json!({"mode":"si","signal_net":"CLK","from_pad":"S","to_pad":"L","rise_ns":0.15,"load_pf":1.0});
    let direct = run(&mut s, "board.simulate", p.clone());
    p["branch_load_pf"] = json!(0.);
    let open = run(&mut s, "board.simulate", p.clone());
    assert_eq!(open["si"]["model"], "microstrip_abcd_tree");
    assert_eq!(open["si"]["positive"]["branch_length_mm"], 8.);
    assert_eq!(open["si"]["positive"]["branch_junctions"], 1);
    p["branch_load_pf"] = json!(4.);
    let loaded = run(&mut s, "board.simulate", p.clone());
    let peak = |v: &Value| v["si"]["peak_v"].as_f64().unwrap();
    assert!((peak(&direct) - peak(&open)).abs() > 1e-4);
    assert!((peak(&loaded) - peak(&open)).abs() > 1e-4);
    p["mode"] = json!("sweep");
    let r = sweep(&mut s, p);
    assert_eq!(r["tested_paths"], 2);
    let row = net(&r, "CLK");
    assert_eq!(row["paths"][0]["peak_v"], loaded["si"]["peak_v"]);
    assert_eq!(row["paths"][1]["to_pad"], "T");
}

#[test]
fn branch_model_rejects_unreachable_copper_even_with_a_valid_main_path() {
    let p = json!({"mode":"si","signal_net":"CLK","from_pad":"S","to_pad":"L"});
    for island in [
        pad("CLK", "floating", 0, 3_000_000),
        trace("CLK", "orphan", [0, 3_000_000], [5_000_000, 3_000_000]),
        json!({"id":"isolated","type":"via","net":"CLK","x":0,"y":3_000_000,
            "layer":"F.Cu","end_layer":"B.Cu","diameter":450_000,"drill":200_000}),
    ] {
        let mut s = setup(&[
            pad("CLK", "S", -8_000_000, 0),
            pad("CLK", "L", 8_000_000, 0),
            trace("CLK", "line", [-8_000_000, 0], [8_000_000, 0]),
            trace("CLK", "tap", [0, 0], [0, 1_000_000]),
            island,
        ]);
        let direct = run(&mut s, "board.simulate", p.clone());
        assert_eq!(direct["si"]["model"], "microstrip_abcd");
        for load in [0., 3.] {
            let mut params = p.clone();
            params["branch_load_pf"] = json!(load);
            let err = s.request("board.simulate", params).unwrap_err();
            assert!(
                err.contains("CLK") && err.contains("不连通") && err.contains("3000000"),
                "{err}"
            );
        }
    }
}

#[test]
fn branch_model_keeps_an_open_barrel_attached_to_an_inline_pad() {
    let mut s = setup(&[
        pad("N", "S", -5_000_000, 0),
        pad("N", "L", 5_000_000, 0),
        trace("N", "main", [-5_000_000, 0], [5_000_000, 0]),
    ]);
    let p = json!({"mode":"si","signal_net":"N","from_pad":"S","to_pad":"L","branch_load_pf":0.});
    let plain = run(&mut s, "board.simulate", p.clone());
    assert_eq!(plain["si"]["positive"]["branch_sections"], 0);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            pad("N","inline",0,0),
            {"id":"stub","type":"via","net":"N","x":0,"y":0,
             "layer":"F.Cu","end_layer":"B.Cu","diameter":450_000,"drill":200_000}
        ]}),
    );
    let tree = run(&mut s, "board.simulate", p);
    assert_eq!(tree["si"]["positive"]["branch_sections"], 1);
    assert_eq!(tree["si"]["positive"]["branch_length_mm"], 1.6);
}

#[test]
fn missing_pads_and_open_nets_do_not_hide_other_results() {
    let mut s = parallel();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("BROKEN","B1",0,1_000_000),pad("BROKEN","B2",8_000_000,1_000_000),pad("PARTIAL","ONE",4_000_000,2_000_000)]}),
    );
    let r = sweep(&mut s, json!({"signal_exclude":["N"]}));
    assert_eq!(r["passed"], false);
    assert_eq!(r["complete"], false);
    assert_eq!(r["signal_nets"], 3);
    assert_eq!(net(&r, "P")["tested_paths"], 1);
    assert_eq!(net(&r, "BROKEN")["status"], "untested");
    assert!(net(&r, "BROKEN")["paths"][0]["si_error"].is_string());
    assert_eq!(net(&r, "PARTIAL")["status"], "untested");
    assert_eq!(r["combined"]["loop_count"], 1);
    assert!(
        s.request(
            "board.simulate",
            json!({"mode":"sweep","coupling_gap_mm":-0.1})
        )
        .is_err()
    );
    assert!(
        s.request(
            "board.simulate",
            json!({"mode":"sweep","signal_cases":[{"signal_net":"N"},{"signal_net":"N"}]})
        )
        .is_err()
    );
}
#[test]
fn missing_return_does_not_fabricate_a_ground_stitch() {
    let mut end = pad("A", "L", 6_000_000, 0);
    end["layer"] = json!("Bottom Layer");
    let mut back = trace("A", "back", [0, 0], [6_000_000, 0]);
    back["layer"] = json!("Bottom Layer");
    let mut s = setup(&[
        pad("A", "S", -6_000_000, 0),
        end,
        trace("A", "top", [-6_000_000, 0], [0, 0]),
        back,
        json!({"id":"barrel","type":"via","net":"A","x":0,"y":0,"layer":"Top Layer","end_layer":"Bottom Layer","diameter":500_000,"drill":200_000}),
    ]);
    let r = sweep(&mut s, json!({}));
    assert_eq!(r["complete"], false);
    assert_eq!(r["emc_paths"], 0);
    assert_eq!(r["si_paths"], 1);
    assert_eq!(r["combined"], Value::Null);
    assert_eq!(net(&r, "A")["status"], "partial");
    assert!(
        net(&r, "A")["paths"][0]["emc_error"]
            .as_str()
            .unwrap()
            .contains("覆铜")
    );
}

#[test]
fn unequal_width_neighbors_keep_each_net_and_excitation_distinct() {
    let mut s = parallel();
    let width = |session: &mut DesignSession, id: &str, w: i64| {
        run(
            session,
            "object.update",
            json!({"id":id,"changes":{"width":w}}),
        );
    };
    width(&mut s, "p", 200_000);
    let forward = sweep(&mut s, json!({}));
    assert_eq!(forward["complete"], true);
    let pair = &forward["couplings"][0];
    assert_eq!(pair["net_widths_nm"], json!([[150_000], [200_000]]));
    let xt = &pair["crosstalk"];
    assert_eq!(xt["model"], "asymmetric_microstrip_mom");
    width(&mut s, "p", 150_000);
    width(&mut s, "n1", 200_000);
    let mixed = sweep(&mut s, json!({}));
    assert!(mixed["couplings"][0]["crosstalk"]["error"].is_string());
    assert_eq!(mixed["complete"], false);
    width(&mut s, "n2", 200_000);
    let reverse = sweep(&mut s, json!({}));
    let rev = &reverse["couplings"][0]["crosstalk"];
    for key in ["next_mv", "fext_mv"] {
        let v = xt["a_to_b"][key].as_f64().unwrap();
        let w = xt["b_to_a"][key].as_f64().unwrap();
        assert!(v > 0. && w > 0.);
        assert_eq!(xt[key], v.max(w));
        assert!((v - rev["b_to_a"][key].as_f64().unwrap()).abs() < 1e-6);
        assert!((w - rev["a_to_b"][key].as_f64().unwrap()).abs() < 1e-6);
    }
}

#[test]
fn branch_switch_preserves_electrical_length_across_offset_land() {
    let mut tap = pad("D", "U4", 0, 250_000);
    tap["w"] = json!(1_800_000);
    tap["h"] = json!(800_000);
    let mut s = setup(&[
        pad("D", "S", -5_000_000, 0),
        pad("D", "L", 5_000_000, 0),
        tap,
        trace("D", "a", [-5_000_000, 0], [500_000, 0]),
        trace("D", "b", [500_000, 0], [5_000_000, 0]),
    ]);
    let mut p = json!({"mode":"si","signal_net":"D","from_pad":"S","to_pad":"L"});
    let direct = run(&mut s, "board.simulate", p.clone());
    p["branch_load_pf"] = json!(0.);
    let tree = run(&mut s, "board.simulate", p);
    assert_eq!(direct["si"]["positive"]["length_mm"], 9.5);
    assert_eq!(direct["si"]["delay_ps"], tree["si"]["delay_ps"]);
}

fn fanout() -> DesignSession {
    let mut s = setup(&[
        pad("CLK", "S", -11_000_000, 0),
        pad("CLK", "L", 11_000_000, 0),
        pad("CLK", "T", 0, 8_000_000),
        trace("CLK", "line", [-11_000_000, 0], [11_000_000, 0]),
        trace("CLK", "tap", [0, 0], [0, 8_000_000]),
    ]);
    run(
        &mut s,
        "board.pour",
        json!({"net":"GND","layer":"B.Cu","remove_islands":false}),
    );
    s
}

fn stimulus() -> Value {
    json!({"signal_net":"CLK","from_pad":"pin-S","to_pad":"pin-L",
        "load_ohm":100_000,"load_pf":3,"max_overshoot_pct":10.0,"branch_load_pf":0.0,
        "driver_model":{"kind":"thevenin","device":"test buffer","from_pad":"pin-S",
            "source_kind":"measurement","source_ref":"Fixture A","conditions":"3.3 V","rise_ns":0.1,
            "points":[{"current_ma":0,"voltage_v":3.3},{"current_ma":40,"voltage_v":2.9}]},
        "receiver_model":{"role":"clock","to_pad":"pin-L","device":"test receiver",
            "source_ref":"Fixture B","conditions":"3.3 V","vil_v":0.8,"vih_v":2.0}})
}

#[test]
fn pad_ids_preserve_the_declared_driver_and_only_the_selected_receiver() {
    let mut s = fanout();
    let mut case = stimulus();
    case["mode"] = json!("si");
    let direct = run(&mut s, "board.simulate", case.clone());
    let r = sweep(
        &mut s,
        json!({"source_ohm":45,"rise_ns":1.2,"signal_cases":[case]}),
    );
    let row = net(&r, "CLK");
    assert_eq!(r["complete"], true, "{row}");
    assert_eq!(row["tested_paths"], 2);
    let paths = &row["paths"];
    assert_eq!(paths[0]["to_pad"], "L");
    assert_eq!(paths[0]["verdict"]["receiver"]["to_pad"], "L");
    assert_eq!(paths[0]["overshoot_pct"], direct["si"]["overshoot_pct"]);
    assert_eq!(paths[0]["si_passed"], direct["si"]["passed"]);
    assert_eq!(paths[1]["to_pad"], "T");
    assert!(paths[1]["verdict"]["receiver"].is_null());
    for path in paths.as_array().unwrap() {
        assert_eq!(path["driver"]["from_pad"], "S");
        assert_eq!(path["driver"]["qualified"], true);
    }
}

#[test]
fn an_estimate_is_advisory_but_an_uncovered_window_is_incomplete() {
    let mut s = fanout();
    let mut case = stimulus();
    case.as_object_mut().unwrap().remove("driver_model");
    case["source_ohm"] = json!(10.);
    case["rise_ns"] = json!(0.1);
    let estimated = sweep(&mut s, json!({"signal_cases":[case]}));
    let primary = &net(&estimated, "CLK")["paths"][0];
    assert_eq!(primary["verdict"]["action"], "review");
    assert_eq!(primary["verdict"]["overshoot_exceeded"], true);
    assert_eq!(primary["si_passed"], false);
    assert_eq!(estimated["passed"], true);
    assert_eq!(estimated["complete"], true);
    let input = &mut case["receiver_model"];
    input["role"] = json!("data");
    input["sample_ns"] = json!(1e6);
    input["setup_ns"] = json!(0.2);
    input["hold_ns"] = json!(0.2);
    let unknown = sweep(&mut s, json!({"signal_cases":[case]}));
    let row = net(&unknown, "CLK");
    assert_eq!(row["paths"][0]["verdict"]["level"], "UNKNOWN");
    assert_eq!(row["paths"][0]["verdict"]["action"], "block");
    assert_eq!(row["paths"][0]["overshoot_pct"], primary["overshoot_pct"]);
    assert!(row["paths"][1]["verdict"]["receiver"].is_null());
    assert_eq!(row["complete"], false);
    assert_eq!(unknown["complete"], false);
    assert_eq!(unknown["passed"], false);
    assert_eq!(unknown["tested_paths"], 1);
    assert_eq!(unknown["si_paths"], 1);
    assert_eq!(unknown["emc_paths"], 2);
}

#[test]
fn a_paired_source_follows_each_leg_when_ids_become_pad_names() {
    let mut s = parallel();
    let mut case = stimulus();
    case.as_object_mut().unwrap().remove("receiver_model");
    case["signal_net"] = json!("P");
    case["negative_net"] = json!("N");
    case["from_pad"] = json!("pin-U1-A");
    case["to_pad"] = json!("pin-J1-A");
    case["negative_from_pad"] = json!("pin-U1-B");
    case["negative_to_pad"] = json!("pin-J1-B");
    case["driver_model"]["from_pad"] = json!("pin-U1-A");
    case["driver_model"]["negative_from_pad"] = json!("pin-U1-B");
    let r = sweep(&mut s, json!({"signal_cases":[case]}));
    assert_eq!(r["complete"], true, "{}", r["nets"]);
    for (name, from, other) in [("P", "U1-A", "U1-B"), ("N", "U1-B", "U1-A")] {
        let path = &net(&r, name)["paths"][0];
        assert_eq!(path["driver"]["from_pad"], from);
        assert_eq!(path["driver"]["negative_from_pad"], other);
    }
}
