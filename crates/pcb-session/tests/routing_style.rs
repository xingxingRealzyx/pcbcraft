#![cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m} failed {e}"))
}
fn state(s: &mut DesignSession) -> Value {
    run(s, "document.get", json!({}))
}
fn set(s: &mut DesignSession, style: Value) {
    let mut p = json!({"rules":{"clearance":120_000,"min_track_width":100_000}});
    p["rules"]["routing_style"] = style;
    run(s, "document.rules", p);
}
fn board(style: Value, objects: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":15_000_000}),
    );
    set(&mut s, style);
    if !objects.is_empty() {
        legacy::populate(&mut s, json!(objects));
    }
    s
}
fn trace(id: &str, a: [i64; 2], b: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","net":"IO","layer":"Top Layer","x":a[0],"y":a[1],"x2":b[0],"y2":b[1],"width":200_000})
}
fn via(id: &str, x: i64) -> Value {
    json!({"id":id,"type":"via","net":"IO","x":x,"y":0,"diameter":500_000,"drill":250_000,"layer":"Top Layer","end_layer":"Bottom Layer"})
}
fn pad(id: &str, x: i64) -> Value {
    json!({"id":id,"type":"pad","net":"IO","shape":"rect","x":x,"y":0,"layer":"Top Layer","w":300_000,"h":300_000})
}
fn has(out: &Value, code: &str) -> bool {
    out["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|v| v["code"] == code)
}

#[test]
fn bend_width_and_detour_are_measured_through_a_layer_change() {
    let mut b = trace("b", [0, 0], [0, 2_000_000]);
    b["layer"] = json!("Bottom Layer");
    b["width"] = json!(150_000);
    let mut c = trace("c", [2_000_000, 2_000_000], [0, 2_000_000]);
    c["layer"] = json!("Bottom Layer");
    c["width"] = json!(150_000);
    let mut s = board(
        json!({"uniform_width":true,"via_straight":true,"max_vias":0,"max_detour_ratio":1.2,"min_bend_deg":135}),
        &[trace("a", [-2_000_000, 0], [0, 0]), c, b, via("v", 0)],
    );
    let before = state(&mut s);
    let check = run(&mut s, "board.routing_audit", json!({"net":"IO"}));
    assert_eq!(before, state(&mut s));
    let row = &check["nets"][0];
    for code in [
        "STYLE_VIA_EXIT",
        "STYLE_VIA_COUNT",
        "STYLE_DETOUR",
        "STYLE_BEND",
        "STYLE_WIDTH",
    ] {
        assert!(has(row, code), "{code} {row}");
    }
    assert_eq!(row["widths_nm"], json!([150_000, 200_000]));
    assert_eq!(row["width_change_count"], 1);
    assert_eq!(row["bend_count"], 1);
    assert_eq!(row["via_count"], 1);
    assert_eq!(row["transitions"][0]["at_nm"], json!([0, 0]));
    assert_eq!(row["length_nm"], 6_000_000);
    assert_eq!(row["paths"].as_array().unwrap().len(), 1);
    assert_eq!(row["segments"][0]["end_nm"], row["segments"][1]["start_nm"]);
    assert_eq!(row["segments"][0]["layer"], "B.Cu");
    assert!(row["detour_ratio"].as_f64().unwrap() > 1.34);
}

#[test]
fn matching_waiver_is_scoped_and_cannot_mask_ordinary_drc() {
    let mut s = board(
        json!({"octilinear":true,"overrides":[{"nets":["IO"],"min_segment_nm":3_000_000,"severity":"warning"}]}),
        &[trace("a", [0, 0], [2_000_000, 1_000_000])],
    );
    let report = run(&mut s, "board.routing_report", json!({}));
    assert!(has(&report, "STYLE_ANGLE") && has(&report, "STYLE_SHORT"));
    assert_eq!(report["valid"], true);
    let reason = "器件引脚按机械角度引出";
    let waiver = json!({"code":"STYLE_ANGLE","net":"IO","object_id":"a","reason":reason});
    set(&mut s, json!({"octilinear":true,"waivers":[waiver]}));
    run(
        &mut s,
        "object.update",
        json!({"id":"a","changes":{"width":80_000}}),
    );
    let audit = run(&mut s, "board.routing_audit", json!({}));
    assert!(has(&audit, "MIN_TRACK_WIDTH"));
    assert!(!has(&audit, "STYLE_ANGLE"));
    assert_eq!(audit["nets"][0]["waived"][0]["reason"], reason);
    assert_eq!(audit["valid"], false);
    let prior = state(&mut s);
    for style in [
        json!({"min_bend_deg":-5}),
        json!({"avoid_pad_rows": 1}),
        json!({"body_edge_nm":-1}),
        json!({"parallel_gap_width":2}),
        json!({"overrides":[{"nets":["IO"]},{"nets":["IO"]}]}),
        json!({"waivers":[{"code":"MIN_TRACK_WIDTH","net":"IO","object_id":"a","reason":"no"}]}),
        json!({"waivers":[{"code":"STYLE_WIDTH","net":"IO","object_id":"a","reason":""}]}),
    ] {
        assert!(
            s.request("document.rules", json!({"rules":{"routing_style":style}}))
                .is_err()
        );
    }
    assert_eq!(prior, state(&mut s));
}

#[test]
fn neck_policy_combines_shuffled_subsegments_and_needs_a_pad() {
    let mut left = trace("a", [0, 0], [250_000, 0]);
    let mut right = trace("b", [500_000, 0], [250_000, 0]);
    left["width"] = json!(125_000);
    right["width"] = json!(150_000);
    let mut s = board(
        json!({"uniform_width":true,"neck_max_nm":500_000}),
        &[
            right,
            trace("c", [500_000, 0], [2_000_000, 0]),
            left,
            pad("p", 0),
        ],
    );
    assert!(!has(&run(&mut s, "board.drc", json!({})), "STYLE_WIDTH"));
    set(&mut s, json!({"uniform_width":true,"neck_max_nm":499_999}));
    assert!(has(&run(&mut s, "board.drc", json!({})), "STYLE_WIDTH"));
    run(&mut s, "object.remove", json!({"id":"p"}));
    set(
        &mut s,
        json!({"uniform_width":true,"neck_max_nm":1_000_000}),
    );
    assert!(has(&run(&mut s, "board.drc", json!({})), "STYLE_WIDTH"));
}

#[test]
fn pad_axis_grid_and_parallel_spacing_apply_to_new_copper_only() {
    let mut occupied = trace("occupied", [-2_000_000, 500_000], [2_000_000, 500_000]);
    occupied["net"] = json!("B");
    let mut s = board(
        json!({"grid_nm":100_000,"pad_exit_orthogonal":true,"overrides":[{"nets":["B"],"parallel_gap_widths":3,"parallel_min_overlap_nm":1_000_000}]}),
        &[occupied, pad("a", -2_000_000)],
    );
    let prior = state(&mut s);
    for (x, y, code) in [
        (2_000_000, 0, "STYLE_PARALLEL"),
        (0, -2_000_000, "STYLE_PAD_EXIT"),
        (-1_400_001, 0, "STYLE_GRID"),
    ] {
        for preview in [true, false] {
            let res = run(
                &mut s,
                "board.route",
                json!({"start":"a","end":{"x":x,"y":y},"width":200_000,"mode":"direct","net":"IO","preview":preview}),
            );
            assert_eq!(res["routed"], false, "{res}");
            assert!(has(&res, code), "{res}");
        }
    }
    assert_eq!(state(&mut s), prior);
    run(
        &mut s,
        "object.update",
        json!({"id":"a","changes":{"rotation":45}}),
    );
    let valid = run(
        &mut s,
        "board.route",
        json!({"start":"a","end":{"x":0,"y":-2_000_000},"mode":"direct","net":"IO","preview":true}),
    );
    assert_eq!(valid["routed"], true, "{valid}");
}

fn dogleg() -> Vec<Value> {
    vec![
        pad("source", -4_000_000),
        pad("load", 4_000_000),
        trace("a", [-4_000_000, 0], [-2_000_000, 2_000_000]),
        trace("b", [2_000_000, 2_000_000], [-2_000_000, 2_000_000]),
        trace("c", [2_000_000, 2_000_000], [4_000_000, 0]),
    ]
}
fn apply_params(plan: &Value) -> Value {
    json!({"preview":false,"expected_revision":plan["revision"],"expected_fingerprint":plan["trial_fingerprint"]})
}
#[test]
fn beautification_rechecks_rules_and_is_one_undoable_change() {
    let mut s = board(json!({"octilinear":true,"max_detour_ratio":1.1}), &dogleg());
    let prior = state(&mut s);
    let method = "board.beautify";
    assert!(s.request(method, json!({})).is_err());
    let plan = run(&mut s, method, json!({"preview":true}));
    assert_eq!(plan["accepted"], true, "{plan}");
    assert_eq!(plan["before"]["valid"], false);
    assert_eq!(plan["after"]["valid"], true);
    assert_eq!(plan["after"]["nets"][0]["length_nm"], 8_000_000);
    assert_eq!(plan["removed_ids"].as_array().unwrap().len(), 2);
    assert_eq!(prior, state(&mut s));
    let params = apply_params(&plan);
    let mut tampered = params.clone();
    tampered["net"] = json!("IO");
    assert!(s.request(method, tampered).is_err());
    assert!(
        s.request("board.optimize_topology", params.clone())
            .is_err()
    );
    let done = run(&mut s, method, params.clone());
    assert_eq!(done["committed"], true);
    assert!(s.request(method, params).is_err());
    run(&mut s, "document.undo", json!({}));
    assert_eq!(prior["data"], state(&mut s)["data"]);
}

#[test]
fn optimization_preserves_locked_and_grouped_routes() {
    let mut objects = dogleg();
    objects[3]["locked"] = json!(true);
    let mut s = board(json!({}), &objects);
    let method = "board.optimize_topology";
    let plan = run(&mut s, method, json!({"preview":true}));
    assert_eq!(plan["accepted"], false);
    assert_eq!(plan["changed_ids"], json!([]));
    run(
        &mut s,
        "object.update",
        json!({"id":"b","changes":{"locked":false}}),
    );
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"routing_groups":[{"name":"BUS","nets":["IO","OTHER"]}]}}),
    );
    let plan = run(&mut s, method, json!({"preview":true}));
    assert_eq!(plan["protected_nets"], json!(["IO"]));
    assert_eq!(plan["changed_ids"], json!([]));
}

