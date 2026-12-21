#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn setup(rules: &Value) -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":15_000_000}),
    );
    run(&mut s, "document.rules", json!({"rules":rules}));
    s
}
fn pad(id: &str, net: &str, x: i64, y: i64, l: &str) -> Value {
    json!({"id":id,"net":net,"type":"pad","w":500_000,"h":500_000,"x":x,"y":y,"layer":l})
}
fn rejected(s: &mut DesignSession, method: &str, mut args: Value, code: &str) {
    let before = run(s, "document.get", json!({}));
    for preview in [true, false] {
        args["preview"] = json!(preview);
        let res = run(s, method, args.clone());
        assert_eq!(res["committed"], false, "{res}");
        assert_eq!(res["routed"], false, "{res}");
        assert_eq!(res["diagnostics"][0]["code"], code, "{res}");
        assert_eq!(run(s, "document.get", json!({})), before);
    }
}
#[test]
fn route_and_shove_reject_the_same_board_edge_as_drc() {
    let mut s = setup(&json!({"board_edge_clearance":250_000,"min_track_width":150_000}));
    let mut args = json!({"start":{"x":-2_000_000,"y":7_350_000},"end":{"x":2_000_000,"y":7_350_000},"width":150_000,"net":"CLK"});
    rejected(&mut s, "board.route", args.clone(), "EDGE_CLEARANCE");
    for key in ["start", "end"] {
        args[key]["y"] = json!(7_000_000);
    }
    let legal = run(&mut s, "board.route", args);
    assert_eq!(legal["committed"], true);
    rejected(
        &mut s,
        "board.drag_tracks",
        json!({"ids":[legal["segments"][0]["id"]],"dx":0,"dy":350_000}),
        "EDGE_CLEARANCE",
    );
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
}
#[test]
fn same_net_hole_and_via_limit_apply_before_layer_transition() {
    let mut s = setup(&json!({"hole_clearance":250_000,"max_vias":1}));
    run(
        &mut s,
        "object.add",
        json!({"object":{"id":"v","type":"via","net":"CLK","x":0,"y":300_000,"diameter":450_000,"drill":200_000}}),
    );
    let mut args = json!({"start":{"x":-2_000_000,"y":0},"end":{"x":2_000_000,"y":0},"width":150_000,"net":"CLK",
        "waypoints":[{"x":0,"y":0,"layer":"Bottom Layer"}],"via_diameter":450_000,"via_drill":200_000});
    rejected(&mut s, "board.route", args.clone(), "HOLE_CLEARANCE");
    args["waypoints"][0]["x"] = json!(1_000_000);
    rejected(&mut s, "board.route", args, "VIA_COUNT");
}
#[test]
fn preferred_width_is_per_leg_and_matrix_drives_walkaround() {
    let mut s = setup(&json!({
        "clearance":100_000,"preferred_track_width":150_000,
        "scopes":[{"name":"back","layer":"B.Cu","nets":["CLK"],"preferred_track_width":300_000,"max_track_width":350_000}],
        "clearance_matrix":[{"a":"track","b":"pad","clearance":500_000}]}));
    run(
        &mut s,
        "object.add",
        json!({"object":pad("pad","GND",-1_000_000,600_000,"Top Layer")}),
    );
    let mut args = json!({"start":{"x":-3_000_000,"y":0},"end":{"x":3_000_000,"y":0},"net":"CLK",
        "waypoints":[{"x":1_000_000,"y":0,"layer":"Bottom Layer"}]});
    rejected(&mut s, "board.route", args.clone(), "COPPER_CLEARANCE");
    args["mode"] = json!("walkaround");
    let out = run(&mut s, "board.route", args);
    assert_eq!(out["committed"], true, "{out}");
    for obj in out["segments"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "track")
    {
        assert_eq!(
            obj["width"],
            if obj["layer"] == "Top Layer" {
                150_000
            } else {
                300_000
            }
        );
    }
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
}
#[test]
fn grid_reuses_existing_tree_and_respects_per_net_width_and_via_quota() {
    let mut s = setup(&json!({"clearance":100_000,
        "net_classes":[{"name":"signal","nets":["CLK"],"preferred_track_width":175_000,"max_vias":0},
            {"name":"power","nets":["PWR"],"preferred_track_width":350_000}]}));
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"trunk","net":"PWR","x":-5_000_000,"y":0,"x2":5_000_000,"y2":0,"width":350_000,"layer":"Top Layer"},
            pad("a","PWR",0,2_000_000,"Top Layer"),
            pad("b","CLK",-5_000_000,-3_000_000,"Top Layer"),
            pad("c","CLK",5_000_000,-3_000_000,"Top Layer"),
            pad("d","CLK",4_000_000,-3_000_000,"Bottom Layer")
        ]}),
    );
    let res = run(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid","grid_nm":100_000}),
    );
    assert_eq!(res["connected"], 2, "{res}");
    let traces = res["segments"].as_array().unwrap();
    assert_eq!(traces.len(), 2);
    for line in traces {
        if line["net"] == "PWR" {
            assert_eq!(line["width"], 350_000);
            assert_eq!(line["x"], 0);
            assert_eq!(line["x2"], 0);
        } else {
            assert_eq!(line["width"], 175_000);
        }
    }
    assert_eq!(run(&mut s, "board.drc", json!({}))["unconnected_count"], 1);
}
