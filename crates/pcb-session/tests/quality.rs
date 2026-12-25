#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, m: &str, args: Value) -> Value {
    s.request(m, args).unwrap_or_else(|e| panic!("{m} {e}"))
}

fn board(objects: &[Value]) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":20_000_000}),
    );
    call(&mut s, "object.add_many", json!({"objects":objects}));
    s
}
fn trace(id: &str, start: [i64; 2], end: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","layer":"Top Layer","net":"BUS","x":start[0],"y":start[1],"x2":end[0],"y2":end[1],"width":200_000})
}
fn via(id: &str, x: i64) -> Value {
    json!({"id":id,"type":"via","net":"BUS","layer":"Top Layer","end_layer":"Bottom Layer","x":x,"y":0,"diameter":450_000,"drill":200_000})
}
fn diagnostics(v: &Value, code: &str) -> usize {
    v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == code)
        .count()
}

#[test]
fn reversed_coverage_lengths_and_transactional_cleanup() {
    let mut bottom = trace("bottom", [500_000, 0], [0, 0]);
    bottom["layer"] = json!("Bottom Layer");
    let mut s = board(&[
        trace("a", [0, 0], [1_000_000, 0]),
        trace("b", [2_000_000, 0], [500_000, 0]),
        bottom,
    ]);
    let before = call(&mut s, "document.get", json!({}));
    assert_eq!(
        call(&mut s, "board.analysis", json!({}))["nets"][0]["length_nm"],
        2_500_000.0
    );
    let preview = call(&mut s, "board.cleanup", json!({"preview":true}));
    assert_eq!(preview["committed"], false);
    assert_eq!(preview["removed_tracks"], 1);
    assert_eq!(preview["merged_tracks"], 1);
    assert_eq!(preview["before_diagnostics"][0]["code"], "TRACK_OVERLAP");
    assert_eq!(preview["before_diagnostics"][0]["actual_nm"], 500_000);
    assert_eq!(
        preview["before_diagnostics"][0]["object_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(call(&mut s, "document.get", json!({})), before);
    for ns in [json!([]), json!(["OTHER"])] {
        assert_eq!(
            call(&mut s, "board.cleanup", json!({"nets":ns}))["committed"],
            false
        );
    }
    assert!(s.request("board.cleanup", json!({"nets":"BUS"})).is_err());
    let result = call(&mut s, "board.cleanup", json!({"nets":["BUS"]}));
    assert_eq!(result["changed_ids"], json!(["a"]));
    assert_eq!(result["removed_ids"], preview["removed_ids"]);
    assert_eq!(result["diagnostics"], json!([]));
    assert_eq!(call(&mut s, "board.cleanup", json!({}))["committed"], false);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(
        call(&mut s, "document.get", json!({}))["data"],
        before["data"]
    );
}

#[test]
fn optional_spacing_and_angle_reports_exclude_touching_and_cross_layer_tracks() {
    let mut bottom = trace("bottom", [0, 280_000], [2_000_000, 2_280_000]);
    bottom["layer"] = json!("Bottom Layer");
    let mut s = board(&[
        trace("a", [0, 0], [2_000_000, 2_000_000]),
        trace("b", [0, 300_000], [2_000_000, 2_300_000]),
        trace("c", [0, 0], [80_000, 0]),
        bottom,
    ]);
    assert_eq!(
        diagnostics(&call(&mut s, "board.drc", json!({})), "SAME_NET_CLEARANCE"),
        0
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"same_net_clearance":127_000,"min_segment_length":100_000,"avoid_acute_angles":true}}),
    );
    let d = call(&mut s, "board.drc", json!({}));
    for code in ["SHORT_SEGMENT", "SAME_NET_CLEARANCE", "ACUTE_ANGLE"] {
        assert_eq!(diagnostics(&d, code), 1, "{d}");
        assert_eq!(d["routing_quality"]["by_code"][code], 1);
    }
    assert_eq!(d["routing_quality"]["passed"], false);
    assert!(
        d["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["actual_nm"] == 12_132)
    );
    assert_eq!(call(&mut s, "board.cleanup", json!({}))["committed"], false);
}

#[test]
fn protect_locked_geometry_and_junctions() {
    let mut fixed = trace("fixed", [0, 0], [1_000_000, 0]);
    fixed["locked"] = json!(true);
    let mut s = board(&[
        fixed.clone(),
        trace("b", [1_000_000, 0], [0, 0]),
        trace("c", [1_000_000, 0], [2_000_000, 0]),
        trace("d", [2_000_000, 0], [3_000_000, 0]),
        trace("branch", [2_000_000, 0], [2_000_000, 1_000_000]),
    ]);
    let report = call(&mut s, "board.cleanup", json!({}));
    assert_eq!(report["removed_ids"], json!(["b"]));
    assert_eq!(report["changed_ids"], json!([]));
    let state = call(&mut s, "document.get", json!({}));
    assert!(
        state["data"]["objects"]
            .as_array()
            .unwrap()
            .contains(&fixed)
    );
}

