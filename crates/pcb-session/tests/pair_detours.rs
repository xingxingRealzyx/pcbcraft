#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

const MM: i64 = 1_000_000;
fn run(s: &mut DesignSession, cmd: &str, args: Value) -> Value {
    s.request(cmd, args).unwrap_or_else(|e| panic!("{cmd} {e}"))
}

fn board(vertical: bool, variant: &str, width: i64) -> DesignSession {
    let mut session = DesignSession::default();
    run(&mut session, "document.new", json!({"kind":"pcb"}));
    run(&mut session, "board.outline", json!({"w":32*MM,"h":32*MM}));
    let pad = |id: &str, net: &str, x: i64, y: i64, w: i64, h: i64| {
        let [x, y, w, h] = if vertical { [y, x, h, w] } else { [x, y, w, h] };
        json!({"type":"pad","id":id,"x":x,"y":y,"w":w,"h":h,"shape":"rect","layer":"Top Layer","net":net})
    };
    let half = (width + 200_000) / 2;
    let (offset, t) = if variant == "shift" {
        (MM, half + 500_000)
    } else if variant == "wide" {
        (0, half + 500_000)
    } else {
        (0, half)
    };
    let mut objects = vec![
        pad("p1", "P", -13 * MM, -half, 240_000, 230_000),
        pad("p2", "P", 13 * MM, offset - t, 240_000, 230_000),
        pad("n1", "N", -13 * MM, half, 240_000, 230_000),
        pad("n2", "N", 13 * MM, offset + t, 240_000, 230_000),
    ];
    if variant == "single" {
        objects.push(pad("block", "X", 0, 0, 6 * MM, 4 * MM));
    } else if variant == "sealed" {
        objects.push(pad("wall", "X", 0, 0, 2 * MM, 31 * MM));
    } else if variant != "straight" {
        // No constant trunk can avoid both gates. A legal route must go
        // below the left pad and above the right pad, including in reverse.
        objects.push(pad("left", "X", -6 * MM, 7 * MM, 2 * MM, 17 * MM));
        objects.push(pad("right", "Y", 6 * MM, -7 * MM, 2 * MM, 17 * MM));
    }
    run(&mut session, "object.add_many", json!({"objects":objects}));
    run(
        &mut session,
        "document.rules",
        json!({"rules":{
       "min_track_width":150_000,"preferred_track_width":width,"clearance":120_000,
       "board_edge_clearance":200_000,"differential_pairs":[{
       "name":"Link","positive":"P","negative":"N","min_gap":200_000,
       "max_gap":200_000,"max_skew":1000,"max_uncoupled":4*MM}]}}),
    );
    session
}

fn args(width: i64, reverse: bool) -> Value {
    let mut ids = ["p1", "p2", "n1", "n2"];
    if reverse {
        ids.reverse();
    }
    json!({"ids":ids,"width":width,"gap":200_000})
}

fn shape(report: &Value) -> Vec<Value> {
    report["segments"]
        .as_array()
        .unwrap()
        .iter()
        .cloned()
        .map(|mut v| {
            v.as_object_mut().unwrap().remove("id");
            v
        })
        .collect()
}

fn check(report: &Value, width: i64) {
    assert_eq!(report["strategy"], "coupled_detour", "{report}");
    assert_eq!(report["skew_nm"], 0);
    let tracks = shape(report);
    let mut lengths = [0.; 2];
    for (i, net) in ["P", "N"].into_iter().enumerate() {
        let mut prev = None;
        let mut vector: Option<[i64; 2]> = None;
        for o in tracks.iter().filter(|o| o["net"] == net) {
            let [x, y, x2, y2] = ["x", "y", "x2", "y2"].map(|k| o[k].as_i64().unwrap());
            assert_eq!(o["width"], width);
            assert_eq!(o["type"], "track");
            if let Some(p) = prev {
                assert_eq!(p, [x, y]);
            }
            prev = Some([x2, y2]);
            let (dx, dy) = (x2 - x, y2 - y);
            assert!(dx == 0 || dy == 0 || dx.abs() == dy.abs());
            assert_ne!([dx, dy], [0, 0]);
            if let Some([prev_x, prev_y]) = vector {
                assert!(
                    dx * prev_x + dy * prev_y > 0,
                    "right angle or reversal: {o}"
                );
                assert_ne!(dx * prev_y, dy * prev_x, "redundant vertex: {o}");
            }
            vector = Some([dx, dy]);
            lengths[i] += (dx as f64).hypot(dy as f64);
        }
    }
    assert!(lengths[0] > 26. * MM as f64 && (lengths[0] - lengths[1]).abs() < 1e-5);
}