#[test]
fn optimize_topology_can_flatten_an_unobstructed_via_bridge() {
    let mut bottom = trace("bridge", [-2_000_000, 0], [2_000_000, 0]);
    bottom["layer"] = json!("B.Cu");
    let mut s = board(
        json!({"min_layer_run_nm":5_000_000}),
        &[
            pad("p", -4_000_000),
            pad("q", 4_000_000),
            trace("a", [-4_000_000, 0], [-2_000_000, 0]),
            trace("b", [2_000_000, 0], [4_000_000, 0]),
            via("v1", -2_000_000),
            via("v2", 2_000_000),
            bottom,
        ],
    );
    let plan = run(&mut s, "board.optimize_topology", json!({"preview":true}));
    assert!(has(&plan["before"], "STYLE_LAYER_RUN"));
    assert_eq!(plan["accepted"], true, "{plan}");
    assert_eq!(plan["after"]["nets"][0]["via_count"], 0);
    assert_eq!(plan["after"]["nets"][0]["segment_count"], 1);
}

#[test]
fn failed_or_unmeasured_case_prevents_publication() {
    let mut s = board(json!({}), &dogleg());
    let method = "board.beautify";
    let prior = state(&mut s);
    for (source, status) in [("source", "failed"), ("missing", "unknown")] {
        let cases = json!([{"name":"power","params":{"mode":"pi","net":"IO","source":source,"max_drop_mv":0.001,"loads":[{"pad":"load","current_a":1.0}]}}]);
        let plan = run(&mut s, method, json!({"preview":true,"simulations":cases}));
        assert_eq!(plan["simulations"]["status"], status, "{plan}");
        assert_eq!(plan["accepted"], false);
        if status == "failed" {
            assert_ne!(
                plan["baseline_simulations"]["cases"][0]["metrics"][0]["value"],
                plan["simulations"]["cases"][0]["metrics"][0]["value"]
            );
        }
        let mut p = apply_params(&plan);
        p["simulations"] = cases;
        assert_eq!(run(&mut s, method, p)["committed"], false);
    }
    assert_eq!(prior, state(&mut s));
}

