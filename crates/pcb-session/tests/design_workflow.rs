#![cfg(not(target_arch = "wasm32"))]
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}
fn line(id: &str, a: [i64; 2], b: [i64; 2]) -> Value {
    json!({"type":"track","net":"IO","id":id,"x":a[0],"y":a[1],"x2":b[0],"y2":b[1],
        "width":200_000,"layer":"F.Cu"})
}
fn board() -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":20_000_000}),
    );
    legacy::populate(
        &mut s,
        json!([
            {"type":"footprint","id":"tp","name":"TP1","x":4_000_000,"y":0,"w":800_000,"h":800_000,"layer":"F.Cu"},
            {"type":"pad","net":"IO","id":"pa","x":-4_000_000,"y":0,"layer":"F.Cu","w":600_000,"h":600_000},
            {"type":"pad","net":"IO","id":"pb","x":4_000_000,"y":0,"layer":"F.Cu","w":600_000,"h":600_000,"parent":"tp"},
            {"type":"track","net":"VBUS","id":"power","x":-6_000_000,"x2":6_000_000,
                "y":-3_000_000,"y2":-3_000_000,"width":500_000,"layer":"F.Cu"},
            line("a",[-4_000_000,0],[-2_000_000,2_000_000]),
            line("b",[-2_000_000,2_000_000],[2_000_000,2_000_000]),
            line("c",[2_000_000,2_000_000],[4_000_000,0])
        ]),
    );
    s
}
fn start(s: &mut DesignSession, policy: &Value) -> Value {
    let doc = call(s, "document.get", json!({}));
    let task = call(
        s,
        "task.create",
        json!({"expected_revision":doc["revision"],"objective":"优化 IO","policy":policy}),
    );
    assert_eq!(task["baseline"]["valid"], true, "{task}");
    task["task_id"].clone()
}
fn direct(id: &Value, x: i64) -> Value {
    let mut patch = json!({"task_id":id,"name":"candidate","remove_ids":["a","b","c"],
        "add":[line("fresh",[-4_000_000,0],[x,0])]});
    if x != 4_000_000 {
        patch["updates"] = json!([{"id":"tp","changes":{"x":x}}]);
    }
    patch
}
fn adoption(review: &Value) -> Value {
    json!({"task_id":review["task_id"],"expected_revision":review["revision"],
        "candidate_id":review["recommended_id"],"expected_fingerprint":review["review_fingerprint"]})
}
fn reviewed(s: &mut DesignSession) -> Value {
    let id = start(s, &json!({"movable":["TP1"]}));
    call(s, "task.trial", direct(&id, 4_000_000));
    call(s, "task.trial", direct(&id, 3_000_000));
    call(s, "task.review", json!({"task_id":id}))
}

