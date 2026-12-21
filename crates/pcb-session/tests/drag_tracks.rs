#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::fs;

fn call(session: &mut DesignSession, method: &str, params: Value) -> Value {
    session
        .request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn snapshot(session: &mut DesignSession) -> Value {
    call(session, "document.get", json!({}))
}

fn object<'a>(snapshot: &'a Value, id: &str) -> &'a Value {
    snapshot["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == id)
        .unwrap()
}

const TRACK_A: &str = "30000000-0000-4000-8000-000000000009";
const TRACK_B: &str = "30000000-0000-4000-8000-000000000010";

// The new position of A overlaps B, while B's two fixed terminals and both
// original terminals of A remain outside the destination copper.
const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator pcbnew)
    (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
    (net 0 "") (net 1 "A") (net 2 "B")
    (footprint "Terminals" (layer "F.Cu") (at 0 0) (uuid 30000000-0000-4000-8000-000000000001)
        (pad "1" smd rect (at -3 0) (size .4 .4) (layers "F.Cu") (net 1 "A") (uuid 30000000-0000-4000-8000-000000000002))
        (pad "2" smd rect (at 3 0) (size .4 .4) (layers "F.Cu") (net 1 "A") (uuid 30000000-0000-4000-8000-000000000003))
        (pad "3" smd rect (at -5 -1) (size .4 .4) (layers "F.Cu") (net 2 "B") (uuid 30000000-0000-4000-8000-000000000004))
        (pad "4" smd rect (at 5 -1) (size .4 .4) (layers "F.Cu") (net 2 "B") (uuid 30000000-0000-4000-8000-000000000005)))
    (segment (start -3 0) (end 3 0) (width .2) (layer "F.Cu") (net 1) (uuid 30000000-0000-4000-8000-000000000009))
    (segment (start -5 -1) (end 5 -1) (width .2) (layer "F.Cu") (net 2) (uuid 30000000-0000-4000-8000-000000000010))
    (gr_rect (start -8 -4) (end 8 4) (stroke (width .05) (type solid)) (fill none) (layer "Edge.Cuts"))
    (unknown_future_field "preserve these exact bytes"))"#;

#[test]
fn detached_drag_preview_keeps_its_revision_without_blocking_new_edits() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("Source.kicad_pcb");
    fs::write(&original, BOARD).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":original}));
    let before = snapshot(&mut session);
    let params = json!({"document_id":before["id"],"expected_revision":before["revision"],
        "ids":[TRACK_A],"dx":0,"dy":1_000_000,"style":"orthogonal","preview":true});
    let expected = call(&mut session, "board.drag_tracks", params.clone());
    assert_eq!(expected["routed"], true);
    let sequence = session.workspace()["sequence"].as_u64().unwrap();
    let preview = session.prepare_drag_preview(params.clone()).unwrap();
    assert_eq!(session.workspace()["sequence"], sequence + 1);

    let mut release = params.clone();
    release["preview"] = json!(false);
    assert!(session.prepare_drag_preview(release.clone()).is_err());
    let applied = call(&mut session, "board.drag_tracks", release.clone());
    assert_eq!(applied["committed"], true);
    let after = snapshot(&mut session);
    let late = std::thread::spawn(move || preview.run())
        .join()
        .unwrap()
        .unwrap();
    assert_eq!(late, expected);
    assert!(session.prepare_drag_preview(params).is_err());
    assert!(session.request("board.drag_tracks", release).is_err());
    assert_eq!(snapshot(&mut session), after);
}

