#![cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m} failed {e}"))
}
fn pad(id: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"type":"pad","id":id,"name":id,"net":net,"x":x,"y":y,"w":400_000,"h":400_000,"mount":"smd","layer":"Top Layer"})
}
fn board() -> DesignSession {
    let mut s = DesignSession::default();
    run(
        &mut s,
        "document.new",
        json!({"kind":"pcb","layer_count":4}),
    );
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":16_000_000}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("a","A",-4_000_000,-1_000_000),pad("b","A",4_000_000,0),pad("c","B",-4_000_000,1_000_000),pad("d","B",4_000_000,2_000_000)]}),
    );
    s
}
fn group() -> Value {
    json!({"routing_groups":[{"name":"AB","nets":["A","B"],"max_skew_nm":0,"max_delay_ps":1,"synchronized":true,"min_gap":160_000,"layer":"F.Cu"}],"clearance":125_000,"min_track_width":125_000})
}
#[test]
fn translated_bus_is_atomic_bound_to_preview_and_undoable() {
    let mut s = board();
    run(&mut s, "document.rules", json!({"rules":group()}));
    let plan = run(&mut s, "board.routing_plan", json!({}));
    assert_eq!(plan["next"], "bus", "{plan}");
    assert_eq!(plan["groups"][0]["status"], "unmeasured");
    let trial = run(
        &mut s,
        "board.route_bus",
        json!({"preview":true,"group":"AB"}),
    );
    assert_eq!(trial["segments"].as_array().unwrap().len(), 6);
    assert_eq!(trial["committed"], false);
    assert_eq!(trial["measurement"]["skew_nm"], 0);
    let mut apply = json!({"preview":false,"group":"AB","expected_revision":trial["revision"],"expected_fingerprint":"stale"});
    assert!(s.request("board.route_bus", apply.clone()).is_err());
    apply["expected_fingerprint"] = trial["trial_fingerprint"].clone();
    assert_eq!(run(&mut s, "board.route_bus", apply)["committed"], true);
    let report = run(&mut s, "board.drc", json!({}));
    assert_eq!(report["valid"], true, "{report}");
    assert_eq!(report["routing_groups"][0]["status"], "pass");
    run(&mut s, "document.undo", json!({}));
    let staged = run(
        &mut s,
        "board.autoroute",
        json!({"staged":true,"preview":true}),
    );
    assert_eq!(staged["stage"], "bus");
    assert_eq!(staged["next"], "pour");
    assert_eq!(run(&mut s, "board.drc", json!({}))["unconnected_count"], 2);
}
#[test]
fn corridor_violation_never_publishes_half_a_bundle() {
    let mut s = board();
    let mut rules = group();
    rules["routing_groups"][0]["corridor_nm"] =
        json!([-5_000_000, -2_000_000, 5_000_000, 1_900_000]);
    run(&mut s, "document.rules", json!({"rules":rules}));
    let before = run(&mut s, "document.get", json!({}));
    assert!(
        s.request("board.autoroute", json!({"staged":true}))
            .is_err()
    );
    assert_eq!(before, run(&mut s, "document.get", json!({})));
}
#[test]
fn profiles_are_read_only_and_clocks_precede_signals() {
    let mut s = board();
    let before = run(&mut s, "document.get", json!({}));
    for id in [
        "general", "mcu", "digital", "ddr", "rf", "power", "analog", "mixed",
    ] {
        let plan = run(
            &mut s,
            "board.routing_plan",
            json!({"template":id,"rules":{"clock_nets":["B"]}}),
        );
        assert_eq!(plan["next"], "clocks");
        assert!(plan["rules"]["routing_style"].is_object());
    }
    assert_eq!(before, run(&mut s, "document.get", json!({})));
    assert!(
        s.request("board.routing_plan", json!({"template":"missing"}))
            .is_err()
    );
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"clock_nets":["B"]}}),
    );
    let step = run(&mut s, "board.autoroute", json!({"staged":true}));
    assert_eq!(step["stage"], "clocks");
    assert_eq!(step["next"], "signals");
    assert!(
        step["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["net"] == "B")
    );
}
#[test]
fn impedance_round_trip_and_binding_limits() {
    let mut s = board();
    let mut params = json!({"layer":"F.Cu","net":"A","target_ohm":50,"tolerance_pct":1});
    let z = run(&mut s, "board.impedance", params.clone());
    assert_eq!(z["within_tolerance"], true, "{z}");
    assert_eq!(z["scope"]["preferred_track_width"], z["width_nm"]);
    params["width"] = z["width_nm"].clone();
    assert_eq!(
        run(&mut s, "board.analysis", params)["single_ohm"],
        z["estimated_ohm"]
    );
    let trial = run(
        &mut s,
        "board.route",
        json!({"preview":true,"start":{"x":-4_000_000,"y":-1_000_000},"end":{"x":4_000_000,"y":0},"net":"A","layer":"F.Cu","target_ohm":50}),
    );
    assert_eq!(trial["width"], z["width_nm"], "{trial}");
    assert_eq!(trial["routed"], true, "{trial}");
    let limited = run(
        &mut s,
        "board.impedance",
        json!({"layer":"F.Cu","net":"A","negative_net":"B","target_ohm":90,"rules":{"min_track_width":125_000,"max_track_width":130_000}}),
    );
    assert_eq!(limited["within_tolerance"], false, "{limited}");
    assert!(limited.get("scope").is_none());
}
fn bypass() -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":16_000_000}),
    );
    let mut parts = vec![];
    for (name, x, value) in [("U1", -1_000_000, "MCU"), ("C1", 1_000_000, "4u7 10V")] {
        parts.push(json!({"type":"footprint","id":name,"name":name,"value":value,"layer":"Top Layer","x":x,"y":0}));
        for (num, net, y) in [(1, "VCC", 0), (2, "GND", 1_000_000)] {
            let mut pin = pad(&format!("{name}-{num}"), net, x, y);
            pin["parent"] = json!(name);
            parts.push(pin);
        }
    }
    parts.push(trace("VCC", 0));
    legacy::populate(&mut s, Value::Array(parts));
    s
}
fn trace(net: &str, y: i64) -> Value {
    json!({"type":"track","layer":"F.Cu","net":net,"width":200_000,"x":-1_000_000,"x2":1_000_000,"y":y,"y2":y})
}
#[test]
fn decoupling_requires_both_feeds_and_limits_loop_length() {
    let mut s = bypass();
    let mut rules = json!({"decoupling":[{"pad":"U1-1","return_pad":"U1-2","capacitor":"C1","max_loop_nm":4_000_000,"min_farads":4.6e-6}]});
    run(&mut s, "document.rules", json!({"rules":rules}));
    let open = run(&mut s, "board.routing_plan", json!({}));
    assert_eq!(open["decoupling"][0]["status"], "unmeasured");
    run(
        &mut s,
        "object.add",
        json!({"object":trace("GND",1_000_000)}),
    );
    let report = run(&mut s, "board.drc", json!({}));
    assert_eq!(report["decoupling"][0]["status"], "pass", "{report}");
    assert_eq!(report["decoupling"][0]["loop_nm"], 4_000_000);
    let result = run(&mut s, "board.simulate", json!({"mode":"pdn","net":"VCC"}));
    assert_eq!(result["pdn"]["bypass"][0]["assigned"], true);
    assert_eq!(result["pdn"]["bypass"][0]["loop_nm"], 4_000_000);
    rules["decoupling"][0]["max_loop_nm"] = json!(3_999_999);
    let short = run(&mut s, "board.routing_plan", json!({"rules":rules}));
    assert_eq!(short["next"], "decoupling");
    assert_eq!(short["valid"], false);
}