#[test]
fn honest_coverage_review_replay_and_one_undo() {
    let mut s = board();
    let original = call(&mut s, "document.get", json!({}));
    let id = start(&mut s, &json!({"movable":["TP1"]}));
    let params = json!({"task_id":id});
    let control = call(&mut s, "task.trial", direct(&id, 4_000_000));
    assert_eq!(control["guidance"]["action"], "try_layout");
    assert!(s.request("task.review", params.clone()).is_err());
    let trial = call(&mut s, "task.trial", direct(&id, 3_000_000));
    assert_eq!(trial["stage"], "review");
    assert!(s.request("task.adopt", adoption(&trial)).is_err());
    let r = call(&mut s, "task.review", params);
    assert_eq!(r["recommended_id"], "C2");
    for (key, value) in [("expected_fingerprint", "other"), ("candidate_id", "C1")] {
        let mut bad = adoption(&r);
        bad[key] = json!(value);
        assert!(s.request("task.adopt", bad).is_err());
    }
    assert_eq!(call(&mut s, "document.get", json!({})), original);
    let adopted = call(&mut s, "task.adopt", adoption(&r));
    assert_eq!(
        adopted["revision"],
        original["revision"].as_u64().unwrap() + 1
    );
    assert_eq!(call(&mut s, "task.next", json!({}))["active"], false);
    let after = call(&mut s, "document.get", json!({}));
    let pad = after["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "pb")
        .unwrap();
    assert_eq!(pad["x"], 3_000_000);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(
        call(&mut s, "document.get", json!({}))["data"],
        original["data"]
    );
}

#[test]
fn invalid_edits_and_duplicate_geometry_cannot_buy_coverage() {
    let mut s = board();
    let id = start(&mut s, &json!({"movable":["TP1"]}));
    for patch in [
        json!({"name":"policy","task_id":id,"rules":{}}),
        json!({"name":"touch power","task_id":id,"remove_ids":["power"]}),
        json!({"name":"width","task_id":id,"updates":[{"id":"a","changes":{"width":150_000}}]}),
        json!({"name":"split","task_id":id,"remove_ids":["b"],
          "add":[line("new",[0,2_000_000],[-2_000_000,2_000_000]),
                 line("more",[0,2_000_000],[2_000_000,2_000_000])]}),
        direct(&id, 3_999_999),
    ] {
        assert!(s.request("task.trial", patch).is_err());
    }
    call(&mut s, "task.trial", direct(&id, 4_000_000));
    let mut renamed = direct(&id, 4_000_000);
    renamed["add"][0]["id"] = json!("different");
    assert!(s.request("task.trial", renamed).is_err());
    assert_eq!(call(&mut s, "task.next", json!({}))["remaining_budget"], 11);
}

#[test]
fn classless_supply_and_footprint_with_power_pads_stay_fixed() {
    let mut s = board();
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"pad","net":"3V3","id":"rail","parent":"tp",
        "x":4_000_000,"y":1_000_000,"layer":"F.Cu","w":600_000,"h":600_000}}),
    );
    let rev = call(&mut s, "document.get", json!({}))["revision"].clone();
    for policy in [json!({"nets":["3V3"]}), json!({"movable":["TP1"]})] {
        let error = s
            .request(
                "task.create",
                json!({"expected_revision":rev,"objective":"test","policy":policy}),
            )
            .unwrap_err();
        assert!(error.contains("3V3"), "{error}");
        assert_eq!(call(&mut s, "task.next", json!({}))["active"], false);
    }
}

#[test]
fn disconnected_attempt_is_diagnostic_only_and_can_exhaust_budget() {
    let mut s = board();
    let id = start(&mut s, &json!({"max_iterations":2,"movable":["TP1"]}));
    let broken = call(
        &mut s,
        "task.trial",
        json!({"task_id":id,"name":"cut","remove_ids":["b"]}),
    );
    assert_eq!(broken["candidates"][0]["comparison"]["eligible"], false);
    assert_eq!(broken["valid_candidates"], 0);
    let state = call(&mut s, "task.trial", direct(&id, 3_000_000));
    assert_eq!(state["stage"], "exhausted");
    assert!(s.request("task.trial", direct(&id, 4_000_000)).is_err());
    assert!(s.request("task.review", json!({"task_id":id})).is_err());
}

#[test]
fn checkpoint_recomputes_evidence_and_never_resurrects_approval() {
    let mut s = board();
    let old = reviewed(&mut s);
    let target = json!({"task_id":old["task_id"]});
    let checkpoint = call(&mut s, "task.checkpoint", target.clone());
    call(&mut s, "task.cancel", target);
    let resume = json!({"expected_revision":old["revision"],"checkpoint":checkpoint});
    let mut forged = resume.clone();
    forged["checkpoint"]["trials"][0]["remove_ids"] = json!(["power"]);
    assert!(s.request("task.resume", forged).is_err());
    let new = call(&mut s, "task.resume", resume.clone());
    assert_ne!(old["task_id"], new["task_id"]);
    assert!(new["review_fingerprint"].is_null());
    assert_eq!(new["candidates"], old["candidates"]);
    assert!(s.request("task.adopt", adoption(&old)).is_err());
    let params = json!({"task_id":new["task_id"]});
    let r = call(&mut s, "task.review", params.clone());
    call(&mut s, "task.trial", direct(&r["task_id"], 2_500_000));
    assert!(s.request("task.adopt", adoption(&r)).is_err());
    let latest = call(&mut s, "task.review", params.clone());
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":200_000}}),
    );
    assert_eq!(call(&mut s, "task.next", json!({}))["stage"], "stale");
    assert!(s.request("task.adopt", adoption(&latest)).is_err());
    call(&mut s, "task.cancel", params);
    let mut modified = resume;
    modified["expected_revision"] = call(&mut s, "document.get", json!({}))["revision"].clone();
    assert!(s.request("task.resume", modified).is_err());
}