#[test]
fn dragging_an_existing_kicad_track_shoves_its_neighbor_and_keeps_both_nets_connected() {
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("Source.kicad_pcb");
    let saved = dir.path().join("Dragged.kicad_pcb");
    fs::write(&original, BOARD).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":original}));
    let before = snapshot(&mut session);
    let mut params = json!({"ids":[TRACK_A],"dx":0,"dy":1_000_000,"style":"orthogonal",
        "expected_revision":before["revision"],"preview":true});
    let preview = call(&mut session, "board.drag_tracks", params.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["committed"], false);
    assert!(
        preview["moved_objects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["id"] == TRACK_B)
    );
    assert_eq!(snapshot(&mut session), before);

    params["preview"] = json!(false);
    let applied = call(&mut session, "board.drag_tracks", params.clone());
    assert_eq!(applied["committed"], true, "{applied}");
    for key in ["segments", "moved_objects"] {
        assert_eq!(applied[key], preview[key]);
    }
    let after = snapshot(&mut session);
    assert_eq!(
        after["revision"].as_u64(),
        Some(before["revision"].as_u64().unwrap() + 1)
    );
    let moved = object(&after, TRACK_A);
    assert_eq!(
        [&moved["x"], &moved["x2"]],
        [
            &object(&before, TRACK_A)["x"],
            &object(&before, TRACK_A)["x2"]
        ]
    );
    assert_eq!(moved["y"], 1_000_000);
    assert_eq!(moved["y2"], 1_000_000);
    assert_ne!(object(&after, TRACK_B), object(&before, TRACK_B));
    for pad in before["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "pad")
    {
        assert_eq!(object(&after, pad["id"].as_str().unwrap()), pad);
    }
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
    assert!(
        session.request("board.drag_tracks", params).is_err(),
        "A stale release may not reapply a drag"
    );
    assert_eq!(snapshot(&mut session), after);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], before["data"]);
    call(&mut session, "document.redo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], after["data"]);
    call(&mut session, "document.save_as", json!({"path":saved}));
    assert!(
        fs::read_to_string(&saved)
            .unwrap()
            .contains("(unknown_future_field \"preserve these exact bytes\")")
    );
    assert_eq!(fs::read_to_string(&original).unwrap(), BOARD);
    let mut reopened = DesignSession::default();
    call(&mut reopened, "document.open", json!({"path":saved}));
    assert_eq!(
        snapshot(&mut reopened)["data"]["objects"],
        after["data"]["objects"]
    );
    assert_eq!(
        call(&mut reopened, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
}

#[test]
fn a_short_free_parallel_neighbor_can_yield_when_neither_end_is_anchored() {
    let mut session = DesignSession::default();
    call(&mut session, "document.new", json!({"kind":"pcb"}));
    call(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"long","net":"A","layer":"Top Layer","width":200_000,"x":-4_000_000,"y":0,"x2":4_000_000,"y2":0},
            {"type":"track","id":"short","net":"B","layer":"Top Layer","width":200_000,"x":-2_000_000,"y":1_000_000,"x2":2_000_000,"y2":1_000_000}
        ]}),
    );
    let before = snapshot(&mut session);
    // A single pointer move crosses the old neighbor completely. The final
    // position alone is initially clear, but the traces must not swap sides.
    let params = json!({"ids":["long"],"dx":0,"dy":2_000_000});
    let applied = call(&mut session, "board.drag_tracks", params.clone());
    assert_eq!(applied["committed"], true, "{applied}");
    let after = snapshot(&mut session);
    assert_ne!(object(&before, "short"), object(&after, "short"));
    assert_eq!(object(&after, "long")["y"], 2_000_000);
    let neighbor = object(&after, "short");
    assert!(
        neighbor["y"].as_i64().unwrap() > 2_000_000 && neighbor["y2"].as_i64().unwrap() > 2_000_000,
        "The parallel neighbor must stay on the leading side: {neighbor}"
    );
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
    call(&mut session, "document.undo", json!({}));
    call(
        &mut session,
        "object.update_many",
        json!({"updates":[{"id":"short","changes":{"locked":true}}]}),
    );
    let locked = snapshot(&mut session);
    let rejected = call(&mut session, "board.drag_tracks", params);
    assert_eq!(rejected["routed"], false, "{rejected}");
    assert_eq!(snapshot(&mut session), locked);
}

#[test]
fn dragging_an_endpoint_keeps_its_adjoining_track_connected() {
    let mut session = DesignSession::default();
    call(&mut session, "document.new", json!({"kind":"pcb"}));
    call(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"lead","net":"CLK","layer":"Top Layer","width":200_000,"x":0,"y":0,"x2":3_000_000,"y2":0},
            {"type":"track","id":"tail","net":"CLK","layer":"Top Layer","width":200_000,"x":3_000_000,"y":0,"x2":6_000_000,"y2":0}
        ]}),
    );
    let before = snapshot(&mut session);
    let moved = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":["lead"],"handle":"end","dx":0,"dy":1_000_000}),
    );
    assert_eq!(moved["committed"], true, "{moved}");
    let after = snapshot(&mut session);
    let lead = object(&after, "lead");
    assert_eq!(lead["x"], 0);
    assert_eq!(lead["y"], 0);
    assert_eq!(lead["x2"], 3_000_000);
    assert_eq!(lead["y2"], 1_000_000);
    assert_eq!(object(&after, "tail")["x2"], 6_000_000);
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], before["data"]);
}

