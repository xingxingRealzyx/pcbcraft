#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn board(count: usize) -> DesignSession {
    let mut s = DesignSession::default();
    run(
        &mut s,
        "document.new",
        json!({"kind":"pcb","layer_count":count}),
    );
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":15_000_000}),
    );
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":100_000,"clearance":100_000,"board_edge_clearance":200_000}}),
    );
    s
}
fn pad(id: &str, net: &str, x: i64, y: i64, layer: &str) -> Value {
    json!({"type":"pad","id":id,"net":net,"x":x,"y":y,"w":500_000,"h":500_000,"layer":layer})
}
fn add(s: &mut DesignSession, objects: Value) {
    let mut args = json!({});
    args["objects"] = objects;
    run(s, "object.add_many", args);
}
fn grid(s: &mut DesignSession) -> Value {
    let r = run(
        s,
        "board.autoroute",
        json!({"algorithm":"grid","nets":["CLK"]}),
    );
    assert_eq!(r["connected"], 1, "{r}");
    let drc = run(s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
    assert_eq!(drc["unconnected_count"], 0, "{drc}");
    r["segments"].clone()
}

#[test]
fn same_plane_paths_cover_every_even_stack() {
    for count in (2..=64).step_by(2) {
        let name = if count == 2 {
            "B.Cu".to_owned()
        } else {
            format!("In{}.Cu", count - 2)
        };
        let layer = name.as_str();
        let mut s = board(count);
        add(
            &mut s,
            json!([
                pad("a", "CLK", -4_000_000, 0, layer),
                pad("b", "CLK", 4_000_000, 0, layer)
            ]),
        );
        let traces = grid(&mut s);
        assert_eq!(traces.as_array().unwrap().len(), 1);
        assert_eq!(traces[0]["layer"], layer);
    }
}

#[test]
fn through_via_reaches_all_layers_and_avoids_other_inner_planes() {
    let mut s = board(64);
    add(
        &mut s,
        json!([pad("a","CLK",-4_000_000,0,"In1.Cu"),pad("b","CLK",4_000_000,0,"In62.Cu"),
       {"id":"barrier","type":"track","net":"OTHER","x":-4_000_000,"y":0,"x2":4_000_000,"y2":0,"layer":"In34.Cu","width":200_000}]),
    );
    let segments = grid(&mut s);
    let vias: Vec<_> = segments
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "via")
        .collect();
    assert_eq!(vias.len(), 1);
    assert_eq!(vias[0]["layers"].as_array().unwrap().len(), 64);
    assert_eq!(vias[0]["layers"][63], "B.Cu");
    assert!(
        vias[0]["y"].as_i64().unwrap().abs() >= 500_000
            || vias[0]["x"].as_i64().unwrap().abs() >= 4_500_000
    );
}

#[test]
fn two_via_detour_uses_only_permitted_inner_plane_and_scoped_width() {
    let mut s = board(64);
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":100_000,"allowed_layers":["Top Layer","In62.Cu"],
        "scopes":[{"name":"last inner","layer":"In62.Cu","preferred_track_width":320_000}]}}),
    );
    let report = run(
        &mut s,
        "board.rules_report",
        json!({"net":"CLK","layer":"In62.Cu"}),
    );
    assert_eq!(
        report["effective"]["allowed_layers"],
        json!(["F.Cu", "In62.Cu"])
    );
    assert_eq!(report["effective"]["preferred_track_width"], 320_000);
    add(
        &mut s,
        json!([pad("a","CLK",-4_000_000,0,"F.Cu"),pad("b","CLK",4_000_000,0,"F.Cu"),
        {"id":"wall","type":"keepout","layer":"F.Cu","x":0,"y":0,"w":2_000_000,"h":15_000_000}]),
    );
    let segments = grid(&mut s);
    let rows = segments.as_array().unwrap();
    assert_eq!(rows.iter().filter(|o| o["type"] == "via").count(), 2);
    assert!(
        rows.iter()
            .any(|o| o["layer"] == "In62.Cu" && o["width"] == 320_000)
    );
}

