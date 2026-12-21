use super::*;
use crate::design::DesignSession;
use std::fs;
use tempfile::tempdir;

fn call(session: &mut DesignSession, method: &str, params: Value) -> Value {
    session
        .request(method, params)
        .unwrap_or_else(|error| panic!("{method}: {error}"))
}
fn current(session: &mut DesignSession) -> Value {
    call(session, "document.get", json!({}))
}
fn native() -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"type":"pad","id":"from","x":0,"y":0,"w":700_000,"h":700_000,"layer":"Top Layer","net":"CLK"},
            {"type":"pad","id":"to","x":6_000_000,"y":0,"w":700_000,"h":700_000,"layer":"Bottom Layer","net":"CLK"}
        ]}),
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,"clearance":100_000,"min_drill":200_000,"min_annular_ring":150_000}}),
    );
    s
}
fn plan() -> Value {
    json!({"start":"from","end":"to","layer":"Top Layer","width":200_000,
        "waypoints":[{"x":3_000_000,"y":0,"layer":"Bottom Layer"}],
        "via_diameter":600_000,"via_drill":300_000})
}

#[test]
fn branches_inherit_network_from_track_interior_and_preserve_connectivity() {
    let mut session = DesignSession::default();
    call(&mut session, "document.new", json!({"kind":"pcb"}));
    call(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"existing","x":-3_000_000,"y":0,"x2":3_000_000,"y2":0,
             "width":200_000,"layer":"Top Layer","net":"CLK"},
            {"type":"pad","id":"dest","x":0,"y":3_000_000,"w":500_000,"h":500_000,
             "layer":"Top Layer","net":"CLK"}
        ]}),
    );
    let before = current(&mut session);
    let mut args = json!({"start":{"x":0,"y":0},"end":"dest","layer":"Top Layer", "width":200_000,"preview":true});
    let preview = call(&mut session, "board.route", args.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["net"], "CLK");
    assert_eq!(current(&mut session), before);
    args["preview"] = false.into();
    let committed = call(&mut session, "board.route", args);
    assert_eq!(committed["routed"], true, "{committed}");
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(current(&mut session)["data"], before["data"]);
    let reverse = call(
        &mut session,
        "board.route",
        json!({"start":"dest","end":{"x":0,"y":0},"layer":"Top Layer", "width":200_000,"preview":true}),
    );
    assert_eq!(reverse["routed"], true, "{reverse}");
    assert_eq!(reverse["net"], "CLK");
}

#[test]
fn track_interior_anchor_respects_polyline_and_layer() {
    let track = json!({"type":"track","id":"a","x":0,"y":0,"x2":3_000_000,"y2":3_000_000,
        "pts":[[0,0],[3_000_000,0],[3_000_000,3_000_000]],"layer":"Top Layer","net":"CLK"});
    assert!(at_terminal(&track, Point::new(1_000_000, 0)));
    assert!(!at_terminal(&track, Point::new(1_000_000, 1_000_000)));
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(&mut s, "object.add", json!({"object":track}));
    let result = call(
        &mut s,
        "board.route",
        json!({"start":{"x":1_000_000,"y":0},
        "end":{"x":1_000_000,"y":2_000_000},"layer":"Bottom Layer","preview":true}),
    );
    assert_eq!(result["routed"], false, "{result}");
    assert_eq!(result["diagnostics"][0]["code"], "LAYER_MISMATCH");
}

#[test]
fn multilayer_route_preview_commit_undo_redo_and_native_save_are_one_transaction() {
    let mut session = native();
    let before = current(&mut session);
    let mut params = plan();
    params["preview"] = true.into();
    let preview = call(&mut session, "board.route", params.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["document_id"], before["id"]);
    assert_eq!(preview["revision"], before["revision"]);
    assert_eq!(preview["end_layer"], "Bottom Layer");
    assert_eq!(preview["committed"], false);
    assert_eq!(current(&mut session), before);
    let segments = preview["segments"].as_array().unwrap();
    assert_eq!(segments.len(), 3);
    assert_eq!(segments.iter().filter(|o| o["type"] == "via").count(), 1);
    assert!(segments.iter().all(|o| o["net"] == "CLK"));
    let via = segments.iter().find(|o| o["type"] == "via").unwrap();
    assert_eq!(via["layers"], json!(["Top Layer", "Bottom Layer"]));
    params["preview"] = false.into();
    let committed = call(&mut session, "board.route", params);
    assert_eq!(committed["segments"], preview["segments"]);
    assert_eq!(
        committed["revision"].as_u64(),
        Some(before["revision"].as_u64().unwrap() + 1)
    );
    let after = current(&mut session);
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(current(&mut session)["data"], before["data"]);
    call(&mut session, "document.redo", json!({}));
    assert_eq!(current(&mut session)["data"], after["data"]);
    let directory = tempdir().unwrap();
    let path = directory.path().join("Route.PcbDoc");
    call(&mut session, "document.save_as", json!({"path":path}));
    let mut reopened = DesignSession::default();
    call(&mut reopened, "document.open", json!({"path":path}));
    assert_eq!(current(&mut reopened)["data"], after["data"]);
}