// Rounded parallel traces beside a power via, using independent fixture geometry.
const ROUNDED_PAIR: &str = r#"(kicad_pcb (version 20241229) (generator pcbnew)
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "D-") (net 2 "D+") (net 3 "VCC")
  (footprint "Terminals" (layer "F.Cu") (at 0 0) (uuid 60000000-0000-4000-8000-000000000010)
    (pad "1" smd rect (at 0 -.5) (size .12 .12) (layers "F.Cu") (net 1 "D-") (uuid 60000000-0000-4000-8000-000000000011))
    (pad "2" smd rect (at 0 .5) (size .12 .12) (layers "F.Cu") (net 1 "D-") (uuid 60000000-0000-4000-8000-000000000012))
    (pad "3" smd rect (at .13 -1.2) (size .12 .12) (layers "F.Cu") (net 2 "D+") (uuid 60000000-0000-4000-8000-000000000013))
    (pad "4" smd rect (at .13 1.2) (size .12 .12) (layers "F.Cu") (net 2 "D+") (uuid 60000000-0000-4000-8000-000000000014)))
  (segment (start 0 -.5) (end .25 -.5) (width .15) (layer "F.Cu") (net 1) (uuid 60000000-0000-4000-8000-000000000001))
  (segment (start .25 -.5) (end .25 .5) (width .15) (layer "F.Cu") (net 1) (uuid 60000000-0000-4000-8000-000000000002))
  (segment (start .25 .5) (end 0 .5) (width .15) (layer "F.Cu") (net 1) (uuid 60000000-0000-4000-8000-000000000003))
  (segment (start .13 -1.2) (end -.18 -.89) (width .15) (layer "F.Cu") (net 2) (uuid 60000000-0000-4000-8000-000000000004))
  (arc (start -.18 -.89) (mid -.267 -.755) (end -.30 -.60) (width .15) (layer "F.Cu") (net 2) (uuid 60000000-0000-4000-8000-000000000005))
  (segment (start -.30 -.60) (end -.30 .60) (width .15) (layer "F.Cu") (net 2) (uuid 60000000-0000-4000-8000-000000000006))
  (arc (start -.30 .60) (mid -.267 .755) (end -.18 .89) (width .15) (layer "F.Cu") (net 2) (uuid 60000000-0000-4000-8000-000000000007))
  (segment (start -.18 .89) (end .13 1.2) (width .15) (layer "F.Cu") (net 2) (uuid 60000000-0000-4000-8000-000000000008))
  (via (at .70 -.52) (size .60) (drill .30) (layers "F.Cu" "B.Cu") (net 3) (uuid 60000000-0000-4000-8000-000000000009))
  (segment (start .70 -.52) (end .70 .8) (width .50) (layer "F.Cu") (net 3) (uuid 60000000-0000-4000-8000-000000000015)))"#;
const SIGNAL: &str = "60000000-0000-4000-8000-000000000002";
const TOP_LINK: &str = "60000000-0000-4000-8000-000000000001";
const BOTTOM_LINK: &str = "60000000-0000-4000-8000-000000000003";
const POWER_VIA: &str = "60000000-0000-4000-8000-000000000009";

fn rounded_pair(dir: &std::path::Path) -> DesignSession {
    let path = dir.join("RoundedPair.kicad_pcb");
    fs::write(&path, ROUNDED_PAIR).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":path}));
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    session
}