#[test]
fn fingerprint_survives_cli_reopen_and_rejects_same_revision_different_board() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("trial.PcbDoc");
    let mut s = board(json!({}), &dogleg());
    run(&mut s, "document.save", json!({"path":path}));
    let method = "board.beautify";
    let plan = run(&mut s, method, json!({"preview":true}));
    let mut reopened = DesignSession::default();
    run(&mut reopened, "document.open", json!({"path":path}));
    assert_eq!(
        run(&mut reopened, method, apply_params(&plan))["committed"],
        true
    );
    let mut other = board(json!({}), &dogleg());
    assert!(other.request(method, apply_params(&plan)).is_err());
}

#[test]
fn beautify_moves_only_the_bend_to_correct_the_pad_exit() {
    let mut s = board(
        json!({"pad_exit_orthogonal":true}),
        &[
            pad("source", 0),
            trace("start", [0, 0], [1_000_000, 1_000_000]),
            trace("end", [1_000_000, 1_000_000], [4_000_000, 1_000_000]),
        ],
    );
    let plan = run(&mut s, "board.beautify", json!({"preview":true}));
    assert_eq!(plan["accepted"], true, "{plan}");
    assert!(has(&plan["before"], "STYLE_PAD_EXIT"));
    assert_eq!(
        plan["after"]["nets"][0]["segments"][0]["end_nm"],
        json!([3_000_000, 0])
    );
    assert_eq!(
        plan["before"]["nets"][0]["length_nm"],
        plan["after"]["nets"][0]["length_nm"]
    );
}