#[test]
fn cross_layer_failures_never_publish_partial_tracks_or_a_via() {
    let mut session = native();
    let before = current(&mut session);
    for edits in [
        json!({"via_drill":100_000}),
        json!({"via_diameter":500_000}),
        json!({"via_diameter":300_000}),
        json!({"waypoints":[{"x":3_000_000,"y":0,"layer":"In2.Cu"}]}),
    ] {
        let mut args = plan();
        args.as_object_mut()
            .unwrap()
            .extend(edits.as_object().unwrap().clone());
        assert_eq!(call(&mut session, "board.route", args)["routed"], false);
        assert_eq!(current(&mut session), before);
    }
    call(
        &mut session,
        "object.add",
        json!({"object":{
            "id":"via-obstacle","type":"via","x":3_000_000,"y":400_000,
            "diameter":300_000,"drill":100_000,"net":"GND"
        }}),
    );
    let before = current(&mut session);
    let blocked = call(&mut session, "board.route", plan());
    assert_eq!(blocked["routed"], false);
    assert!(
        blocked["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["related_id"] == "via-obstacle")
    );
    assert_eq!(current(&mut session), before);
    call(&mut session, "object.remove", json!({"id":"via-obstacle"}));
    call(
        &mut session,
        "object.add",
        json!({"object":{
            "id":"bottom-wall","type":"track","x":4_500_000,"y":-1_000_000,"x2":4_500_000,"y2":1_000_000,
            "width":300_000,"net":"GND","layer":"Bottom Layer"
        }}),
    );
    let before = current(&mut session);
    assert_eq!(call(&mut session, "board.route", plan())["routed"], false);
    assert_eq!(current(&mut session), before);
}

#[test]
fn through_via_can_start_or_end_a_route_without_zero_length_segments() {
    for at_start in [false, true] {
        let mut session = native();
        let mut args = plan();
        if at_start {
            args["waypoints"] = json!([{"x":0,"y":0,"layer":"Bottom Layer"}]);
        } else {
            args["end"] = json!({"x":3_000_000,"y":0});
        }
        let result = call(&mut session, "board.route", args);
        assert_eq!(result["routed"], true, "{result}");
        assert_eq!(result["segments"].as_array().unwrap().len(), 2);
        // Ending on the via halfway to the destination intentionally leaves
        // the second pad unrouted. Full document validation now includes it.
        let report = call(&mut session, "document.validate", json!({}));
        assert_eq!(report["valid"], at_start, "{report}");
        assert_eq!(report["unconnected_count"], usize::from(!at_start));
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .all(|d| d["severity"] != "error" || d["code"] == "UNROUTED"),
            "{report}"
        );
    }
    let mut session = native();
    let before = current(&mut session);
    let zero = call(
        &mut session,
        "board.route",
        json!({"start":"from","end":"from"}),
    );
    assert_eq!(zero["diagnostics"][0]["code"], "ZERO_LENGTH");
    assert_eq!(current(&mut session), before);
}

#[test]
fn a_multilayer_smd_pad_or_blind_via_does_not_replace_a_through_connection() {
    let mut session = native();
    call(
        &mut session,
        "object.add",
        json!({"object": {
            "type":"pad","id":"dual-smd","x":3_000_000,"y":0,"w":700_000,"h":700_000,
            "layers":["Top Layer","Bottom Layer"],"net":"CLK","plated":false
        }}),
    );
    let before = current(&mut session);
    let report = call(&mut session, "board.route", plan());
    assert_eq!(report["committed"], true, "{report}");
    assert_eq!(
        report["segments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["type"] == "via")
            .count(),
        1
    );
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(current(&mut session)["data"], before["data"]);

    let blind = json!({"type":"via","layer":"Top Layer","end_layer":"In1.Cu"});
    assert!(on_layer(&blind, "F.Cu"));
    assert!(on_layer(&blind, "In1.Cu"));
    assert!(!on_layer(&blind, "B.Cu"));
}

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator pcbnew)
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
 (net 0 "") (net 1 "CLK")
 (footprint "Front" (layer "F.Cu") (at 0 0) (uuid 77220000-0000-4000-8000-000000000001)
  (pad "1" smd rect (at 0 0) (size .7 .7) (layers "F.Cu") (net 1 "CLK") (uuid 77220000-0000-4000-8000-000000000002)))
 (footprint "Back" (layer "B.Cu") (at 6 0) (uuid 77220000-0000-4000-8000-000000000003)
  (pad "1" smd rect (at 0 0) (size .7 .7) (layers "B.Cu") (net 1 "CLK") (uuid 77220000-0000-4000-8000-000000000004)))
 (unknown_future_field "preserve these exact bytes")
)"#;