#[test]
fn paired_detours_are_symmetric_exact_and_transactional() {
    for width in [160_000, 200_000, 240_000] {
        for vertical in [false, true] {
            for reverse in [false, true] {
                for kind in ["straight", "single", "gates", "shift", "sealed"] {
                    exercise(width, vertical, reverse, kind);
                }
            }
        }
    }
}

fn exercise(width: i64, vertical: bool, reverse: bool, kind: &str) {
    let mut s = board(vertical, kind, width);
    let before = run(&mut s, "document.get", json!({}));
    let mut p = args(width, reverse);
    if kind == "sealed" {
        assert!(s.request("board.route_pair", p).is_err());
        assert_eq!(before, run(&mut s, "document.get", json!({})));
        return;
    }
    p["preview"] = json!(true);
    let trial = run(&mut s, "board.route_pair", p.clone());
    if kind == "straight" {
        assert_eq!(shape(&trial).len(), 2);
        assert_eq!(trial["skew_nm"], 0);
    } else {
        check(&trial, width);
    }
    assert_eq!(trial["committed"], false);
    assert_eq!(before, run(&mut s, "document.get", json!({})));
    p["preview"] = json!(false);
    let result = run(&mut s, "board.route_pair", p);
    assert_eq!(shape(&trial), shape(&result));
    assert_eq!(result["committed"], true);
    let drc = run(&mut s, "board.drc", json!({}));
    assert!(
        drc["valid"] == true && drc["unconnected_count"] == 0,
        "{drc}"
    );
    assert!(drc["diagnostics"].as_array().unwrap().is_empty(), "{drc}");
    run(&mut s, "document.undo", json!({}));
    assert_eq!(
        before["data"],
        run(&mut s, "document.get", json!({}))["data"]
    );
}

#[test]
fn staged_differential_and_failed_routes_never_leave_half_a_pair() {
    let mut s = board(false, "gates", 200_000);
    let r = run(&mut s, "board.autoroute", json!({"staged":true}));
    assert_eq!(r["stage"], "differential");
    check(&r, 200_000);
    let mut s = board(false, "sealed", 200_000);
    let old = run(&mut s, "document.get", json!({}));
    assert!(s.request("board.route_pair", args(200_000, false)).is_err());
    assert!(
        s.request("board.autoroute", json!({"staged":true}))
            .is_err()
    );
    assert_eq!(old, run(&mut s, "document.get", json!({})));
}

#[test]
fn staged_unequal_pitch_matches_rows_without_reversing_polarity() {
    let mut s = board(true, "wide", 200_000);
    let before = run(&mut s, "document.get", json!({}));
    // An explicit reversed N selection must not be silently rewritten.
    assert!(
        s.request("board.route_pair", json!({"ids":["p1","p2","n2","n1"]}))
            .is_err()
    );
    assert_eq!(before, run(&mut s, "document.get", json!({})));
    let r = run(&mut s, "board.autoroute", json!({"staged":true}));
    check(&r, 200_000);
    let drc = run(&mut s, "board.drc", json!({}));
    assert_eq!(drc["unconnected_count"], 0);
    assert_eq!(drc["diagnostics"], json!([]));
}

#[test]
fn search_uses_board_margin_before_selecting_the_shortest_lane() {
    let mut s = board(false, "single", 200_000);
    for (id, y) in [
        ("p1", -13_400_000),
        ("p2", -13_400_000),
        ("n1", -13_000_000),
        ("n2", -13_000_000),
    ] {
        run(&mut s, "object.update", json!({"id":id,"changes":{"y":y}}));
    }
    run(
        &mut s,
        "object.update",
        json!({"id":"block","changes":{"y":-12_950_000,"h":4_500_000}}),
    );
    let report = run(&mut s, "board.route_pair", args(200_000, false));
    check(&report, 200_000);
    assert!(
        shape(&report)
            .iter()
            .any(|o| o["y"].as_i64().unwrap() > -10_700_000)
    );
    let drc = run(&mut s, "board.drc", json!({}));
    assert_eq!(drc["diagnostics"], json!([]));
}