#[test]
fn fanout_from_a_fine_pitch_to_a_header_measures_all_lanes() {
    let mut s = board();
    run(
        &mut s,
        "object.update",
        json!({"id":"d","changes":{"y":3_000_000}}),
    );
    let mut rules = group();
    run(&mut s, "document.rules", json!({"rules":rules}));
    let params = json!({"group":"AB","preview":true});
    assert!(s.request("board.route_bus", params.clone()).is_err());
    rules["routing_groups"][0]["synchronized"] = json!(false);
    run(&mut s, "document.rules", json!({"rules":rules}));
    assert!(s.request("board.route_bus", params.clone()).is_err());
    rules["routing_groups"][0]["max_skew_nm"] = json!(500_000);
    rules["routing_groups"][0]["max_delay_ps"] = json!(4);
    run(&mut s, "document.rules", json!({"rules":rules}));
    let result = run(&mut s, "board.route_bus", params.clone());
    assert_eq!(result["strategy"], "fanout");
    assert_eq!(result["measurement"]["skew_nm"], 414_214);
    run(
        &mut s,
        "object.update",
        json!({"id":"d","changes":{"y":-2_000_000}}),
    );
    assert!(s.request("board.route_bus", params).is_err());
}

#[test]
fn target_differential_width_is_used_on_both_lines() {
    let mut s = board();
    run(
        &mut s,
        "object.update",
        json!({"id":"b","changes":{"y":-1_000_000}}),
    );
    run(
        &mut s,
        "object.update",
        json!({"id":"d","changes":{"y":1_000_000}}),
    );
    let params = json!({"ids":["a","b","c","d"],"preview":true,"target_ohm":90,"gap":200_000});
    let result = run(&mut s, "board.route_pair", params);
    assert_eq!(result["impedance"]["within_tolerance"], true);
    let segments = result["segments"].as_array().unwrap();
    assert!(segments.len() >= 2);
    assert!(
        segments
            .iter()
            .all(|o| o["width"] == result["impedance"]["width_nm"])
    );
}