#[test]
fn dragging_against_a_via_stops_at_a_valid_preview_and_commits_that_same_delta() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = rounded_pair(dir.path());
    let before = snapshot(&mut session);
    let request = json!({"ids":[SIGNAL], "dx":250_000,"dy":0});
    let strict = call(&mut session, "board.drag_tracks", request.clone());
    assert_eq!(strict["routed"], false, "{strict}");
    let mut interactive = request;
    interactive["preview"] = json!(true);
    interactive["allow_partial"] = json!(true);
    let preview = call(&mut session, "board.drag_tracks", interactive);
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["limited"], true, "{preview}");
    assert_eq!(preview["committed"], false);
    assert!(
        preview["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["object_id"] == POWER_VIA),
        "{preview}"
    );
    assert_eq!(snapshot(&mut session), before);
    let dx = preview["applied_delta"]["dx"].as_i64().unwrap();
    // Leave room for the two projected copper outlines at tangency. KiCad
    // can classify a sub-nanometre residual gap as a short after rounding.
    assert!((70_000..74_000).contains(&dx), "{preview}");
    assert_eq!(preview["applied_delta"]["dy"], 0);
    let commit = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":[SIGNAL],"dx":dx,"dy":0}),
    );
    assert_eq!(commit["committed"], true, "{commit}");
    assert_eq!(commit["segments"], preview["segments"]);
    let after = snapshot(&mut session);
    assert_eq!(object(&after, SIGNAL)["x"], 250_000 + dx);
    assert_eq!(object(&after, TOP_LINK)["x2"], 250_000 + dx);
    assert_eq!(object(&after, BOTTOM_LINK)["x"], 250_000 + dx);
    assert_eq!(
        after["data"]["objects"].as_array().unwrap().len(),
        before["data"]["objects"].as_array().unwrap().len()
    );
    assert_eq!(object(&after, POWER_VIA), object(&before, POWER_VIA));
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
}

#[test]
fn pushing_a_rounded_neighbor_preserves_the_connected_copper_and_stationary_terminals() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = rounded_pair(dir.path());
    let before = snapshot(&mut session);
    let committed = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":[SIGNAL],"dx":-500_000,"dy":0}),
    );
    assert_eq!(committed["committed"], true, "{committed}");
    let after = snapshot(&mut session);
    assert_eq!(object(&after, SIGNAL)["x"], -250_000);
    assert_eq!(object(&after, TOP_LINK)["x2"], -250_000);
    assert_eq!(object(&after, BOTTOM_LINK)["x"], -250_000);
    let neighbor = "60000000-0000-4000-8000-000000000006";
    assert!(object(&after, neighbor)["x"].as_i64().unwrap() < -300_000);
    for orig in before["data"]["objects"].as_array().unwrap() {
        if matches!(orig["type"].as_str(), Some("pad" | "via")) {
            assert_eq!(object(&after, orig["id"].as_str().unwrap()), orig);
        }
    }
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    assert_eq!(
        call(&mut session, "document.validate", json!({}))["valid"],
        true
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], before["data"]);
}

#[test]
fn drag_can_escape_a_project_clearance_violation_and_collapse_both_links() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = rounded_pair(dir.path());
    let before = snapshot(&mut session);
    fs::write(
        dir.path().join("RoundedPair.kicad_pro"),
        r#"{"board":{"design_settings":{"rules":{"min_clearance":0.15}}}}"#,
    )
    .unwrap();
    // The old gap is only ~75 um. Moving closer or through the via is illegal.
    for dx in [25_000, 1_500_000] {
        let blocked = call(
            &mut session,
            "board.drag_tracks",
            json!({"ids":[SIGNAL],"dx":dx,"dy":0,"preview":true,"allow_partial":true}),
        );
        assert_eq!(blocked["routed"], false, "{blocked}");
        assert_eq!(blocked["clearance"], 150_000);
        assert_eq!(blocked["diagnostics"][0]["object_id"], POWER_VIA);
    }
    let clear = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":[SIGNAL],"dx":-100_000,"dy":0}),
    );
    assert_eq!(clear["committed"], true, "{clear}");
    let partial = snapshot(&mut session);
    assert_eq!(object(&partial, TOP_LINK)["x2"], 150_000);
    assert_eq!(object(&partial, BOTTOM_LINK)["x"], 150_000);
    let preview = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":[SIGNAL],"dx":-150_000,"dy":0,"preview":true}),
    );
    assert_eq!(
        preview["removed_ids"],
        json!([TOP_LINK, BOTTOM_LINK]),
        "{preview}"
    );
    assert_eq!(snapshot(&mut session), partial);
    let committed = call(
        &mut session,
        "board.drag_tracks",
        json!({"ids":[SIGNAL],"dx":-150_000,"dy":0}),
    );
    assert_eq!(committed["removed_ids"], preview["removed_ids"]);
    let after = snapshot(&mut session);
    assert!(
        after["data"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["id"] != TOP_LINK && o["id"] != BOTTOM_LINK)
    );
    assert_eq!(
        call(&mut session, "board.connectivity", json!({}))["unconnected_count"],
        0
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], partial["data"]);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], before["data"]);
}