#[test]
fn redundant_via_pair_preserves_the_useful_return() {
    let mut bottom = trace("bottom", [0, 0], [2_000_000, 0]);
    bottom["layer"] = json!("Bottom Layer");
    let mut s = board(&[
        trace("lead", [-1_000_000, 0], [0, 0]),
        trace("extra", [0, 0], [600_000, 0]),
        bottom,
        via("useful", 0),
        via("spare", 600_000),
    ]);
    assert_eq!(
        diagnostics(&call(&mut s, "board.drc", json!({})), "VIA_LOOP"),
        1
    );
    let result = call(&mut s, "board.cleanup", json!({}));
    assert_eq!(result["removed_vias"], 1, "{result}");
    assert_eq!(result["removed_ids"], json!(["extra", "spare"]));
    assert_eq!(
        call(&mut s, "board.connectivity", json!({}))["fully_connected"],
        true
    );
}

#[test]
fn connected_board_with_a_warning_stays_in_repair_until_rechecked() {
    let mut other = trace("good", [0, 1_000_000], [2_000_000, 1_000_000]);
    other["net"] = json!("OK");
    let mut s = board(&[
        trace("short", [0, 0], [80_000, 0]),
        other,
        json!({"type":"pad","id":"a","net":"OK","x":0,"y":1_000_000,"w":400_000,"h":400_000,"layer":"F.Cu"}),
        json!({"type":"pad","id":"b","net":"OK","x":2_000_000,"y":1_000_000,"w":400_000,"h":400_000,"layer":"F.Cu"}),
    ]);
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_segment_length":100_000}}),
    );
    let drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
    let quality = &drc["routing_quality"];
    assert_eq!(quality["fully_connected"], true);
    assert_eq!(quality["status"], "HOLD");
    assert_eq!(quality["by_code"], json!({"SHORT_SEGMENT":1}));
    let plan = call(&mut s, "board.routing_plan", json!({}));
    assert_eq!(plan["next"], "repair");
    let audit = call(&mut s, "board.routing_audit", json!({"net":"OK"}));
    assert_eq!(audit["nets"][0]["status"], "passed");
    for report in [plan, audit] {
        assert_eq!(report["valid"], false);
        assert_eq!(report["routing_quality"], *quality);
    }
    let trial = call(
        &mut s,
        "board.routing_plan",
        json!({"rules":{
            "min_segment_length":100_000, "routing_quality":{"warnings":"error"}
        }}),
    );
    assert_eq!(trial["routing_quality"]["promoted"], 1);
    let issue = &trial["diagnostics"][0];
    assert_eq!(issue["severity"], "error");
    assert_eq!(issue["original_severity"], "warning");
    assert_eq!(issue["object_id"], "short");
    assert_eq!(issue["locations_nm"], drc["diagnostics"][0]["locations_nm"]);
    assert_eq!(call(&mut s, "board.drc", json!({})), drc);
    call(
        &mut s,
        "object.update",
        json!({"id":"short","changes":{"x2":200_000}}),
    );
    let clean = call(&mut s, "board.routing_audit", json!({}));
    assert_eq!(clean["valid"], true);
    assert_eq!(clean["routing_quality"]["status"], "PASS");
    assert_eq!(clean["routing_quality"]["by_code"], json!({}));
}

#[test]
fn routing_policy_rejects_unknown_fields_and_cannot_disable_sign_off() {
    let mut s = board(&[trace("t", [0, 0], [2_000_000, 0])]);
    for settings in [
        json!(null),
        json!({}),
        json!({"warnings":false}),
        json!({"warnings":"ignore"}),
        json!({"warnings":"hold","waivers":["SHORT_SEGMENT"]}),
    ] {
        assert!(
            s.request(
                "document.rules",
                json!({"rules":{"routing_quality":settings}})
            )
            .is_err()
        );
    }
    let preset: Value = serde_json::from_str(include_str!("../../../rules/default.json")).unwrap();
    let plan = call(
        &mut s,
        "board.routing_plan",
        json!({"rules":preset["rules"],"template":"mcu"}),
    );
    assert_eq!(plan["rules"]["routing_quality"], json!({"warnings":"hold"}));
}
