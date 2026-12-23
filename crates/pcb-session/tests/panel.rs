#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Read, path::Path};
use zip::ZipArchive;

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}
fn board(radius: i64) -> DesignSession {
    let mut s = DesignSession::default();
    run(
        &mut s,
        "document.new",
        json!({"kind":"pcb","name":"Panel","layer_count":4}),
    );
    run(
        &mut s,
        "board.outline",
        json!({"x":3_000_000,"y":-4_000_000,"w":40_000_000,"h":30_000_000,"radius":radius}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"p","type":"pad","layer":"F.Cu","x":3_000_000,"y":-4_000_000,"w":1_000_000,"h":900_000,"net":"GND","rotation":45},
            {"id":"v","type":"via","layer":"F.Cu","x":6_000_000,"y":-4_000_000,"diameter":700_000,"drill":300_000,"net":"A"}
        ]}),
    );
    run(
        &mut s,
        "object.add",
        json!({"object":{"id":"slot","type":"pad","x":2_000_000,"y":-8_000_000,"w":3_000_000,"h":2_000_000,"drill":2_000_000,"drill_x":3_000_000,"drill_y":2_000_000,"shape":"oval","mount":"np_thru_hole","plated":false,"layer":"F.Cu","layers":["*.Cu"],"mask":false,"paste":false}}),
    );
    s
}
fn publish(report: &Value, dest: &Path) -> Value {
    json!({"preview":false,"path":dest,"expected_revision":report["revision"],"expected_fingerprint":report["fingerprint"]})
}
fn member(zip: &mut ZipArchive<fs::File>, name: &str) -> String {
    let mut text = String::new();
    zip.by_name(name)
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    text
}