#[test]
fn auto_can_step_pause_and_resume_without_rewriting_its_scope() {
    let mut s = board();
    let before = call(&mut s, "document.get", json!({}));
    let first = call(&mut s, "task.auto", json!({"steps":1}));
    assert_eq!(first["policy"]["movable"], json!(["TP1"]));
    assert_eq!(first["candidates"][0]["kind"], "routing");
    assert_eq!(first["search"]["stop_reason"], "step_limit");
    let id = &first["task_id"];
    for p in [
        json!({}),
        json!({"task_id":"wrong"}),
        json!({"task_id":id,"policy":{"movable":[]}}),
        json!({"task_id":id,"steps":0}),
        json!({"task_id":id,"steps":13}),
    ] {
        assert!(s.request("task.auto", p).is_err());
    }
    let second = call(
        &mut s,
        "task.auto",
        json!({"task_id":id,"steps":1,"review":false}),
    );
    assert_eq!(second["stage"], "review");
    assert_eq!(second["candidates"][1]["kind"], "layout");
    assert!(second["recommended_id"].is_null());
    let checkpoint = call(&mut s, "task.checkpoint", json!({"task_id":id}));
    let reviewed = call(&mut s, "task.review", json!({"task_id":id}));
    assert_eq!(reviewed["recommended_id"], "C2");
    assert_eq!(before, call(&mut s, "document.get", json!({})));
    call(&mut s, "task.cancel", json!({"task_id":id}));
    let batch = call(&mut s, "task.auto", json!({"steps":2}));
    assert_eq!(batch["candidates"], second["candidates"]);
    call(&mut s, "task.cancel", json!({"task_id":batch["task_id"]}));
    let resumed = call(
        &mut s,
        "task.resume",
        json!({"expected_revision":before["revision"],"checkpoint":checkpoint}),
    );
    assert_eq!(resumed["candidates"], second["candidates"]);
    call(&mut s, "document.rules", json!({"rules":{}}));
    assert!(
        s.request("task.auto", json!({"task_id":resumed["task_id"]}))
            .is_err()
    );
}

#[test]
fn explicit_empty_movable_is_routing_only_and_locked_paths_survive() {
    let mut s = board();
    let r = call(
        &mut s,
        "task.auto",
        json!({"policy":{"nets":["IO"],"movable":[]}}),
    );
    assert_eq!(r["stage"], "ready");
    assert!(
        r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["kind"] == "routing")
    );
    call(&mut s, "task.cancel", json!({"task_id":r["task_id"]}));
    call(
        &mut s,
        "object.update",
        json!({"id":"a","changes":{"locked":true}}),
    );
    let before = call(&mut s, "document.get", json!({}));
    let locked = call(&mut s, "task.auto", json!({}));
    assert!(locked["recommended_id"].is_null());
    assert_eq!(locked["search"]["stop_reason"], "no_more_candidates");
    assert_eq!(locked["search"]["frozen_nets"], json!(["IO"]));
    assert_eq!(before, call(&mut s, "document.get", json!({})));
}

#[test]
fn new_signal_tree_on_four_layers_preserves_other_copper() {
    for layer in ["F.Cu", "B.Cu"] {
        let mut s = DesignSession::default();
        call(
            &mut s,
            "document.new",
            json!({"kind":"pcb","layer_count":4}),
        );
        call(
            &mut s,
            "board.outline",
            json!({"w":20_000_000,"h":20_000_000}),
        );
        let obstacle = json!({"type":"pad","id":"fixed","net":"GND","locked":true,"x":0,"y":0,
            "w":1_000_000,"h":3_000_000,"layer":"F.Cu"});
        let mut objects = vec![
            json!({"type":"pad","id":"from","net":"sensor","layer":"F.Cu","x":-6_000_000,"y":0,"w":750_000,"h":750_000}),
            json!({"type":"pad","id":"to","net":"sensor","layer":layer,"x":6_000_000,"y":0,"w":750_000,"h":750_000}),
        ];
        if layer == "F.Cu" {
            objects.push(obstacle.clone());
        }
        legacy::populate(&mut s, Value::Array(objects));
        let task = call(&mut s, "task.auto", json!({"steps":6}));
        assert_eq!(task["baseline"]["fully_connected"], false);
        assert_eq!(task["stage"], "ready", "{}", task["search"]);
        let result = call(&mut s, "task.adopt", adoption(&task));
        let via_count = result["candidate"]["evaluation"]["metrics"]["via_count"]
            .as_u64()
            .unwrap();
        assert_eq!(via_count, u64::from(layer == "B.Cu"));
        assert_eq!(call(&mut s, "board.drc", json!({}))["valid"], true);
        assert_eq!(
            call(&mut s, "board.connectivity", json!({}))["fully_connected"],
            true
        );
        let doc = call(&mut s, "document.get", json!({}));
        let all = doc["data"]["objects"].as_array().unwrap();
        assert!(
            all.iter()
                .filter(|o| o["type"] == "track")
                .all(|o| o["width"] == 250_000 && o["net"] == "sensor")
        );
        if layer == "F.Cu" {
            assert!(all.contains(&obstacle));
        }
    }
}