#[test]
fn kicad_multilayer_route_round_trips_via_and_tracks_without_rewriting_untouched_source() {
    let dir = tempdir().unwrap();
    let original = dir.path().join("Source.kicad_pcb");
    let saved = dir.path().join("Routed.kicad_pcb");
    fs::write(&original, BOARD).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":original}));
    let before = current(&mut session);
    let params = json!({"start":"77220000-0000-4000-8000-000000000002","end":"77220000-0000-4000-8000-000000000004",
        "layer":"F.Cu","waypoints":[{"x":3_000_000,"y":0,"layer":"B.Cu"}],"width":200_000});
    let result = call(&mut session, "board.route", params);
    assert_eq!(result["committed"], true, "{result}");
    let after = current(&mut session);
    let via = after["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["type"] == "via")
        .unwrap();
    assert_eq!(via["layers"], json!(["F.Cu", "B.Cu"]));
    assert_eq!(via["net"], "CLK");
    assert_eq!(via["x"], 3_000_000);
    assert_eq!(via["diameter"], 600_000);
    assert_eq!(via["drill"], 300_000);
    assert_eq!(fs::read_to_string(&original).unwrap(), BOARD);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(current(&mut session)["data"], before["data"]);
    call(&mut session, "document.redo", json!({}));
    assert_eq!(current(&mut session)["data"], after["data"]);
    call(&mut session, "document.save_as", json!({"path":saved}));
    let source = fs::read_to_string(&saved).unwrap();
    assert!(source.contains("(unknown_future_field \"preserve these exact bytes\")"));
    assert!(source.contains("(via (at 3 0) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\")"));
    let mut reopened = DesignSession::default();
    call(&mut reopened, "document.open", json!({"path":saved}));
    assert_eq!(
        current(&mut reopened)["data"]["objects"],
        after["data"]["objects"]
    );
    call(&mut reopened, "object.remove", json!({"id":via["id"]}));
    assert!(
        current(&mut reopened)["data"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["type"] != "via")
    );
}

#[test]
fn via_rules_reject_invalid_settings_and_report_invalid_existing_vias() {
    let mut session = native();
    let before = current(&mut session);
    for field in ["min_via_diameter", "min_annular_ring"] {
        for invalid in [json!(-1), json!(1.5), json!("600000")] {
            assert!(
                session
                    .request("document.rules", json!({"rules":{field:invalid}}))
                    .is_err()
            );
            assert_eq!(current(&mut session), before);
        }
    }
    call(
        &mut session,
        "document.rules",
        json!({"rules":{"min_via_diameter":700_000,"min_annular_ring":200_000}}),
    );
    call(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"id":"narrow","type":"via","x":10_000_000,"y":0,"diameter":600_000,"drill":300_000},
            {"id":"zero-drill","type":"via","x":12_000_000,"y":0,"diameter":800_000,"drill":0}
        ]}),
    );
    let report = call(&mut session, "document.validate", json!({}));
    assert_eq!(report["valid"], false);
    let issues = report["diagnostics"].as_array().unwrap();
    for (id, code) in [
        ("narrow", "VIA_ANNULUS"),
        ("narrow", "MIN_VIA_DIAMETER"),
        ("zero-drill", "MIN_DRILL"),
    ] {
        assert!(
            issues
                .iter()
                .any(|d| d["object_id"] == id && d["code"] == code),
            "{report}"
        );
    }
}

#[test]
fn kicad_inner_layer_transitions_survive_preview_save_and_reload() {
    let dir = tempdir().unwrap();
    let original = dir.path().join("Source.kicad_pcb");
    let saved = dir.path().join("Routed.kicad_pcb");
    let input = BOARD.replace("20241229", "20260206").replace(
        r#"(31 "B.Cu" signal)"#,
        r#"(4 "In1.Cu" signal) (6 "In2.Cu" signal) (2 "B.Cu" signal)"#,
    );
    fs::write(&original, &input).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":original}));
    let before = current(&mut session);
    let mut params = json!({"start":"77220000-0000-4000-8000-000000000002","end":"77220000-0000-4000-8000-000000000004",
        "layer":"F.Cu","waypoints":[
            {"x":1_500_000,"y":0,"layer":"In1.Cu","via_type":"blind"},
            {"x":3_000_000,"y":0,"layer":"In2.Cu","via_type":"buried"},
            {"x":4_500_000,"y":0,"layer":"B.Cu","via_type":"micro"}],"width":200_000,"preview":true});
    let preview = call(&mut session, "board.route", params.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(current(&mut session), before);
    params["preview"] = json!(false);
    let result = call(&mut session, "board.route", params);
    assert_eq!(result["committed"], true, "{result}");
    let after = current(&mut session);
    call(&mut session, "document.save_as", json!({"path":saved}));
    let source = fs::read_to_string(&saved).unwrap();
    assert!(source.contains(r#"(unknown_future_field "preserve these exact bytes")"#));
    for kind in ["blind", "buried", "micro"] {
        assert!(source.contains(&format!("(via {kind} (at ")));
        assert!(
            after["data"]["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["via_type"] == kind)
        );
    }
    let mut reopened = DesignSession::default();
    call(&mut reopened, "document.open", json!({"path":saved}));
    assert_eq!(
        current(&mut reopened)["data"]["objects"],
        after["data"]["objects"]
    );
}
