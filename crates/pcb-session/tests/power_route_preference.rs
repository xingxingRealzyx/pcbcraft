#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}

fn board(wall: bool) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":14_000_000}),
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,
        "clearance":150_000,"board_edge_clearance":200_000,
        "clearance_matrix":[{"a":"track","b":"pad","clearance":300_000}]}}),
    );
    let (y, h) = if wall {
        (3_650_000, 6_100_000)
    } else {
        (1_600_000, 2_000_000)
    };
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"upper","type":"pad","net":"OTHER1","layer":"F.Cu","x":0,"y":y,"w":1_000_000,"h":h},
            {"id":"lower","type":"pad","net":"OTHER2","layer":"F.Cu","x":0,"y":-y,"w":1_000_000,"h":h}
        ]}),
    );
    s
}

fn params(net: &str) -> Value {
    json!({"net":net,"layer":"F.Cu","start":{"x":-4_000_000,"y":0},
        "end":{"x":4_000_000,"y":0},"width":400_000,"width_locked":true,
        "style":"orthogonal","preview":true})
}

#[test]
fn power_prefers_roomier_paths_without_shoving_and_signals_still_use_direct_path() {
    let mut s = board(false);
    let before = call(&mut s, "document.get", json!({}));
    for mode in [None, Some("walkaround"), Some("shove")] {
        let mut p = params("VCC");
        if let Some(mode) = mode {
            p["mode"] = json!(mode);
        }
        let out = call(&mut s, "board.route", p);
        assert_eq!(out["routed"], true, "{out}");
        assert_eq!(out["mode"], mode.unwrap_or("walkaround"));
        assert_eq!(
            out["power_clearance_preferred"][0]["preferred_extra_nm"],
            200_000
        );
        assert_eq!(out["power_clearance_relaxed"], json!([]));
        assert_eq!(out["moved_objects"], json!([]));
        assert!(
            out["points"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["y"] != 0),
            "{out}"
        );
        assert!(
            out["segments"]
                .as_array()
                .unwrap()
                .iter()
                .all(|t| t["width"] == 400_000),
            "{out}"
        );
    }
    let mut direct = params("VCC");
    direct["mode"] = json!("direct");
    let out = call(&mut s, "board.route", direct);
    assert_eq!(out["routed"], true, "{out}");
    assert_eq!(out["power_clearance_preferred"], json!([]));
    assert!(
        out["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["y"] == 0),
        "{out}"
    );
    let mut signal = params("SIGNAL");
    signal["mode"] = json!("walkaround");
    let out = call(&mut s, "board.route", signal);
    assert_eq!(out["routed"], true, "{out}");
    assert_eq!(out["power_clearance_preferred"], json!([]));
    assert!(
        out["points"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["y"] == 0),
        "{out}"
    );
    let out = call(&mut s, "board.route", params("SIGNAL"));
    assert_eq!(out["mode"], "direct", "{out}");
    assert_eq!(out["power_clearance_preferred"], json!([]));
    assert_eq!(call(&mut s, "document.get", json!({})), before);
}

#[test]
fn power_falls_back_to_hard_rules_without_shrinking_when_only_a_tight_gap_exists() {
    let mut s = board(true);
    let mut p = params("GND");
    let preview = call(&mut s, "board.route", p.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(
        preview["power_clearance_relaxed"].as_array().unwrap().len(),
        1,
        "{preview}"
    );
    assert!(
        preview["segments"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["width"] == 400_000),
        "{preview}"
    );
    p["preview"] = json!(false);
    let result = call(&mut s, "board.route", p);
    assert_eq!(result["committed"], true, "{result}");
    assert_eq!(
        result["power_clearance_relaxed"].as_array().unwrap().len(),
        1,
        "{result}"
    );
    let doc = call(&mut s, "document.get", json!({}));
    assert!(
        doc["data"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .all(|o| o.get("routing_clearance").is_none())
    );
    let drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
}

#[test]
fn explicit_power_class_and_each_routed_layer_use_the_same_locked_width() {
    let mut s = board(false);
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,
        "clearance":150_000,"board_edge_clearance":200_000,
        "net_classes":[{"name":"POWER","nets":["SUPPLY_NODE"]}]}}),
    );
    let mut p = params("SUPPLY_NODE");
    p["waypoints"] = json!([{"x":0,"y":-4_000_000,"layer":"B.Cu"}]);
    let out = call(&mut s, "board.route", p);
    assert_eq!(out["routed"], true, "{out}");
    assert_eq!(out["mode"], "walkaround", "{out}");
    let records = out["power_clearance_preferred"].as_array().unwrap();
    assert_eq!(records.len(), 2, "{out}");
    assert_ne!(records[0]["layer"], records[1]["layer"]);
    assert!(
        out["segments"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["type"] == "track")
            .all(|o| o["width"] == 400_000),
        "{out}"
    );
}
