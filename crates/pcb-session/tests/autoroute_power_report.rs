#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|error| panic!("{method}: {error}"))
}

fn setup(height: i64) -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(&mut s, "board.outline", json!({"w":20_000_000,"h":height}));
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":100_000,
        "min_track_width":200_000,"board_edge_clearance":100_000,"max_vias":0,
        "net_classes":[{"name":"PWR","nets":["SUPPLY_RAIL"]}]}}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"start","type":"pad","net":"SUPPLY_RAIL","layer":"Top Layer","shape":"rect","x":-3_000_000,"y":0,"w":500_000,"h":500_000},
            {"id":"end","type":"pad","net":"SUPPLY_RAIL","layer":"Top Layer","shape":"rect","x":3_000_000,"y":0,"w":500_000,"h":500_000},
            {"id":"upper","type":"pad","net":"A","layer":"Top Layer","shape":"rect","x":0,"y":750_000,"w":1_000_000,"h":1_000_000},
            {"id":"lower","type":"pad","net":"B","layer":"Top Layer","shape":"rect","x":0,"y":-750_000,"w":1_000_000,"h":1_000_000}
        ]}),
    );
    s
}

#[test]
fn walkaround_reports_power_preference_and_fallback_in_preview_and_commit() {
    let mut s = setup(3_000_000);
    let before = run(&mut s, "document.get", json!({}));
    let mut args = json!({"algorithm":"walkaround","nets":["SUPPLY_RAIL"],"width":200_000,"preview":true,
        "expected_revision":before["revision"]});
    let preview = run(&mut s, "board.autoroute", args.clone());
    assert_eq!(preview["connected"], 1, "{preview}");
    assert_eq!(
        preview["power_clearance_preferred"]
            .as_array()
            .unwrap()
            .len(),
        1,
        "{preview}"
    );
    assert_eq!(
        preview["power_clearance_relaxed"], preview["power_clearance_preferred"],
        "{preview}"
    );
    assert_eq!(preview["power_clearance_relaxed"][0]["net"], "SUPPLY_RAIL");
    assert_eq!(
        preview["power_clearance_relaxed"][0]["preferred_extra_nm"],
        200_000
    );
    assert!(
        preview["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|s| s["width"] == 200_000)
    );
    assert_eq!(run(&mut s, "document.get", json!({})), before);
    args["preview"] = json!(false);
    let committed = run(&mut s, "board.autoroute", args);
    assert_eq!(committed["connected"], 1, "{committed}");
    assert_eq!(
        committed["power_clearance_relaxed"],
        preview["power_clearance_relaxed"]
    );
    let drc = run(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
}

#[test]
fn walkaround_reports_satisfied_power_preference_without_fallback() {
    let mut s = setup(12_000_000);
    let out = run(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"walkaround","nets":["SUPPLY_RAIL"],"width":200_000,"preview":true}),
    );
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(
        out["power_clearance_preferred"].as_array().unwrap().len(),
        1,
        "{out}"
    );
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
}