#[test]
fn topology_straightens_a_two_leg_via_without_changing_layers() {
    let mut back = trace("back", [0, 1_000_000], [3_000_000, 0]);
    back["layer"] = json!("B.Cu");
    let mut transition = via("v", 0);
    transition["y"] = json!(1_000_000);
    let mut s = board(
        json!({"via_straight":true}),
        &[
            trace("front", [-3_000_000, 0], [0, 1_000_000]),
            back,
            transition,
        ],
    );
    let plan = run(&mut s, "board.optimize_topology", json!({"preview":true}));
    assert_eq!(plan["accepted"], true, "{plan}");
    assert!(has(&plan["before"], "STYLE_VIA_EXIT"));
    assert_eq!(plan["after"]["nets"][0]["vias"][0]["at_nm"], json!([0, 0]));
    assert_eq!(plan["after"]["nets"][0]["via_count"], 1);
    assert_eq!(
        plan["after"]["nets"][0]["transitions"][0]["angle_deg"],
        180.
    );
}

#[test]
fn slide_parallel_run_preserves_length_and_does_not_move_neighbor() {
    let mut adjacent = trace("adjacent", [-1_000_000, 500_000], [1_000_000, 500_000]);
    adjacent["net"] = json!("IO2");
    let mut s = board(
        json!({"parallel_gap_widths":3,"parallel_min_overlap_nm":1_000_000}),
        &[
            adjacent,
            // Block both equal-length two-segment shortcuts, retaining the
            // three-segment S-shaped corridor around the adjacent net.
            json!({"type":"pad","net":"X","id":"lower","layer":"F.Cu","x":-2_500_000,"y":-2_000_000,"w":300_000,"h":300_000}),
            json!({"type":"pad","net":"Y","id":"upper","layer":"F.Cu","x":2_500_000,"y":2_000_000,"w":300_000,"h":300_000}),
            trace("a", [-4_000_000, -2_000_000], [-2_000_000, 0]),
            trace("center", [-2_000_000, 0], [2_000_000, 0]),
            trace("b", [2_000_000, 0], [4_000_000, 2_000_000]),
        ],
    );
    let plan = run(&mut s, "board.beautify", json!({"preview":true,"net":"IO"}));
    assert_eq!(plan["accepted"], true, "{plan}");
    assert!(has(&plan["before"], "STYLE_PARALLEL"));
    let row = &plan["after"]["nets"][0];
    assert_eq!(plan["before"]["nets"][0]["length_nm"], row["length_nm"]);
    assert_eq!(row["segments"][1]["start_nm"][1], -300_000);
    assert_eq!(
        plan["before"]["nets"][1]["segments"],
        plan["after"]["nets"][1]["segments"]
    );
}