#[test]
fn clearance_matrix_can_disqualify_a_direct_pair_without_stopping_search() {
    let mut s = board(false, "straight", 200_000);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[{"id":"bus","type":"track","net":"X","layer":"Top Layer","x":-3*MM,"x2":3*MM,"y":560_000,"y2":560_000,"width":200_000}]}),
    );
    let mut rules = run(&mut s, "document.get", json!({}))["data"]["rules"].clone();
    rules["clearance_matrix"] = json!([{"a":"track","b":"track","clearance":200_000}]);
    run(&mut s, "document.rules", json!({"rules":rules}));
    let report = run(&mut s, "board.route_pair", args(200_000, false));
    assert!(shape(&report).len() > 2);
    let drc = run(&mut s, "board.drc", json!({}));
    assert!(drc["valid"] == true, "{drc}");
}

#[test]
fn layer_bridges_are_opt_in_symmetric_and_reversible() {
    for vertical in [false, true] {
        for reverse in [false, true] {
            let mut s = board(vertical, "sealed", 200_000);
            let old = run(&mut s, "document.get", json!({}));
            let mut p = args(200_000, reverse);
            assert!(s.request("board.route_pair", p.clone()).is_err());
            p["detour_layer"] = json!("Bottom Layer");
            p["preview"] = json!(true);
            let proposed = run(&mut s, "board.route_pair", p.clone());
            assert_eq!(old, run(&mut s, "document.get", json!({})));
            assert_eq!(proposed["strategy"], "coupled_layer_detour");
            assert_eq!(proposed["layers"], json!(["F.Cu", "B.Cu", "F.Cu"]));
            assert_eq!(proposed["via_count"], 4);
            assert_eq!(proposed["transitions"], 2);
            assert_eq!(proposed["transition_limit"], 2);
            assert_eq!(proposed["skew_nm"], 0);
            let shape1 = shape(&proposed);
            for net in ["P", "N"] {
                let mut count = 0;
                let mut tip = None;
                let mut layer = "Top Layer";
                for obj in shape1.iter().filter(|o| o["net"] == net) {
                    let point = [obj["x"].as_i64().unwrap(), obj["y"].as_i64().unwrap()];
                    if let Some(last) = tip {
                        assert_eq!(last, point);
                    }
                    if obj["type"] == "via" {
                        count += 1;
                        assert_eq!(obj["layers"], json!(["Top Layer", "Bottom Layer"]));
                        layer = if layer == "Top Layer" {
                            "Bottom Layer"
                        } else {
                            "Top Layer"
                        };
                    } else {
                        assert_eq!(obj["layer"], layer);
                        let end = [obj["x2"].as_i64().unwrap(), obj["y2"].as_i64().unwrap()];
                        let [dx, dy] = [0, 1].map(|i| point[i].abs_diff(end[i]));
                        assert!(dx == 0 || dy == 0 || dx == dy);
                        assert!(dx + dy > 0);
                        tip = Some(end);
                    }
                }
                assert_eq!(count, 2);
                assert_eq!(layer, "Top Layer");
            }
            p["preview"] = json!(false);
            let applied = run(&mut s, "board.route_pair", p);
            assert_eq!(shape1, shape(&applied));
            let drc = run(&mut s, "board.drc", json!({}));
            assert_eq!(drc["unconnected_count"], 0, "{drc}");
            assert_eq!(drc["valid"], true, "{drc}");
            assert!(drc["diagnostics"].as_array().unwrap().is_empty(), "{drc}");
            run(&mut s, "document.undo", json!({}));
            assert_eq!(old["data"], run(&mut s, "document.get", json!({}))["data"]);
        }
    }
}

