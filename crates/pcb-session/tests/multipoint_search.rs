#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m}: {e}"))
}

// Three contacts in the narrow section. The fourth is attached through a
// locked, wider section. Neither the IDs nor the nets imply any protocol.
fn fixture(lock_leg: bool) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":24_000_000,"h":16_000_000}),
    );
    let mut objects = vec![];
    for (net, y, sign) in [("alpha", 0, -1), ("beta", 420_000, 1)] {
        for x in [-6_000_000, 0, 6_000_000, 9_000_000] {
            objects.push(
                json!({"type":"pad","net":net,"id":format!("{net}/{x}"),"layer":"F.Cu",
                "x":x,"y":y,"w":360_000,"h":250_000}),
            );
        }
        objects.push(
            json!({"type":"track","id":format!("{net}-anchor"),"layer":"F.Cu","net":net,
            "x":6_000_000,"y":y,"x2":9_000_000,"y2":y,"width":220_000,"locked":true}),
        );
        let far = y + sign * 1_000_000;
        let points = [
            [-6_000_000, y],
            [-5_000_000, far],
            [-1_000_000, far],
            [0, y],
            [1_000_000, far],
            [5_000_000, far],
            [6_000_000, y],
        ];
        for (i, p) in points.windows(2).enumerate() {
            objects.push(
                json!({"type":"track","id":format!("{net}-{i}"),"layer":"F.Cu","net":net,
                "x":p[0][0],"y":p[0][1],"x2":p[1][0],"y2":p[1][1],"width":180_000,
                "locked":lock_leg && net=="alpha" && i==2}),
            );
        }
    }
    call(&mut s, "object.add_many", json!({"objects":objects}));
    s
}

fn search(s: &mut DesignSession, nets: &Value) -> Value {
    call(
        s,
        "task.auto",
        json!({"steps":6,"policy":{"nets":nets,"movable":[],"differential_pairs":[
            {"name":"pair","positive":"alpha","negative":"beta","min_gap":150_000,"max_gap":250_000}
        ]}}),
    )
}

#[test]
fn multi_drop_width_boundary_preserves_locked_continuation() {
    let mut s = fixture(false);
    let before = call(&mut s, "document.get", json!({}));
    let review = search(&mut s, &json!(["alpha", "beta"]));
    assert_eq!(call(&mut s, "document.get", json!({})), before);
    assert_eq!(review["stage"], "ready", "{}", review["search"]);
    assert_eq!(
        review["search"]["pair_trial_nets"],
        json!(["alpha", "beta"])
    );
    assert_eq!(review["search"]["frozen_nets"], json!([]));
    let winner = review["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == review["recommended_id"])
        .unwrap();
    assert_eq!(winner["evaluation"]["metrics"]["uncoupled_nm"], 0);
    assert!(
        review["baseline"]["metrics"]["uncoupled_nm"]
            .as_i64()
            .unwrap()
            > 12_000_000
    );
    call(
        &mut s,
        "task.adopt",
        json!({"task_id":review["task_id"],"expected_revision":review["revision"],
        "candidate_id":review["recommended_id"],"expected_fingerprint":review["review_fingerprint"]}),
    );
    let after = call(&mut s, "document.get", json!({}));
    let objects = after["data"]["objects"].as_array().unwrap();
    for o in before["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "pad" || o["locked"] == true)
    {
        assert!(objects.contains(o));
    }
    assert!(
        objects
            .iter()
            .filter(|o| o["type"] == "track" && o["locked"] != true)
            .all(|o| o["width"] == 180_000)
    );
    assert_eq!(call(&mut s, "board.drc", json!({}))["valid"], true);
}

#[test]
fn tree_rebuild_needs_authority_on_both_legs() {
    for (locked, nets) in [(true, json!(["alpha", "beta"])), (false, json!(["alpha"]))] {
        let mut s = fixture(locked);
        let review = search(&mut s, &nets);
        assert!(
            !review["search"]["strategies"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v == "多端差分重构")
        );
    }
}