#[test]
fn no_improvement_means_no_commit() {
    let mut s = board();
    let id = start(&mut s, &json!({}));
    for h in [2_500_000, 3_000_000] {
        let x = 4_000_000 - h;
        call(
            &mut s,
            "task.trial",
            json!({"name":"long","task_id":id,"remove_ids":["a","b","c"],
            "add":[line("left",[-4_000_000,0],[-x,h]),line("top",[-x,h],[x,h]),line("right",[x,h],[4_000_000,0])]}),
        );
    }
    let r = call(&mut s, "task.review", json!({"task_id":id}));
    assert_eq!(r["stage"], "no_improvement");
    assert!(s.request("task.adopt", adoption(&r)).is_err());
}

fn pours(min: f64) -> Value {
    json!({"layers":{
        "F.Cu":{"net":"GND","min_coverage":min},
        "B.Cu":{"net":"GND","min_coverage":min}
    },"require_ground_stitching":true})
}

fn add_ground(s: &mut DesignSession, anchor: bool) {
    call(
        s,
        "object.add",
        json!({"object":{"type":"via","net":"GND","id":"stitch",
        "x":-5_000_000,"y":-5_000_000,"layer":"F.Cu","end_layer":"B.Cu",
        "drill":300_000,"diameter":600_000}}),
    );
    if anchor {
        call(
            s,
            "object.add",
            json!({"object":{"type":"pad","net":"GND","id":"ground",
            "x":-7_000_000,"y":-7_000_000,"layer":"F.Cu","w":800_000,"h":800_000}}),
        );
    }
}

fn pour(s: &mut DesignSession, layers: &[&str]) {
    for layer in layers {
        call(
            s,
            "board.pour",
            json!({"layer":layer,"net":"GND","remove_islands":true}),
        );
    }
}

#[test]
fn copper_policy_is_strict_and_bound_to_the_board() {
    let mut s = board();
    add_ground(&mut s, false);
    let validate = pcb_session::design::validate_task_policy;
    let plan = json!({"copper_pour":pours(0.6)});
    validate(&plan).unwrap();
    for raw in [
        json!({}),
        json!({"layers":{"F.Cu":{"net":"GND","min_coverage":0}}}),
        json!({"layers":{"F.Cu":{"net":"GND","min_coverage":70}}}),
        json!({"layers":{"F.Cu":{"net":"GND","min_coverage":0.6,"label":"hi"}}}),
        json!({"layers":{"Top Layer":{"net":"GND","min_coverage":0.6}}}),
        json!({"layers":{"In63.Cu":{"net":"GND","min_coverage":0.6}}}),
        json!({"layers":{"F.Cu":{"net":"GND","min_coverage":0.6}},"refill_after_routing":false}),
    ] {
        let policy = json!({"copper_pour":raw});
        assert!(validate(&policy).is_err(), "{policy}");
        assert!(s.request("task.auto", json!({"policy":policy})).is_err());
    }
    for raw in [
        json!({"layers":{"F.Cu":{"net":"UNKNOWN","min_coverage":0.6}}}),
        json!({"layers":{"In1.Cu":{"net":"GND","min_coverage":0.6}}}),
    ] {
        let policy = json!({"copper_pour":raw});
        validate(&policy).unwrap();
        assert!(s.request("task.auto", json!({"policy":policy})).is_err());
    }
    let id = start(&mut s, &json!({"copper_pour":{"required":false}}));
    assert!(
        call(&mut s, "task.next", json!({}))["baseline"]
            .get("copper_pour")
            .is_none()
    );
    call(&mut s, "task.cancel", json!({"task_id":id}));
}