#[test]
fn layer_bridge_obeys_holes_layers_keepouts_and_via_limits() {
    let mut p = args(200_000, false);
    p["detour_layer"] = json!("B.Cu");
    let mut straight = board(false, "straight", 200_000);
    let direct = run(&mut straight, "board.route_pair", p.clone());
    assert_eq!(shape(&direct).len(), 2);
    for restriction in [
        json!({"max_vias":1}),
        json!({"allowed_layers":["F.Cu"]}),
        json!({"min_annular_ring":175_000}),
        json!({"scopes":[{"name":"back","layer":"B.Cu","priority":5,"nets":["N"],"min_track_width":230_000,"preferred_track_width":250_000}]}),
    ] {
        let mut s = board(false, "sealed", 200_000);
        let mut rules = run(&mut s, "document.get", json!({}))["data"]["rules"].clone();
        rules
            .as_object_mut()
            .unwrap()
            .extend(restriction.as_object().unwrap().clone());
        run(&mut s, "document.rules", json!({"rules":rules}));
        let old = run(&mut s, "document.get", json!({}));
        p["via_diameter"] = json!(600_000);
        p["via_drill"] = json!(300_000);
        assert!(
            s.request("board.route_pair", p.clone()).is_err(),
            "{restriction}"
        );
        assert_eq!(old, run(&mut s, "document.get", json!({})));
    }
    let mut s = board(false, "sealed", 200_000);
    run(
        &mut s,
        "object.add",
        json!({"object":{"type":"pad","layer":"B.Cu","id":"back","net":"WALL","x":0,"y":0,"w":3*MM,"h":31*MM,"shape":"rect"}}),
    );
    for layer in ["B.Cu", "F.Cu", "In1.Cu", "invalid"] {
        let old = run(&mut s, "document.get", json!({}));
        p["detour_layer"] = json!(layer);
        assert!(s.request("board.route_pair", p.clone()).is_err());
        assert_eq!(old, run(&mut s, "document.get", json!({})));
    }
}

#[test]
fn positioned_meanders_keep_target_and_leave_original_intact_until_applied() {
    for vertical in [false, true] {
        let mut s = board(vertical, "straight", 200_000);
        let mut source = json!({"id":"signal","type":"track","net":"CLK","layer":"F.Cu",
            "width":200_000,"x":8*MM,"y":4*MM,"x2":-8*MM,"y2":4*MM});
        if vertical {
            source["x"] = json!(4 * MM);
            source["x2"] = json!(4 * MM);
            source["y"] = json!(8 * MM);
            source["y2"] = json!(-8 * MM);
        }
        run(&mut s, "object.add", json!({"object":source}));
        let old = run(&mut s, "document.get", json!({}));
        let mut p = json!({"id":"signal","side":-1,"pitch":800_000,"amplitude":1_600_000,
            "length":20_600_003,"preview":true});
        let axis = if vertical { "y2" } else { "x2" };
        let mut previous = 8 * MM;
        for pct in [0, 50, 100] {
            p["position_pct"] = json!(pct);
            let proposal = run(&mut s, "board.tune", p.clone());
            let tracks = shape(&proposal);
            let start = tracks[0][axis].as_i64().unwrap();
            assert!(start < previous);
            previous = start;
            assert_eq!(proposal["turns"], 2);
            assert_ne!(proposal["bevel_nm"], 0);
            let mut delta = None;
            let mut length = 0.;
            for t in tracks {
                let dx = t["x2"].as_i64().unwrap() - t["x"].as_i64().unwrap();
                let dy = t["y2"].as_i64().unwrap() - t["y"].as_i64().unwrap();
                assert!(dx == 0 || dy == 0 || dx.abs() == dy.abs());
                if let Some((u, v)) = delta {
                    assert!(dx * u + dy * v > 0);
                }
                delta = Some((dx, dy));
                length += (dx as f64).hypot(dy as f64);
            }
            assert!((length - 20_600_003.).abs() <= 1.);
            assert_eq!(proposal["length_nm"], length.round() as i64);
            assert_eq!(proposal["error_nm"], length.round() as i64 - 20_600_003);
            assert_eq!(old, run(&mut s, "document.get", json!({})));
        }
        p["preview"] = json!(false);
        for bad in [json!(101), json!(-1), json!("25"), json!(70.5)] {
            p["position_pct"] = bad;
            assert!(s.request("board.tune", p.clone()).is_err());
            assert_eq!(old, run(&mut s, "document.get", json!({})));
        }
        p["position_pct"] = json!(100);
        run(&mut s, "board.tune", p);
        run(&mut s, "document.undo", json!({}));
        assert_eq!(old["data"], run(&mut s, "document.get", json!({}))["data"]);
    }
}

