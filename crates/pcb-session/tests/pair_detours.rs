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