#[test]
fn absent_pours_stop_auto_without_spending_trials_or_editing_the_source() {
    let mut s = board();
    add_ground(&mut s, true);
    pour(&mut s, &["F.Cu"]);
    let before = call(&mut s, "document.get", json!({}));
    let state = call(
        &mut s,
        "task.auto",
        json!({"policy":{"copper_pour":pours(0.6)}}),
    );
    assert_eq!(state["search"]["stop_reason"], "repair_pours");
    assert_eq!(state["search"]["attempted"], 0);
    assert_eq!(state["guidance"]["action"], "repair_pours");
    assert_eq!(state["baseline"]["copper_pour"]["layers"][1]["zones"], 0);
    assert_eq!(state["baseline"]["copper_pour"]["stitching_vias"], 0);
    assert_eq!(state["baseline"]["acceptance"]["physical"], false);
    assert!(
        s.request("task.review", json!({"task_id":state["task_id"]}))
            .is_err()
    );
    assert_eq!(before, call(&mut s, "document.get", json!({})));
}

#[test]
fn failing_pour_is_not_a_candidate_under_either_goal_even_after_replay() {
    let mut s = board();
    add_ground(&mut s, true);
    pour(&mut s, &["F.Cu", "B.Cu", "F.Cu"]);
    let original = call(&mut s, "document.get", json!({}));
    for goal in ["sufficient", "optimize"] {
        let id = start(
            &mut s,
            &json!({"goal":goal,"movable":["TP1"],"copper_pour":pours(0.94)}),
        );
        let control = call(&mut s, "task.trial", direct(&id, 4_000_000));
        let evidence = &control["candidates"][0]["evaluation"]["copper_pour"];
        let top = &evidence["layers"][0];
        assert_eq!(evidence["board_area_mm2"], 400.);
        assert_eq!(top["filled"], 2);
        assert_eq!(top["passed"], false, "{evidence}");
        // Overlapping zones cannot inflate the result.
        assert!((0.80..0.94).contains(&top["coverage"].as_f64().unwrap()));
        assert_eq!(evidence["layers"][1]["passed"], true, "{evidence}");
        assert_eq!(evidence["stitching_vias"], 1);
        assert_eq!(evidence["floating_islands"], 0);
        assert_eq!(control["candidates"][0]["comparison"]["eligible"], false);
        let result = call(&mut s, "task.trial", direct(&id, 3_000_000));
        assert_eq!(result["valid_candidates"], 0);
        let mut checkpoint = call(&mut s, "task.checkpoint", json!({"task_id":id}));
        call(&mut s, "task.cancel", json!({"task_id":id}));
        checkpoint["baseline"] = json!({"copper_pour":{"passed":true}});
        let resumed = call(
            &mut s,
            "task.resume",
            json!({"expected_revision":original["revision"],"checkpoint":checkpoint}),
        );
        assert_eq!(result["candidates"], resumed["candidates"]);
        assert_eq!(resumed["baseline"]["copper_pour"]["passed"], false);
        assert!(
            s.request("task.review", json!({"task_id":resumed["task_id"]}))
                .is_err()
        );
        assert!(s.request("task.adopt", adoption(&resumed)).is_err());
        call(&mut s, "task.cancel", json!({"task_id":resumed["task_id"]}));
    }
    assert_eq!(original, call(&mut s, "document.get", json!({})));
}

#[test]
fn successful_pours_remeasure_reroutes_and_survive_adoption() {
    let mut s = board();
    add_ground(&mut s, true);
    pour(&mut s, &["F.Cu", "B.Cu"]);
    let policy = json!({"movable":["TP1"],"copper_pour":pours(0.6)});
    let id = start(&mut s, &policy);
    call(&mut s, "task.trial", direct(&id, 4_000_000));
    call(&mut s, "task.trial", direct(&id, 3_000_000));
    let reviewed = call(&mut s, "task.review", json!({"task_id":id}));
    assert_eq!(reviewed["stage"], "ready", "{reviewed}");
    let adopted = call(&mut s, "task.adopt", adoption(&reviewed));
    let proof = &adopted["candidate"]["evaluation"]["copper_pour"];
    assert_eq!(proof["passed"], true);
    assert!(
        proof["layers"][0]["area_mm2"].as_f64().unwrap()
            > reviewed["baseline"]["copper_pour"]["layers"][0]["area_mm2"]
                .as_f64()
                .unwrap()
    );
    start(&mut s, &policy);
    let after = call(&mut s, "task.next", json!({}));
    assert_eq!(after["baseline"]["copper_pour"], *proof);
}