#[test]
fn selective_blind_buried_micro_transitions_and_invalid_pairs() {
    let mut s = board(64);
    let args = json!({"net":"CLK","layer":"F.Cu","start":{"x":-6_000_000,"y":0},"end":{"x":6_000_000,"y":0},
        "waypoints":[{"x":-3_000_000,"y":0,"layer":"In1.Cu","via_type":"micro"},
            {"x":0,"y":0,"layer":"In62.Cu","via_type":"buried"},
            {"x":3_000_000,"y":0,"layer":"B.Cu","via_type":"blind"}]});
    let before = run(&mut s, "document.get", json!({}));
    for kind in ["blind", "micro", "unknown"] {
        let mut p = args.clone();
        p["waypoints"][1]["via_type"] = json!(kind);
        let rejected = run(&mut s, "board.route", p);
        assert_eq!(rejected["routed"], false, "{rejected}");
        assert_eq!(rejected["diagnostics"][0]["code"], "VIA_RULE");
        assert_eq!(run(&mut s, "document.get", json!({})), before);
    }
    let out = run(&mut s, "board.route", args);
    assert_eq!(out["committed"], true, "{out}");
    let parts = out["segments"].as_array().unwrap();
    assert_eq!(parts.len(), 7);
    assert_eq!(parts[1]["layers"], json!(["F.Cu", "In1.Cu"]));
    assert_eq!(parts[3]["layers"].as_array().unwrap().len(), 62);
    assert_eq!(parts[5]["layers"], json!(["In62.Cu", "B.Cu"]));
    assert_eq!(parts[6]["layer"], "B.Cu");
}

#[test]
fn buried_via_scopes_drag_clearance_and_pour_to_its_span() {
    let mut s = board(64);
    add(
        &mut s,
        json!([
        {"type":"via","id":"barrel","net":"CLK","x":0,"y":0,"layers":["In8.Cu","In34.Cu"],"via_type":"buried","diameter":600_000,"drill":300_000},
        {"type":"track","id":"middle","net":"CLK","x":0,"y":0,"x2":3_000_000,"y2":0,"width":200_000,"layer":"In14.Cu"},
        {"type":"track","id":"far","net":"CLK","x":0,"y":0,"x2":3_000_000,"y2":0,"width":200_000,"layer":"In62.Cu","locked":true}]),
    );
    let moved = run(
        &mut s,
        "board.move_via",
        json!({"id":"barrel","dx":500_000,"dy":0}),
    );
    assert_eq!(moved["linked_tracks"], 1);
    assert_eq!(moved["moved_objects"][1]["id"], "middle");
    let path = |layer| json!({"net":"OTHER","layer":layer,"start":{"x":500_000,"y":-2_000_000},"end":{"x":500_000,"y":2_000_000},"preview":true});
    assert_eq!(run(&mut s, "board.route", path("In9.Cu"))["routed"], false);
    assert_eq!(run(&mut s, "board.route", path("In35.Cu"))["routed"], true);
    let pour = |layer| json!({"net":"GND","layer":layer,"include_geometry":true,"preview":true});
    let through = run(&mut s, "board.pour", pour("In9.Cu"));
    let free = run(&mut s, "board.pour", pour("In35.Cu"));
    assert_eq!(through["object"]["layer"], "In9.Cu");
    assert!(through["area_mm2"].as_f64().unwrap() < free["area_mm2"].as_f64().unwrap());
}

#[test]
fn paired_routes_width_trials_and_stitch_preserve_inner_layers() {
    let mut s = board(64);
    let layer = "In62.Cu";
    add(
        &mut s,
        json!([
            pad("a", "P", -5_000_000, 1_000_000, layer),
            pad("b", "P", 5_000_000, 1_000_000, layer),
            pad("c", "N", -5_000_000, -1_000_000, layer),
            pad("d", "N", 5_000_000, -1_000_000, layer)
        ]),
    );
    let out = run(
        &mut s,
        "board.route_pair",
        json!({"ids":["a","b","c","d"],"layer":layer}),
    );
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["layer"] == layer)
    );
    let trial = run(
        &mut s,
        "board.width_trial",
        json!({"net":"P","layer":layer,"width_nm":210_000,"preview":true}),
    );
    assert_eq!(trial["committed"], false);
    let stitch = run(
        &mut s,
        "board.stitch",
        json!({"net":"GND","layer":"In43.Cu","end_layer":"In51.Cu","via_type":"buried","w":2_000_000,"h":1_000_000}),
    );
    assert_eq!(stitch["placed"], 1);
    assert_eq!(stitch["vias"][0]["layers"].as_array().unwrap().len(), 9);
}