#[test]
fn panel_replays_rounded_board_and_all_tools_without_changing_the_source() {
    let mut s = board(1_000_000);
    let snapshot = run(&mut s, "document.get", json!({}));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("production");
    let preview = run(&mut s, "board.panel", json!({"path":path}));
    let m = &preview["manifest"];
    assert_eq!(preview["ready"], true, "{}", m["diagnostics"]);
    assert!(!path.exists());
    assert_eq!(
        m["geometry"]["profile_bounds_nm"],
        json!([0, 0, 138_000_000, 76_000_000])
    );
    assert_eq!(m["layout"]["tabs"].as_array().unwrap().len(), 8);
    assert_eq!(m["layout"]["origins"][0], json!([7_000_000, 39_000_000]));
    assert_eq!(m["layout"]["origins"][5], json!([91_000_000, 7_000_000]));
    assert_eq!(m["geometry"]["holes"], 16);
    assert_eq!(m["geometry"]["slots"], 6);
    assert_eq!(m["geometry"]["valid"], true);
    let params = publish(&preview, &path);
    let exported = run(&mut s, "board.panel", params.clone());
    assert_eq!(m, &exported["manifest"]);
    assert_eq!(
        preview["fingerprint"],
        format!(
            "{:x}",
            Sha256::digest(fs::read(path.join("Panel.json")).unwrap())
        )
    );
    let drawing = fs::read_to_string(path.join("Panel.svg")).unwrap();
    assert!(drawing.contains("16 hits including 6 slots"));
    assert!(drawing.contains(">A06<"));
    assert_eq!(drawing.matches(r##"href="#unit-drills""##).count(), 6);
    assert!(drawing.contains(r##"stroke="#456384" stroke-width="10.52632""##));
    let mut zip = ZipArchive::new(fs::File::open(path.join("Panel-Gerber.zip")).unwrap()).unwrap();
    let copper = member(&mut zip, "TopCopper.gbr");
    assert!(copper.contains("X27000000Y54000000D03*"), "{copper}");
    assert!(copper.contains("X111000000Y22000000D03*"), "{copper}");
    assert!(member(&mut zip, "TopPasteMask.gbr").contains("X27000000Y54000000D03*"));
    assert!(member(&mut zip, "InnerLayer2.gbr").contains("X30000000Y54000000D03*"));
    assert_eq!(
        member(&mut zip, "Board_Outline.gbr")
            .matches("D02*")
            .count(),
        4
    );
    let drill = member(&mut zip, "Board-NPTH.drl");
    assert!(drill.contains("X2.500000Y2.500000"));
    assert_eq!(drill.matches("G85").count(), 6);
    assert!(s.request("board.panel", params).is_err());
    assert_eq!(snapshot, run(&mut s, "document.get", json!({})));
}

#[test]
fn panel_rejects_outdated_reviews_and_tooling_conflicts() {
    let mut s = board(0);
    let preview = run(&mut s, "board.panel", json!({}));
    assert_eq!(
        preview["ready"], true,
        "{}",
        preview["manifest"]["diagnostics"]
    );
    let temp = tempfile::tempdir().unwrap();
    let dest = temp.path().join("target");
    for patch in [
        json!({"expected_revision":0}),
        json!({"expected_fingerprint":"stale"}),
        json!({"rail":5_100_000}),
        json!({"process":{"finish":"osp"}}),
        json!({"drill":0}),
        json!({"rows":3}),
        json!({"rail":1_000_000}),
        json!({"bridge":29_000_000}),
    ] {
        let mut params = publish(&preview, &dest);
        params
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        assert!(s.request("board.panel", params).is_err(), "{patch}");
        assert!(!dest.exists());
    }
    for (params, code) in [
        (json!({"rail":1_000_000}), "PANEL_HOLE"),
        (json!({"gap":500_000}), "PANEL_GAP"),
        (json!({"bridge":29_000_000}), "PANEL_BRIDGE"),
        (json!({"columns":24}), "PANEL_SIZE"),
    ] {
        let result = run(&mut s, "board.panel", params);
        assert_eq!(result["ready"], false);
        assert!(result["fingerprint"].is_null());
        assert!(
            result["manifest"]["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == code)
        );
    }
    let no_holes = run(
        &mut s,
        "board.panel",
        json!({"drill":0,"rows":1,"columns":1}),
    );
    assert_eq!(no_holes["manifest"]["geometry"]["holes"], 2);
    run(
        &mut s,
        "object.update",
        json!({"id":"p","changes":{"x":4_000_000}}),
    );
    assert!(s.request("board.panel", publish(&preview, &dest)).is_err());
    assert!(!dest.exists());
}
#[test]
fn panel_refuses_ambiguous_outlines_invalid_inputs_and_unrouted_nets() {
    let mut s = board(0);
    for params in [
        json!({"columns":0}),
        json!({"rows":1.5}),
        json!({"rows":32,"columns":32}),
        json!({"rail":-1}),
        json!({"row":4}),
        json!({"preview":false}),
        json!({"preview":"true"}),
    ] {
        assert!(s.request("board.panel", params).is_err());
    }
    run(
        &mut s,
        "object.add",
        json!({"object":{"id":"q","type":"pad","x":10_000_000,"y":1_000_000,"layer":"F.Cu","w":500_000,"h":500_000,"net":"GND"}}),
    );
    let blocked = run(&mut s, "board.panel", json!({}));
    assert_eq!(blocked["ready"], false);
    assert!(
        blocked["manifest"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "UNROUTED")
    );
    run(
        &mut s,
        "board.outline",
        json!({"points":[[0,0],[10_000_000,0],[10_000_000,5_000_000],[5_000_000,5_000_000],[5_000_000,10_000_000],[0,10_000_000]]}),
    );
    assert!(s.request("board.panel", json!({})).is_err());
}

#[test]
fn tooling_obeys_source_board_clearance() {
    let mut s = board(0);
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"board_edge_clearance":1_600_000}}),
    );
    let review = run(&mut s, "board.panel", json!({}));
    assert_eq!(review["ready"], false);
    assert!(
        review["manifest"]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "PANEL_TOOL_RULE")
    );
    let fixed = run(&mut s, "board.panel", json!({"rail":6_000_000}));
    assert_eq!(fixed["ready"], true, "{}", fixed["manifest"]["diagnostics"]);
}