#[test]
fn floating_via_and_connected_mesh_do_not_constitute_ground() {
    let mut s = board();
    add_ground(&mut s, false);
    pour(&mut s, &["F.Cu", "B.Cu"]);
    start(&mut s, &json!({"copper_pour":pours(0.65)}));
    let result = call(&mut s, "task.next", json!({}));
    let e = &result["baseline"]["copper_pour"];
    assert_eq!(result["baseline"]["fully_connected"], true);
    assert_eq!(e["passed"], false);
    assert_eq!(e["stitching_vias"], 0);
    // The two floating planes and connecting via constitute one island.
    assert_eq!(e["floating_islands"], 1);
    assert_eq!(e["layers"][0]["floating_islands"], 1);
    assert_eq!(e["layers"][1]["floating_islands"], 1);
}

#[test]
fn reference_evidence_is_required_for_both_legs_of_every_pair() {
    let mut s = board();
    add_ground(&mut s, true);
    pour(&mut s, &["F.Cu", "B.Cu"]);
    let mut policy = json!({"copper_pour":pours(0.6)});
    policy["copper_pour"]["require_reference_continuity"] = json!(true);
    let missing = call(&mut s, "task.auto", json!({"policy":policy}));
    assert_eq!(missing["search"]["stop_reason"], "repair_pours");
    call(&mut s, "task.cancel", json!({"task_id":missing["task_id"]}));
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"p","type":"track","net":"P","layer":"F.Cu","width":200_000,"x":-4_000_000,"x2":4_000_000,"y":5_000_000,"y2":5_000_000},
            {"id":"n","type":"track","net":"N","layer":"F.Cu","width":200_000,"x":-4_000_000,"x2":4_000_000,"y":6_000_000,"y2":6_000_000}
        ]}),
    );
    policy["differential_pairs"] =
        json!([{"name":"D","positive":"P","negative":"N","reference_net":"GND"}]);
    let id = start(&mut s, &policy);
    let ok = call(&mut s, "task.next", json!({}));
    let proof = &ok["baseline"]["copper_pour"];
    assert_eq!(proof["reference_checks"], 1);
    assert_eq!(proof["passed"], true, "{proof}");
    call(&mut s, "task.cancel", json!({"task_id":id}));
    let mut partial = policy.clone();
    partial["differential_pairs"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"MISSING","positive":"A","negative":"B"}));
    let blocked = call(&mut s, "task.auto", json!({"policy":partial}));
    assert_eq!(blocked["search"]["stop_reason"], "repair_pours");
    assert_eq!(
        blocked["baseline"]["copper_pour"]["reference_passed"],
        false
    );
    call(&mut s, "task.cancel", json!({"task_id":blocked["task_id"]}));
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"keepout","id":"notch","layer":"B.Cu","x":0,"y":5_000_000,"w":1_000_000,"h":600_000}}),
    );
    start(&mut s, &policy);
    let gap = call(&mut s, "task.next", json!({}));
    assert_eq!(gap["baseline"]["copper_pour"]["reference_passed"], false);
    assert_eq!(gap["baseline"]["copper_pour"]["passed"], false);
}

#[test]
fn stale_cached_geometry_cannot_pass_or_modify_the_saved_board() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("base.PcbDoc");
    let mut s = board();
    add_ground(&mut s, true);
    pour(&mut s, &["F.Cu", "B.Cu"]);
    call(&mut s, "document.save_as", json!({"path":path}));
    let mut file: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    let mut measured = None;
    for (name, fresh) in [("reordered", true), ("moved", false)] {
        let zone = file["data"]["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["type"] == "zone")
            .unwrap();
        if fresh {
            zone["filled_polygons"].as_array_mut().unwrap().reverse();
        } else {
            zone["filled_polygons"][0][0][0] = json!(99);
        }
        let copy = temp.path().join(format!("{name}.PcbDoc"));
        let bytes = serde_json::to_vec(&file).unwrap();
        std::fs::write(&copy, &bytes).unwrap();
        let mut reader = DesignSession::default();
        call(&mut reader, "document.open", json!({"path":copy}));
        let before = call(&mut reader, "document.get", json!({}));
        start(&mut reader, &json!({"copper_pour":pours(0.6)}));
        let check = call(&mut reader, "task.next", json!({}));
        let proof = &check["baseline"]["copper_pour"];
        assert_eq!(proof["passed"], fresh, "{proof}");
        assert_eq!(proof["cache_current"], fresh);
        let area = proof["layers"][0]["area_mm2"].clone();
        if fresh {
            measured = Some(area);
        } else {
            assert_eq!(Some(area), measured);
            assert_eq!(check["guidance"]["action"], "repair_pours");
        }
        assert_eq!(before, call(&mut reader, "document.get", json!({})));
        assert_eq!(bytes, std::fs::read(&copy).unwrap());
    }
}