#[test]
fn grid_keeps_reference_planes_intact_unless_explicitly_enabled() {
    let mut s = board(4);
    run(
        &mut s,
        "board.set_stackup",
        json!({"layers":["F.Cu",{"name":"In1.Cu","role":"ground"},{"name":"In2.Cu","role":"power"},"B.Cu"]}),
    );
    add(
        &mut s,
        json!([
            pad("a", "CLK", -4_000_000, 0, "In1.Cu"),
            pad("b", "CLK", 4_000_000, 0, "In1.Cu")
        ]),
    );
    let layer_report = run(&mut s, "board.rules_report", json!({"net":"CLK"}));
    assert_eq!(
        layer_report["effective"]["automatic_layers"],
        json!(["F.Cu", "B.Cu"])
    );
    let draft = run(
        &mut s,
        "board.rules_report",
        json!({"net":"CLK","rules":{"allowed_layers":["In1.Cu"]}}),
    );
    assert_eq!(draft["effective"]["automatic_layers"], json!(["In1.Cu"]));
    for algorithm in ["walkaround", "grid"] {
        let result = run(&mut s, "board.autoroute", json!({"algorithm":algorithm}));
        assert_eq!(result["connected"], 0, "{result}");
        assert_eq!(result["committed"], false);
    }
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"allowed_layers":["In1.Cu"]}}),
    );
    assert_eq!(grid(&mut s)[0]["layer"], "In1.Cu");
}

#[test]
fn scoped_via_quota_counts_only_barrels_crossing_the_selected_layer() {
    let mut s = board(64);
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"max_vias":2,"scopes":[{"name":"protected","layer":"In53.Cu","max_vias":0}]}}),
    );
    let mut route = json!({"net":"CLK","start":{"x":-6_000_000,"y":0},"end":{"x":6_000_000,"y":0},
        "layer":"In3.Cu","waypoints":[{"x":0,"y":0,"layer":"In4.Cu"}]});
    let rejected = run(&mut s, "board.route", route.clone());
    assert_eq!(
        rejected["diagnostics"][0]["code"], "VIA_COUNT",
        "{rejected}"
    );
    assert_eq!(rejected["diagnostics"][0]["layer"], "In53.Cu");
    route["via_type"] = json!("buried");
    let allowed = run(&mut s, "board.route", route);
    assert_eq!(allowed["committed"], true, "{allowed}");
    assert_eq!(allowed["segments"][1]["via_type"], "buried");
}

#[test]
fn manual_route_finds_and_reuses_common_copper_of_existing_buried_barrels() {
    let mut s = board(64);
    add(
        &mut s,
        json!([
        {"type":"via","id":"first","net":"CLK","x":-4_000_000,"y":0,"layers":["In8.Cu","In34.Cu"],"via_type":"buried","diameter":600_000,"drill":300_000},
        {"type":"via","id":"second","net":"CLK","x":4_000_000,"y":0,"layers":["In17.Cu","In62.Cu"],"via_type":"buried","diameter":600_000,"drill":300_000},
        pad("behind","OTHER",4_000_000,0,"F.Cu")]),
    );
    let path = run(
        &mut s,
        "board.route",
        json!({"start":"first","end":"second"}),
    );
    assert_eq!(path["committed"], true, "{path}");
    assert_eq!(path["layer"], "In17.Cu");
    let reuse = run(
        &mut s,
        "board.route",
        json!({"layer":"In17.Cu","start":"second","end":{"x":6_000_000,"y":0},"waypoints":[{"x":4_000_000,"y":0,"layer":"In61.Cu"}]}),
    );
    assert_eq!(reuse["committed"], true, "{reuse}");
    assert_eq!(reuse["segments"].as_array().unwrap().len(), 1);
    assert_eq!(reuse["segments"][0]["layer"], "In61.Cu");
}