#[test]
fn tuning_is_protected_and_a_blocked_dogleg_does_not_short() {
    let mut s = board(json!({}), &[trace("a", [-4_000_000, 0], [4_000_000, 0])]);
    run(&mut s, "board.tune", json!({"id":"a","length":10_000_000}));
    let plan = run(&mut s, "board.beautify", json!({"preview":true}));
    assert_eq!(plan["protected_nets"], json!(["IO"]));
    assert_eq!(plan["accepted"], false);
    let mut objects = dogleg();
    let mut obstacle = pad("foreign", 0);
    obstacle["net"] = json!("OTHER");
    objects.push(obstacle);
    let mut s = board(json!({}), &objects);
    let prior = state(&mut s);
    let plan = run(&mut s, "board.beautify", json!({"preview":true}));
    assert_eq!(prior, state(&mut s));
    assert!(!plan["rejected"].as_array().unwrap().is_empty());
    assert_eq!(plan["after"]["valid"], true, "{plan}");
    assert_eq!(
        plan["after"]["nets"][0]["segments"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn hard_grid_policy_stops_single_bad_net_without_discarding_a_good_route() {
    let mut a = pad("a", -4_000_000);
    let mut b = pad("b", 4_000_000);
    for pad in [&mut a, &mut b] {
        pad["net"] = json!("OK");
        pad["y"] = json!(2_000_000);
    }
    let mut s = board(
        json!({"overrides":[{"nets":["IO"],"min_segment_nm":9_000_000}]}),
        &[a, b, pad("left", -4_000_000), pad("right", 4_000_000)],
    );
    let res = run(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid","grid_nm":100_000,"preview":true}),
    );
    assert_eq!(res["connected"], 1, "{res}");
    assert_eq!(res["failed"][0]["net"], "IO");
    assert!(
        res["failed"][0]["reason"]["message"]
            .as_str()
            .unwrap()
            .contains("STYLE_SHORT")
    );
}

fn part_pad(id: &str, x: i64, y: i64, net: &str) -> Value {
    let mut p = pad(id, x);
    p["y"] = json!(y);
    p["net"] = json!(net);
    p["parent"] = json!("u");
    p
}

#[test]
fn pad_row_policy_rejects_crossing_and_supports_warning_and_waiver() {
    let mut s = board(
        json!({"avoid_pad_rows":true}),
        &[
            json!({"type":"footprint","id":"u","name":"U1","layer":"F.Cu","x":0,"y":0}),
            part_pad("left", -1_000_000, 0, "A"),
            part_pad("right", 1_000_000, 0, "B"),
            part_pad("further", 3_000_000, 0, "C"),
        ],
    );
    let prior = state(&mut s);
    let res = run(
        &mut s,
        "board.route",
        json!({"start":{"x":0,"y":-2_000_000},"end":{"x":0,"y":2_000_000},"width":200_000,"mode":"direct","net":"IO","preview":false}),
    );
    assert_eq!(res["routed"], false, "{res}");
    assert!(has(&res, "STYLE_PAD_ROW"), "{res}");
    assert_eq!(state(&mut s), prior);
    let crossing = trace("cross", [0, -2_000_000], [0, 2_000_000]);
    run(&mut s, "object.add_many", json!({"objects":[crossing]}));
    assert!(has(&run(&mut s, "board.drc", json!({})), "STYLE_PAD_ROW"));
    let mut style = json!({"avoid_pad_rows":false,"overrides":[{"nets":["IO"],"severity":"warning","avoid_pad_rows":true}]});
    set(&mut s, style.clone());
    let report = run(&mut s, "board.routing_report", json!({"net":"IO"}));
    assert_eq!(report["valid"], true);
    assert_eq!(report["diagnostics"].as_array().unwrap().len(), 1);
    let issue = &report["diagnostics"][0];
    assert_eq!(issue["object_id"], "cross");
    assert_eq!(issue["related_id"], "u");
    assert_eq!(issue["pad_ids"], json!(["left", "right"]));
    assert_eq!(issue["locations_nm"][0], json!([0, 0]));
    style["waivers"] = json!([{"net":"IO","code":"STYLE_PAD_ROW","object_id":"cross","reason":"连接器内预留通道"}]);
    set(&mut s, style);
    let report = run(&mut s, "board.routing_report", json!({"net":"IO"}));
    assert!(!has(&report, "STYLE_PAD_ROW"));
    assert_eq!(report["nets"][0]["waived"][0]["code"], "STYLE_PAD_ROW");
}

#[test]
fn pad_row_policy_respects_rotation_layer_footprint_and_direct_fanout() {
    let mut other = trace("bottom", [-2_000_000, 2_000_000], [2_000_000, -2_000_000]);
    other["layer"] = json!("B.Cu");
    let mut s = board(
        json!({}),
        &[
            json!({"type":"footprint","id":"u","name":"U1","rotation":45,"layer":"F.Cu","x":0,"y":0}),
            json!({"type":"footprint","id":"v","name":"U2","rotation":45,"layer":"F.Cu","x":0,"y":0}),
            part_pad("left", -707_107, -707_107, "A"),
            part_pad("right", 707_107, 707_107, "B"),
            other,
            trace("cross", [-2_000_000, 2_000_000], [2_000_000, -2_000_000]),
        ],
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_PAD_ROW"
    ));
    set(&mut s, json!({"avoid_pad_rows":true}));
    let report = run(&mut s, "board.routing_report", json!({}));
    assert_eq!(
        report["diagnostics"].as_array().unwrap().len(),
        1,
        "{report}"
    );
    assert_eq!(report["diagnostics"][0]["locations_nm"][0], json!([0, 0]));
    assert_eq!(report["diagnostics"][0]["object_id"], "cross");
    run(
        &mut s,
        "object.update",
        json!({"id":"left","changes":{"parent":"v"}}),
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_PAD_ROW"
    ));
    run(
        &mut s,
        "object.update",
        json!({"id":"left","changes":{"parent":"u"}}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[part_pad("fan",-2_000_000,2_000_000,"IO")]}),
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_PAD_ROW"
    ));
}