#[test]
fn staged_layer_bridge_and_through_barrels_cover_the_whole_stack() {
    for count in [4, 64] {
        let mut s = board(false, "sealed", 200_000);
        let rev = run(&mut s, "document.get", json!({}))["revision"].clone();
        run(
            &mut s,
            "board.set_stackup",
            json!({"layer_count":count,"expected_revision":rev}),
        );
        let old = run(&mut s, "document.get", json!({}));
        let layer = format!("In{}.Cu", count - 2);
        let mut plan = json!({"staged":true,"detour_layer":layer,"preview":true});
        let preview = run(&mut s, "board.autoroute", plan.clone());
        assert_eq!(preview["strategy"], "coupled_layer_detour");
        assert_eq!(preview["stage"], "differential");
        assert_eq!(old, run(&mut s, "document.get", json!({})));
        plan["preview"] = json!(false);
        let result = run(&mut s, "board.autoroute", plan);
        let objects = shape(&result);
        let vias: Vec<_> = objects.iter().filter(|o| o["type"] == "via").collect();
        assert_eq!(vias.len(), 4);
        assert!(
            vias.iter()
                .all(|via| via["layers"].as_array().unwrap().len() == count)
        );
        assert!(
            objects
                .iter()
                .any(|o| o["type"] == "track" && o["layer"] == layer)
        );
        let drc = run(&mut s, "board.drc", json!({}));
        assert_eq!(drc["valid"], true, "{drc}");
        assert_eq!(drc["unconnected_count"], 0, "{drc}");
        run(&mut s, "document.undo", json!({}));
        // An intervening layer remains an obstacle to the through barrels
        // even though the rerouted tracks do not occupy that layer.
        run(
            &mut s,
            "object.add",
            json!({"object":{"id":"reserved","type":"pad","shape":"rect",
            "net":"W","x":0,"y":0,"layer":"In1.Cu","w":30*MM,"h":5*MM}}),
        );
        let before = run(&mut s, "document.get", json!({}));
        let mut options = args(200_000, false);
        options["detour_layer"] = json!(layer);
        assert!(s.request("board.route_pair", options).is_err());
        assert_eq!(before, run(&mut s, "document.get", json!({})));
    }
}