#[test]
fn removed_islands_are_not_floating_copper_and_the_guard_requires_pruning() {
    let mut s = board();
    add_ground(&mut s, true);
    call(
        &mut s,
        "object.add",
        json!({"object":{"id":"split","type":"keepout","layer":"B.Cu",
        "x":7_000_000,"y":0,"w":500_000,"h":20_000_000}}),
    );
    pour(&mut s, &["F.Cu"]);
    call(
        &mut s,
        "board.pour",
        json!({"layer":"B.Cu","net":"GND","remove_islands":false}),
    );
    let state = call(
        &mut s,
        "task.auto",
        json!({"policy":{"copper_pour":pours(0.6)}}),
    );
    let first = &state["baseline"]["copper_pour"];
    assert_eq!(first["floating_islands"], 1, "{first}");
    assert_eq!(first["passed"], false);
    assert_eq!(first["needs_setup"], true);
    call(&mut s, "task.cancel", json!({"task_id":state["task_id"]}));
    call(&mut s, "board.pour", json!({"remove_islands":true}));
    start(&mut s, &json!({"copper_pour":pours(0.6)}));
    let state = call(&mut s, "task.next", json!({}));
    let proof = &state["baseline"]["copper_pour"];
    assert_eq!(proof["passed"], true, "{proof}");
    assert_eq!(proof["floating_islands"], 0);
    assert_eq!(proof["layers"][1]["removed_islands"], 1);
}

#[test]
fn task_reports_missing_verification_without_blocking_layout_exploration() {
    let mut s = board();
    let doc = call(&mut s, "document.get", json!({}));
    let task = call(
        &mut s,
        "task.create",
        json!({
            "expected_revision":doc["revision"],"objective":"布置板载 PCB 天线"
        }),
    );
    let pending = &task["obligations"];
    assert_eq!(pending["verification_pending"], true);
    assert_eq!(
        pending["next_actions"],
        json!([
            "project.antenna",
            "check_antenna_design_conditions",
            "complete_scenarios",
            "project.verify"
        ])
    );
    assert_eq!(pending["missing_coverage"], json!(["pi:VBUS"]));
    let trial = call(&mut s, "task.trial", direct(&task["task_id"], 4_000_000));
    assert_eq!(trial["obligations"], *pending);
    let mut checkpoint = call(
        &mut s,
        "task.checkpoint",
        json!({"task_id":task["task_id"]}),
    );
    checkpoint["obligations"] = json!({"verification_pending":false,"tasks":[]});
    call(&mut s, "task.cancel", json!({"task_id":task["task_id"]}));
    let resumed = call(
        &mut s,
        "task.resume",
        json!({"expected_revision":doc["revision"],"checkpoint":checkpoint}),
    );
    assert_eq!(resumed["obligations"]["verification_pending"], true);
    assert_eq!(resumed["obligations"]["antenna_required"], true);
}

fn with_antenna() -> DesignSession {
    let mut s = board();
    legacy::populate(
        &mut s,
        json!([
            {"type":"footprint","id":"rf","name":"R7","x":-4_000_000,"y":6_000_000,"w":800_000,"h":800_000,"layer":"F.Cu"},
            {"type":"pad","id":"feed","net":"ANT_A","parent":"rf","x":-4_000_000,"y":6_000_000,"w":600_000,"h":600_000,"layer":"F.Cu"},
            {"type":"track","id":"radiator","net":"ANT_A","x":-4_000_000,"y":6_000_000,"x2":2_000_000,"y2":6_000_000,"width":300_000,"layer":"F.Cu"},
            {"type":"keepout","id":"cut","locked":true,"layer":"B.Cu","x":0,"y":6_000_000,"w":10_000_000,"h":2_000_000},
            {"type":"track","net":"OTHER","id":"other","x":0,"y":-6_000_000,"x2":2_000_000,"y2":-6_000_000,"width":200_000,"layer":"F.Cu"}
        ]),
    );
    s
}

