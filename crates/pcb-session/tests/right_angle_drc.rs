#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn setup(objects: Vec<Value>, enabled: bool) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":40_000_000,"h":40_000_000}),
    );
    let rules = if enabled {
        json!({"avoid_right_angles":true})
    } else {
        json!({})
    };
    call(&mut s, "document.rules", json!({"rules":rules}));
    let mut params = json!({});
    params["objects"] = Value::Array(objects);
    call(&mut s, "object.add_many", params);
    s
}
fn track(id: &str, net: &str, layer: &str, a: [i64; 2], b: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","net":net,"layer":layer,"width":200_000,
        "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]})
}
fn right(s: &mut DesignSession) -> Vec<Value> {
    call(s, "board.drc", json!({}))["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["code"] == "RIGHT_ANGLE")
        .cloned()
        .collect()
}
fn bend() -> Vec<Value> {
    vec![
        track("a", "N", "Top Layer", [-2_000_000, 0], [0, 0]),
        track("b", "N", "F.Cu", [0, 2_000_000], [0, 0]),
    ]
}
#[test]
fn rule_is_opt_in_and_reports_location_and_objects() {
    let mut s = setup(bend(), false);
    assert!(right(&mut s).is_empty());
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"avoid_right_angles":true}}),
    );
    let result = call(&mut s, "board.drc", json!({}));
    assert_eq!(result["valid"], false);
    let issues: Vec<_> = result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|v| v["code"] == "RIGHT_ANGLE")
        .collect();
    assert_eq!(issues.len(), 1, "{result}");
    let d = issues[0];
    assert_eq!(d["severity"], "error");
    assert_eq!(d["net"], "N");
    assert_eq!(d["layer"], "F.Cu");
    assert_eq!(d["corner_nm"], json!([0, 0]));
    assert_eq!(d["object_id"], "a");
    assert_eq!(d["related_id"], "b");
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"avoid_right_angles":false}}),
    );
    assert!(right(&mut s).is_empty());
    assert!(
        s.request(
            "document.rules",
            json!({"rules":{"avoid_right_angles":"true"}})
        )
        .is_err()
    );
}
#[test]
fn detects_diagonal_and_polyline_bends_but_not_45_degree_turns() {
    let mut s = setup(
        vec![
            track("a", "A", "F.Cu", [-2_000_000, -2_000_000], [0, 0]),
            track("b", "A", "F.Cu", [2_000_000, -2_000_000], [0, 0]),
            json!({"id":"poly","type":"track","net":"P","layer":"B.Cu","width":200_000,
          "x":-2_000_000,"y":5_000_000,"x2":0,"y2":7_000_000,
          "pts":[[-2_000_000,5_000_000],[0,5_000_000],[0,7_000_000]]}),
            track("c", "C", "F.Cu", [-2_000_000, -6_000_000], [0, -6_000_000]),
            track("d", "C", "F.Cu", [0, -6_000_000], [2_000_000, -4_000_000]),
        ],
        true,
    );
    let r = right(&mut s);
    assert_eq!(r.len(), 2, "{r:?}");
    assert!(
        r.iter()
            .any(|v| v["net"] == "A" && v["corner_nm"] == json!([0, 0]))
    );
    assert!(
        r.iter()
            .any(|v| v["net"] == "P" && v["corner_nm"] == json!([0, 5_000_000]))
    );
}
#[test]
fn ignores_junctions_and_terminal_contacts() {
    for extra in [
        track("branch", "N", "F.Cu", [0, 0], [2_000_000, 0]),
        track("interior", "N", "F.Cu", [-1_000_000, 0], [1_000_000, 0]),
        json!({"id":"p","type":"pad","net":"N","layer":"F.Cu","shape":"rect",
            "x":100_000,"y":100_000,"w":600_000,"h":600_000}),
        json!({"id":"v","type":"via","net":"N","layer":"F.Cu","end_layer":"B.Cu",
            "x":0,"y":0,"diameter":600_000,"drill":300_000}),
    ] {
        let mut tracks = bend();
        tracks.push(extra);
        let mut s = setup(tracks, true);
        assert!(right(&mut s).is_empty());
    }
}
#[test]
fn ignores_cross_layer_and_cross_net_contacts() {
    for other in [
        track("b", "N", "B.Cu", [0, 0], [0, 2_000_000]),
        track("b", "OTHER", "F.Cu", [0, 0], [0, 2_000_000]),
    ] {
        let mut s = setup(
            vec![track("a", "N", "F.Cu", [-2_000_000, 0], [0, 0]), other],
            true,
        );
        assert!(right(&mut s).is_empty());
    }
}