#[test]
fn positioned_tuning_cannot_bridge_same_net_or_foreign_copper() {
    for net in ["CLK", "OTHER"] {
        let mut s = board(false, "straight", 200_000);
        run(
            &mut s,
            "object.add_many",
            json!({"objects":[
                {"id":"signal","type":"track","net":"CLK","x":-5*MM,"y":0,"x2":5*MM,"y2":0,"width":200_000,"layer":"F.Cu"},
                {"id":"obstacle","type":"pad","shape":"rect","net":net,"x":0,"y":MM,"w":2*MM,"h":MM,"layer":"F.Cu"}
            ]}),
        );
        let old = run(&mut s, "document.get", json!({}));
        let mut p = json!({"id":"signal","length":12*MM,"position_pct":50,"side":1});
        assert!(s.request("board.tune", p.clone()).is_err());
        assert_eq!(old, run(&mut s, "document.get", json!({})));
        p["side"] = json!(-1);
        run(&mut s, "board.tune", p);
        assert_eq!(
            run(&mut s, "board.drc", json!({}))["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|i| i["code"] == "COPPER_SHORT")
                .count(),
            0
        );
    }
}

fn alternating_walls(count: usize, vertical: bool) -> DesignSession {
    let mut session = board(vertical, "straight", 200_000);
    let walls = (1..count)
        .map(|i| {
            let offset = (i64::try_from(i).unwrap() - i64::try_from(count).unwrap() / 2) * 3 * MM;
            let [x, y, w, h] = if vertical {
                [0, offset, 31 * MM, MM]
            } else {
                [offset, 0, MM, 31 * MM]
            };
            let layer = if i % 2 == 1 {
                "Top Layer"
            } else {
                "Bottom Layer"
            };
            json!({"type":"pad","id":format!("wall{i}"),"shape":"rect","net":format!("X{i}"),
                "layer":layer,"x":x,"y":y,"w":w,"h":h})
        })
        .collect::<Vec<_>>();
    run(&mut session, "object.add_many", json!({"objects":walls}));
    if count > 4 {
        let mut rules = run(&mut session, "document.get", json!({}))["data"]["rules"].clone();
        rules["differential_pairs"][0]["max_uncoupled"] = json!(20 * MM);
        run(&mut session, "document.rules", json!({"rules":rules}));
    }
    session
}

fn check_transition_path(report: &Value, transitions: usize) {
    let segments = shape(report);
    for (leg, length) in report["lengths_nm"].as_array().unwrap().iter().enumerate() {
        let net = if leg == 0 {
            &segments[0]["net"]
        } else {
            &segments.last().unwrap()["net"]
        };
        let mut last = None;
        let mut distance = 0.;
        let mut vias = 0;
        for obj in segments.iter().filter(|o| o["net"] == *net) {
            let point = ["x", "y"].map(|key| obj[key].as_i64().unwrap());
            if let Some(previous) = last {
                assert_eq!(point, previous);
            }
            if obj["type"] == "via" {
                vias += 1;
                continue;
            }
            let layer = if vias % 2 == 0 {
                "Top Layer"
            } else {
                "Bottom Layer"
            };
            assert_eq!(obj["layer"], layer);
            let end = ["x2", "y2"].map(|key| obj[key].as_i64().unwrap());
            let [dx, dy] = [0, 1].map(|axis| end[axis] - point[axis]);
            assert!(dx == 0 || dy == 0 || dx.abs() == dy.abs());
            assert_ne!(point, end);
            distance += (dx as f64).hypot(dy as f64);
            last = Some(end);
        }
        assert_eq!(vias, transitions);
        assert_eq!(*length, distance.round() as i64);
    }
}

#[test]
fn multi_hop_obeys_transition_limits_and_is_transactional() {
    for (count, vertical, reverse) in [
        (4, false, false),
        (4, true, true),
        (6, false, true),
        (8, true, false),
    ] {
        let mut s = alternating_walls(count, vertical);
        let before = run(&mut s, "document.get", json!({}));
        let mut p = args(200_000, reverse);
        p["detour_layer"] = json!("B.Cu");
        assert!(s.request("board.route_pair", p.clone()).is_err());
        if count > 4 {
            p["max_transitions"] = json!(count - 2);
            assert!(s.request("board.route_pair", p.clone()).is_err());
        }
        p["max_transitions"] = json!(count);
        p["preview"] = json!(true);
        let trial = run(&mut s, "board.route_pair", p.clone());
        assert_eq!(before, run(&mut s, "document.get", json!({})));
        assert_eq!(trial["strategy"], "coupled_layer_detour");
        assert_eq!(trial["via_count"], 2 * count);
        assert_eq!(trial["transitions"], count);
        assert_eq!(trial["transition_limit"], count);
        check_transition_path(&trial, count);
        assert_eq!(trial["skew_nm"], 0);
        for i in 0..=count {
            assert_eq!(trial["layers"][i], if i % 2 == 0 { "F.Cu" } else { "B.Cu" });
        }
        p["preview"] = json!(false);
        let report = run(&mut s, "board.route_pair", p);
        assert_eq!(shape(&trial), shape(&report));
        let drc = run(&mut s, "board.drc", json!({}));
        assert_eq!(drc["unconnected_count"], 0, "{drc}");
        assert_eq!(drc["diagnostics"], json!([]), "{drc}");
        run(&mut s, "document.undo", json!({}));
        assert_eq!(
            before["data"],
            run(&mut s, "document.get", json!({}))["data"]
        );
    }
}

#[test]
fn multi_hop_validates_limits_even_before_same_layer_and_staged_routing() {
    let mut s = board(false, "straight", 200_000);
    let old = run(&mut s, "document.get", json!({}));
    let mut p = args(200_000, false);
    p["max_transitions"] = json!(4);
    assert!(s.request("board.route_pair", p.clone()).is_err());
    p["detour_layer"] = json!("B.Cu");
    for bad in [
        json!(0),
        json!(1),
        json!(3),
        json!(-2),
        json!(10),
        json!(4.1),
        json!("4"),
        Value::Null,
    ] {
        p["max_transitions"] = bad.clone();
        assert!(s.request("board.route_pair", p.clone()).is_err());
        assert!(
            s.request(
                "board.autoroute",
                json!({"staged":true,"detour_layer":"B.Cu","max_transitions":bad})
            )
            .is_err()
        );
    }
    assert_eq!(old, run(&mut s, "document.get", json!({})));
}

#[test]
fn multi_hop_staged_route_respects_each_net_budget_and_unused_foils() {
    let mut session = alternating_walls(4, false);
    let rev = run(&mut session, "document.get", json!({}))["revision"].clone();
    run(
        &mut session,
        "board.set_stackup",
        json!({"layer_count":64,"expected_revision":rev}),
    );
    let mut rules = run(&mut session, "document.get", json!({}))["data"]["rules"].clone();
    let plan = json!({"staged":true,"detour_layer":"B.Cu","max_transitions":8});
    for limit in [3, 5] {
        rules["scopes"] = json!([{"name":"via budget","priority":4,"layer":"In41.Cu","nets":["N"],"max_vias":limit}]);
        run(&mut session, "document.rules", json!({"rules":rules}));
        let old = run(&mut session, "document.get", json!({}));
        if limit < 4 {
            assert!(session.request("board.autoroute", plan.clone()).is_err());
            assert_eq!(old, run(&mut session, "document.get", json!({})));
            continue;
        }
        let report = run(&mut session, "board.autoroute", plan.clone());
        assert_eq!(report["stage"], "differential");
        assert_eq!(report["transition_limit"], 4);
        assert_eq!(report["transitions"], 4);
        let vias = shape(&report)
            .into_iter()
            .filter(|o| o["type"] == "via")
            .collect::<Vec<_>>();
        assert_eq!(vias.len(), 8);
        assert!(
            vias.iter()
                .all(|via| via["layers"].as_array().unwrap().len() == 64)
        );
        assert_eq!(
            run(&mut session, "board.drc", json!({}))["diagnostics"],
            json!([])
        );
        run(&mut session, "document.undo", json!({}));
        assert_eq!(
            old["data"],
            run(&mut session, "document.get", json!({}))["data"]
        );
    }
    // Forbid only the middle two transitions on a foil with no new tracks.
    run(
        &mut session,
        "object.add",
        json!({"object":{"id":"screen","type":"pad","layer":"In41.Cu","shape":"rect","net":"GUARD","x":0,"y":0,"w":6*MM,"h":5*MM}}),
    );
    let old = run(&mut session, "document.get", json!({}));
    assert!(session.request("board.autoroute", plan).is_err());
    assert_eq!(old, run(&mut session, "document.get", json!({})));
}

#[test]
fn multi_hop_shift_and_uncoupled_constraints() {
    let mut s = alternating_walls(4, false);
    for (id, y) in [("p2", 800_000), ("n2", 1_200_000)] {
        run(&mut s, "object.update", json!({"id":id,"changes":{"y":y}}));
    }
    let mut rules = run(&mut s, "document.get", json!({}))["data"]["rules"].clone();
    let mut p = args(200_000, false);
    p["detour_layer"] = json!("B.Cu");
    p["max_transitions"] = json!(8);
    rules["differential_pairs"][0]["max_uncoupled"] = json!(MM);
    run(&mut s, "document.rules", json!({"rules":rules}));
    let old = run(&mut s, "document.get", json!({}));
    assert!(s.request("board.route_pair", p.clone()).is_err());
    assert_eq!(old, run(&mut s, "document.get", json!({})));
    rules["differential_pairs"][0]["max_uncoupled"] = json!(10 * MM);
    run(&mut s, "document.rules", json!({"rules":rules}));
    let report = run(&mut s, "board.route_pair", p);
    assert_eq!(report["transition_limit"], 8);
    assert_eq!(report["transitions"], 4);
    check_transition_path(&report, 4);
    assert_eq!(report["skew_nm"], 0);
    assert_eq!(
        run(&mut s, "board.drc", json!({}))["diagnostics"],
        json!([])
    );
}

#[test]
fn multi_hop_prioritizes_short_leads_for_wide_connectors() {
    let mut session = alternating_walls(4, false);
    for (id, y) in [
        ("p1", -700_000),
        ("p2", -700_000),
        ("n1", 700_000),
        ("n2", 700_000),
    ] {
        run(
            &mut session,
            "object.update",
            json!({"id":id,"changes":{"y":y}}),
        );
    }
    let mut rules = run(&mut session, "document.get", json!({}))["data"]["rules"].clone();
    rules["differential_pairs"][0]["max_uncoupled"] = json!(5 * MM);
    run(&mut session, "document.rules", json!({"rules":rules}));
    let mut plan = args(200_000, false);
    plan["detour_layer"] = json!("B.Cu");
    plan["max_transitions"] = json!(4);
    let report = run(&mut session, "board.route_pair", plan);
    assert_eq!(report["transitions"], 4);
    assert_eq!(report["skew_nm"], 0);
    assert_eq!(
        run(&mut session, "board.drc", json!({}))["diagnostics"],
        json!([])
    );
}