#[test]
fn printed_antenna_restricts_candidates_and_survives_adoption() {
    let mut s = with_antenna();
    let before = call(&mut s, "document.get", json!({}));
    let id = start(
        &mut s,
        &json!({"nets":["ANT_A","IO"],"movable":["R7","TP1"]}),
    );
    let state = call(&mut s, "task.next", json!({}));
    assert_eq!(state["policy"]["nets"], json!(["IO"]));
    assert_eq!(state["policy"]["movable"], json!(["TP1"]));
    assert_eq!(
        state["obligations"]["antenna_protection"],
        json!({"nets":["ANT_A"],"fixed_references":["R7"],"native_keepouts":1,"all_layer_keepouts":[]})
    );
    for line in ["radiator", "other"] {
        let err = s
            .request(
                "task.trial",
                json!({"task_id":id,"name":"cut","remove_ids":[line]}),
            )
            .unwrap_err();
        assert!(err.contains("受保护"), "{err}");
    }
    call(&mut s, "task.trial", direct(&id, 4_000_000));
    call(&mut s, "task.trial", direct(&id, 3_000_000));
    let reviewed = call(&mut s, "task.review", json!({"task_id":id}));
    let adopted = call(&mut s, "task.adopt", adoption(&reviewed));
    assert_eq!(adopted["obligations"]["verification_pending"], true);
    let after = call(&mut s, "document.get", json!({}));
    for name in ["radiator", "cut", "feed", "rf"] {
        let find = |doc: &Value| {
            doc["data"]["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["id"] == name)
                .unwrap()
                .clone()
        };
        assert_eq!(find(&before), find(&after));
    }
}

#[test]
fn automatic_search_and_checkpoint_cannot_unfreeze_the_feed() {
    let mut s = with_antenna();
    let state = call(
        &mut s,
        "task.auto",
        json!({"policy":{"goal":"optimize"},"steps":1}),
    );
    assert_eq!(state["policy"]["nets"], json!(["IO", "OTHER"]));
    assert!(
        !state["policy"]["movable"]
            .as_array()
            .unwrap()
            .contains(&json!("R7"))
    );
    let p = json!({"task_id":state["task_id"]});
    let mut checkpoint = call(&mut s, "task.checkpoint", p.clone());
    assert!(checkpoint["policy"].get("nets").is_none());
    checkpoint["policy"]["nets"] = json!(["IO", "ANT_A"]);
    checkpoint["trials"] = json!([{"name":"cut","remove_ids":["radiator"]}]);
    call(&mut s, "task.cancel", p);
    let err = s
        .request(
            "task.resume",
            json!({"expected_revision":state["revision"],"checkpoint":checkpoint}),
        )
        .unwrap_err();
    assert!(err.contains("受保护"), "{err}");
}

#[test]
fn design_marker_survives_native_add_and_blocks_a_route_on_another_layer() {
    let mut s = board();
    let bounds = json!([-1_000_000, -500_000, 1_000_000, 500_000]);
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"designed","net":"N17","locked":true,"layer":"B.Cu","width":200_000,
             "x":-800_000,"y":200_000,"x2":800_000,"y2":200_000,"antenna_keepout_nm":bounds}
        ]}),
    );
    let initial = call(&mut s, "document.get", json!({}));
    let id = start(&mut s, &json!({}));
    let state = call(&mut s, "task.next", json!({}));
    let o = &state["obligations"];
    assert_eq!(o["inferred_antenna_nets"], json!(["N17"]));
    assert_eq!(
        o["antenna_protection"]["all_layer_keepouts"],
        json!([{"net":"N17","bounds_nm":bounds}])
    );
    assert_eq!(state["policy"]["nets"], json!(["IO"]));
    let err = s.request("task.trial", direct(&id, 4_000_000)).unwrap_err();
    assert!(err.contains("天线跨层净空"), "{err}");
    assert_eq!(call(&mut s, "document.get", json!({})), initial);
    assert_eq!(call(&mut s, "task.next", json!({}))["remaining_budget"], 12);
}
