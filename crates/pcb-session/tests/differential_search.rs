#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}

fn board(with_plane: bool, locked: bool) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":22_000_000,"h":16_000_000}),
    );
    let mut objects = Vec::new();
    for (net, y) in [("A", 0), ("B", 2_000_000)] {
        for x in [-8_000_000, 8_000_000] {
            objects.push(
                json!({"type":"pad","net":net,"id":format!("{net}-{x}"),"layer":"F.Cu",
                "x":x,"y":y,"w":550_000,"h":550_000}),
            );
        }
        objects.push(
            json!({"type":"track","net":net,"id":format!("trace-{net}"),"layer":"F.Cu",
            "x":-8_000_000,"y":y,"x2":8_000_000,"y2":y,"width":200_000,"locked":locked}),
        );
    }
    call(&mut s, "object.add_many", json!({"objects":objects}));
    if with_plane {
        // A 2 mm notch extends 80 µm past trace A. Trace B is fully covered.
        call(
            &mut s,
            "board.pour",
            json!({"net":"GND","layer":"B.Cu","points":[
                [-10_000_000,-6_000_000],[-1_000_000,-6_000_000],[-1_000_000,80_000],[1_000_000,80_000],
                [1_000_000,-6_000_000],[10_000_000,-6_000_000],[10_000_000,6_000_000],[-10_000_000,6_000_000]
            ]}),
        );
    }
    s
}

fn search(s: &mut DesignSession) -> Value {
    call(
        s,
        "task.auto",
        json!({"steps":4,"policy":{"movable":[],"differential_pairs":[
            {"name":"bus","positive":"A","negative":"B","max_skew":200_000,"reference_net":"GND"}
        ]}}),
    )
}

fn return_paths(report: &Value) -> usize {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "RETURN_PATH")
        .count()
}

#[test]
fn auto_avoids_a_local_split_without_changing_the_plane_or_pair_skew() {
    let mut s = board(true, false);
    let original = call(&mut s, "document.get", json!({}));
    let task = search(&mut s);
    assert_eq!(call(&mut s, "document.get", json!({})), original);
    let base = &task["baseline"];
    assert_eq!(return_paths(base), 1);
    let nets = &base["pair_analysis"][0]["nets"];
    assert_eq!(nets[0]["net"], "A");
    assert_eq!(nets[0]["unreferenced_nm"], 2_000_000);
    assert_eq!(nets[0]["unreferenced_span_count"], 1);
    let gap = &nets[0]["unreferenced_spans"][0];
    assert_eq!(gap["object_id"], "trace-A");
    assert_eq!(gap["length_nm"], 2_000_000);
    assert_eq!(gap["layer"], "F.Cu");
    assert_eq!(gap["reference_layer"], "B.Cu");
    assert_eq!(
        gap["locations_nm"],
        json!([[-1_000_000, 0], [1_000_000, 0]])
    );
    let hotspot = base["hotspots"]
        .as_array()
        .unwrap()
        .iter()
        .find(|h| h["code"] == "RETURN_PATH")
        .unwrap();
    assert_eq!(hotspot["object_ids"], json!(["trace-A"]));
    assert_eq!(hotspot["locations_nm"], gap["locations_nm"]);
    assert_eq!(nets[1]["unreferenced_nm"], 0);
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    let adopted = call(
        &mut s,
        "task.adopt",
        json!({
            "task_id":task["task_id"],"expected_revision":task["revision"],
            "candidate_id":task["recommended_id"],"expected_fingerprint":task["review_fingerprint"]
        }),
    );
    let report = &adopted["candidate"]["evaluation"];
    assert_eq!(report["valid"], true);
    assert_eq!(report["fully_connected"], true);
    assert_eq!(return_paths(report), 0);
    let pair = &report["pair_analysis"][0];
    assert_eq!(pair["length_delta_nm"], 0);
    for net in pair["nets"].as_array().unwrap() {
        assert_eq!(net["unreferenced_nm"], 0);
        assert_eq!(net["unreferenced_spans"], json!([]));
    }
    let after = call(&mut s, "document.get", json!({}));
    assert_eq!(original["data"]["rules"], after["data"]["rules"]);
    let original_objects = original["data"]["objects"].as_array().unwrap();
    let updated_objects = after["data"]["objects"].as_array().unwrap();
    for fixed in original_objects.iter().filter(|o| o["type"] != "track") {
        assert!(updated_objects.contains(fixed));
    }
    for object in updated_objects {
        if object["type"] == "track" {
            assert_eq!(object["layer"], "F.Cu");
            assert_eq!(object["width"], 200_000);
        } else {
            assert!(original_objects.contains(object));
        }
    }
}

#[test]
fn auto_cannot_repair_a_locked_route_or_an_absent_plane() {
    for with_plane in [true, false] {
        let mut s = board(with_plane, with_plane);
        let original = call(&mut s, "document.get", json!({}));
        let task = search(&mut s);
        assert_eq!(
            return_paths(&task["baseline"]),
            if with_plane { 1 } else { 2 }
        );
        assert!(task["recommended_id"].is_null());
        assert_eq!(call(&mut s, "document.get", json!({})), original);
    }
}