#[test]
fn body_edge_measures_copper_gap_after_mirroring_and_rotating_offset() {
    let mut objects = vec![
        json!({"type":"footprint","id":"u","name":"U1","rotation":90,"layer":"B.Cu","x":0,"y":0,
            "body_size_nm":[4_000_000,2_000_000],"body_offset_nm":[2_000_000,0]}),
        trace("top", [1_200_000, -3_000_000], [1_200_000, -1_000_000]),
        trace("edge", [1_200_000, -3_000_000], [1_200_000, -1_000_000]),
        trace("past", [1_200_000, 0], [1_200_000, 2_000_000]),
        trace("inside", [800_000, -3_000_000], [800_000, -1_000_000]),
        trace("angled", [1_200_000, -3_000_000], [1_400_000, -1_000_000]),
    ];
    for o in &mut objects[2..] {
        o["layer"] = json!("B.Cu");
    }
    let mut s = board(json!({"body_edge_nm":100_000}), &objects);
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_BODY_EDGE"
    ));
    set(&mut s, json!({"body_edge_nm":100_001}));
    let report = run(&mut s, "board.routing_report", json!({}));
    assert_eq!(
        report["diagnostics"].as_array().unwrap().len(),
        1,
        "{report}"
    );
    let issue = &report["diagnostics"][0];
    assert_eq!(issue["code"], "STYLE_BODY_EDGE");
    assert_eq!(issue["object_id"], "edge");
    assert_eq!(issue["estimated"], false);
    assert_eq!(issue["actual_nm"], 100_000.);
    assert_eq!(issue["overlap_nm"], 2_000_000.);
    run(
        &mut s,
        "object.update",
        json!({"id":"u","changes":{"dnp":true}}),
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_BODY_EDGE"
    ));
}

#[test]
fn estimated_body_edge_requires_dimensions_and_ignores_its_own_fanout() {
    let mut s = board(
        json!({"body_edge_nm":150_000}),
        &[
            json!({"type":"footprint","id":"u","name":"U1","layer":"F.Cu","x":0,"y":0,"w":4_000_000,"h":2_000_000}),
            json!({"type":"footprint","id":"other","name":"U2","layer":"F.Cu","x":0,"y":0}),
            trace("edge", [-1_000_000, -1_200_000], [1_000_000, -1_200_000]),
        ],
    );
    let report = run(&mut s, "board.routing_report", json!({}));
    assert_eq!(
        report["diagnostics"].as_array().unwrap().len(),
        1,
        "{report}"
    );
    let issue = &report["diagnostics"][0];
    assert_eq!(issue["code"], "STYLE_BODY_EDGE");
    assert_eq!(issue["estimated"], true);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[part_pad("fan",-1_000_000,-1_200_000,"IO")]}),
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_BODY_EDGE"
    ));
}

#[test]
fn split_tracks_cannot_hide_pad_row_crossing_but_nonplated_holes_are_skipped() {
    let mut first = part_pad("first", 0, -1_000_000, "A");
    first["plated"] = json!(false);
    let mut s = board(
        json!({"avoid_pad_rows":true}),
        &[
            json!({"type":"footprint","id":"u","name":"U1","layer":"F.Cu","x":0,"y":0}),
            first,
            part_pad("second", 0, 1_000_000, "B"),
            trace("a", [-2_000_000, 0], [0, 0]),
            trace("b", [0, 0], [2_000_000, 0]),
        ],
    );
    let report = run(&mut s, "board.routing_report", json!({}));
    assert_eq!(
        report["diagnostics"].as_array().unwrap().len(),
        2,
        "{report}"
    );
    assert_eq!(report["diagnostics"][0]["axis"], "y");
    run(
        &mut s,
        "object.update",
        json!({"id":"first","changes":{"drill":100_000}}),
    );
    assert!(!has(
        &run(&mut s, "board.routing_report", json!({})),
        "STYLE_PAD_ROW"
    ));
}
