#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn board(class: Option<&str>, height: i64) -> DesignSession {
    board_with_rules(class, height, 750_000, false)
}

fn board_with_rules(class: Option<&str>, height: i64, offset: i64, matrix: bool) -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(&mut s, "board.outline", json!({"w":20_000_000,"h":height}));
    let classes = class.map_or_else(
        || json!([]),
        |name| json!([{"name":name,"nets":["SUPPLY_RAIL"]}]),
    );
    let matrix = if matrix {
        json!([{"a":"track","b":"pad","clearance":300_000}])
    } else {
        json!([])
    };
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":100_000,
        "min_track_width":200_000,"board_edge_clearance":100_000,"max_vias":0,"net_classes":classes,"clearance_matrix":matrix}}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"start","type":"pad","net":"SUPPLY_RAIL","layer":"Top Layer","shape":"rect","x":-3_000_000,"y":0,"w":500_000,"h":500_000},
            {"id":"end","type":"pad","net":"SUPPLY_RAIL","layer":"Top Layer","shape":"rect","x":3_000_000,"y":0,"w":500_000,"h":500_000},
            {"id":"upper","type":"pad","net":"A","layer":"Top Layer","shape":"rect","x":0,"y":offset,"w":1_000_000,"h":1_000_000},
            {"id":"lower","type":"pad","net":"B","layer":"Top Layer","shape":"rect","x":0,"y":-offset,"w":1_000_000,"h":1_000_000}
        ]}),
    );
    s
}

#[test]
fn preferred_space_is_extra_to_the_pair_clearance_matrix() {
    let mut power = board_with_rules(Some("PWR"), 12_000_000, 1_000_000, true);
    let out = route(&mut power);
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(out["power_clearance_relaxed"], json!([]), "{out}");
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["y"].as_i64().unwrap().abs() > 1_000_000
                || o["y2"].as_i64().unwrap().abs() > 1_000_000),
        "{out}"
    );
    let mut signal = board_with_rules(None, 12_000_000, 1_000_000, true);
    let out = route(&mut signal);
    assert_eq!(out["connected"], 1, "{out}");
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["y"] == 0 && o["y2"] == 0),
        "{out}"
    );
}

fn route(s: &mut DesignSession) -> Value {
    run(
        s,
        "board.autoroute",
        json!({"algorithm":"grid","nets":["SUPPLY_RAIL"],"width":200_000,"preview":true}),
    )
}

#[test]
fn power_uses_roomier_path_while_signal_can_use_short_gap() {
    let mut power = board(Some("PWR"), 12_000_000);
    let out = route(&mut power);
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(out["power_clearance_relaxed"], json!([]), "{out}");
    let tracks = out["segments"].as_array().unwrap();
    assert!(tracks.iter().all(|o| o["width"] == 200_000), "{out}");
    assert!(
        tracks
            .iter()
            .any(|o| o["y"].as_i64().unwrap().abs() > 1_000_000
                || o["y2"].as_i64().unwrap().abs() > 1_000_000),
        "{out}"
    );
    let mut signal = board(None, 12_000_000);
    let plain = route(&mut signal);
    assert_eq!(plain["connected"], 1, "{plain}");
    assert!(
        plain["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["y"] == 0 && o["y2"] == 0),
        "{plain}"
    );
}

#[test]
fn power_falls_back_to_legal_gap_at_same_width_and_reports_it() {
    let mut s = board(Some("PWR"), 3_000_000);
    let before = run(&mut s, "document.get", json!({}));
    let preview = route(&mut s);
    assert_eq!(preview["connected"], 1, "{preview}");
    assert_eq!(
        preview["power_clearance_relaxed"][0]["net"], "SUPPLY_RAIL",
        "{preview}"
    );
    assert!(
        preview["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["width"] == 200_000)
    );
    assert_eq!(run(&mut s, "document.get", json!({})), before);
    let committed = run(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid","nets":["SUPPLY_RAIL"],"width":200_000,"preview":false,"expected_revision":before["revision"]}),
    );
    assert_eq!(committed["connected"], preview["connected"], "{committed}");
    assert_eq!(
        committed["power_clearance_relaxed"], preview["power_clearance_relaxed"],
        "{committed}"
    );
    assert_eq!(committed["budget_exhausted"], false, "{committed}");
    let drc = run(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
}

#[test]
fn classified_ground_also_prefers_room_and_reports_narrow_fallback() {
    let mut spacious = board(Some("GROUND"), 12_000_000);
    let out = route(&mut spacious);
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(out["power_clearance_relaxed"], json!([]), "{out}");
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["y"].as_i64().unwrap().abs() > 1_000_000
                || o["y2"].as_i64().unwrap().abs() > 1_000_000),
        "{out}"
    );
    let mut narrow = board(Some("GROUND"), 3_000_000);
    let out = route(&mut narrow);
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(
        out["power_clearance_relaxed"][0]["net"], "SUPPLY_RAIL",
        "{out}"
    );
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o["width"] == 200_000)
    );
}