#[test]
fn hole_clearance_tracks_the_complete_drill_span_not_just_its_ends() {
    let mut s = board(64);
    let barrel = |id, first, last| json!({"type":"via","id":id,"net":"CLK","x":0,"y":0,"layers":[first,last],"via_type":"buried","diameter":600_000,"drill":300_000});
    add(
        &mut s,
        json!([
            barrel("first", "In1.Cu", "In32.Cu"),
            barrel("second", "In34.Cu", "In62.Cu")
        ]),
    );
    let violations = |s: &mut DesignSession| {
        run(s, "board.drc", json!({}))["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "HOLE_CLEARANCE")
            .count()
    };
    assert_eq!(violations(&mut s), 0);
    add(&mut s, json!([barrel("nested", "In35.Cu", "In50.Cu")]));
    assert_eq!(violations(&mut s), 1);
}

#[test]
fn inner_drag_and_reroute_ignore_a_locked_track_on_another_plane() {
    let mut s = board(64);
    let track = |id, layer, locked| json!({"type":"track","id":id,"net":"CLK","x":-4_000_000,"y":0,"x2":4_000_000,"y2":0,"width":200_000,"layer":layer,"locked":locked});
    add(
        &mut s,
        json!([
            track("moving", "In62.Cu", false),
            track("fixed", "In61.Cu", true)
        ]),
    );
    let draft = run(
        &mut s,
        "board.reroute_track",
        json!({"id":"moving","dx":0,"dy":1_000_000,"preview":true}),
    );
    assert_eq!(draft["routed"], true, "{draft}");
    assert!(
        draft["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["layer"] == "In62.Cu")
    );
    let drag = run(
        &mut s,
        "board.drag_tracks",
        json!({"ids":["moving"],"dx":0,"dy":1_000_000}),
    );
    assert_eq!(drag["committed"], true, "{drag}");
    let after = run(&mut s, "document.get", json!({}));
    let objects = after["data"]["objects"].as_array().unwrap();
    assert_eq!(objects.iter().find(|o| o["id"] == "fixed").unwrap()["y"], 0);
    assert_eq!(
        objects.iter().find(|o| o["id"] == "moving").unwrap()["y"],
        1_000_000
    );
}

#[test]
fn large_64_layer_grid_routes_across_two_barriers_without_dense_state_tables() {
    let mut s = board(64);
    run(
        &mut s,
        "board.outline",
        json!({"w":120_000_000,"h":100_000_000}),
    );
    add(
        &mut s,
        json!([pad("a","CLK",-50_000_000,0,"F.Cu"),pad("b","CLK",50_000_000,0,"F.Cu"),
        {"id":"wall","type":"keepout","layer":"F.Cu","x":0,"y":0,"w":65_000_000,"h":100_000_000},
        {"id":"wall2","type":"keepout","layer":"In1.Cu","x":0,"y":0,"w":20_000_000,"h":100_000_000}]),
    );
    let parts = grid(&mut s);
    assert_eq!(
        parts
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["type"] == "via")
            .count(),
        2
    );
}

#[test]
fn cleanup_handles_parallel_inner_runs_and_preserves_a_third_layer_tap() {
    let trace = |id, layer, x, x2| json!({"type":"track","id":id,"net":"CLK","x":x,"x2":x2,"y":0,"y2":0,"layer":layer,"width":200_000});
    let via = |id, x| json!({"type":"via","id":id,"net":"CLK","x":x,"y":0,"layer":"In1.Cu","end_layer":"In62.Cu","via_type":"buried","diameter":450_000,"drill":200_000});
    for tapped in [false, true] {
        let mut s = board(64);
        add(
            &mut s,
            json!([
                trace("lead", "In1.Cu", -1_000_000, 0),
                trace("extra", "In1.Cu", 0, 600_000),
                trace("lower", "In62.Cu", 0, 2_000_000),
                via("useful", 0),
                via("spare", 600_000)
            ]),
        );
        if tapped {
            add(&mut s, json!([trace("tap", "In32.Cu", 600_000, 2_000_000)]));
        }
        let result = run(&mut s, "board.cleanup", json!({}));
        assert_eq!(result["removed_vias"], usize::from(!tapped), "{result}");
    }
}
