#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|e| panic!("{method} {e}"))
}

fn setup(locked: bool) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":14_000_000,"h":6_000_000}),
    );
    let pad = |name: &str, x: i64| {
        json!({"type":"pad","id":name,"name":name,"net":"rail_A","x":x,"y":0,
        "w":800_000,"h":800_000,"shape":"rect","layer":"F.Cu"})
    };
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("s",-5_000_000),pad("t",5_000_000),
        {"type":"track","id":"wire","net":"rail_A","x":-5_000_000,"x2":5_000_000,"y":0,"y2":0,
        "layer":"F.Cu","width":250_000,"locked":locked}]}),
    );
    s
}
fn policy(limit: f64) -> Value {
    json!({"policy":{"aesthetic_target":0,"power_distribution":{"layers":["F.Cu"]},
      "simulations":[{"name":"full","params":{"mode":"pi","net":"rail_A","source":"s",
      "loads":[{"pad":"t","current_a":1.0}],"max_drop_mv":limit}}]},"steps":7})
}
#[test]
fn mixed_copper_measured_against_same_model_and_replayed() {
    let mut s = setup(false);
    let before = call(&mut s, "document.get", json!({}));
    let result = call(&mut s, "task.auto", policy(10.));
    assert_eq!(
        result["baseline"]["power_distribution"]["rails"][0]["model"],
        "sheet_dc"
    );
    assert_eq!(result["baseline"]["simulation"]["status"], "failed");
    assert_eq!(result["stage"], "ready", "{result}");
    assert_eq!(call(&mut s, "document.get", json!({})), before);
    let id = &result["task_id"];
    let checkpoint = call(&mut s, "task.checkpoint", json!({"task_id":id}));
    call(&mut s, "task.cancel", json!({"task_id":id}));
    let mut fake = checkpoint.clone();
    fake["trials"][0]["pdn"][0]["layer"] = json!("B.Cu");
    assert!(
        s.request(
            "task.resume",
            json!({"expected_revision":before["revision"],"checkpoint":fake})
        )
        .is_err()
    );
    let opened = call(
        &mut s,
        "task.resume",
        json!({"expected_revision":before["revision"],"checkpoint":checkpoint}),
    );
    let review = call(&mut s, "task.review", json!({"task_id":opened["task_id"]}));
    assert_eq!(review["recommended_id"], result["recommended_id"]);
    let commit = call(
        &mut s,
        "task.adopt",
        json!({"task_id":review["task_id"],"candidate_id":review["recommended_id"],
        "expected_revision":review["revision"],"expected_fingerprint":review["review_fingerprint"]}),
    );
    let rail = &commit["candidate"]["evaluation"]["power_distribution"]["rails"][0];
    assert!(rail["area_mm2"].as_f64().unwrap() > 0.);
    assert!(rail["drop_mv"].as_f64().unwrap() <= 10.);
    assert_eq!(call(&mut s, "board.drc", json!({}))["valid"], true);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(
        call(&mut s, "document.get", json!({}))["data"],
        before["data"]
    );
}
#[test]
fn disabled_or_satisfied_search_does_not_overwrite_a_rail() {
    let mut s = setup(false);
    let mut input = policy(60.);
    input["policy"]["power_distribution"]["mode"] = json!("auto");
    let result = call(&mut s, "task.auto", input);
    assert_eq!(result["stage"], "satisfied");
    assert_eq!(result["candidates"], json!([]));
    let mut s = setup(false);
    let result = call(&mut s, "task.auto", policy(60.));
    assert_eq!(result["stage"], "no_improvement");
    assert!(result["recommended_id"].is_null());
}
#[test]
fn permissions_and_unmeasured_rails_fail_closed() {
    let mut s = setup(true);
    for settings in [
        json!({"nets":["missing"]}),
        json!({"layers":["In1.Cu"]}),
        json!({"min_neck_mm":-1}),
        json!({"mode":"force"}),
    ] {
        let mut input = policy(10.);
        input["policy"]["power_distribution"] = settings;
        assert!(s.request("task.auto", input).is_err());
    }
    assert!(
        s.request("task.auto", json!({"policy":{"power_distribution":{}}}))
            .is_err()
    );
    let r = call(&mut s, "task.auto", policy(10.));
    let mut trial = json!({"name":"unauthorized","task_id":r["task_id"],"pdn":[{"net":"rail_A","layer":"F.Cu","method":"local_pour"}]});
    assert!(s.request("task.trial", trial.clone()).is_err());
    trial["pdn"][0]["method"] = json!("hybrid");
    trial["remove_ids"] = json!(["wire"]);
    assert!(s.request("task.trial", trial).is_err());
    assert!(
        r["candidates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v["changes"]["removed"] == 0)
    );
}

#[test]
fn a_missing_target_is_searchable_but_an_unrelated_pour_still_requires_setup() {
    for (net, expected) in [("rail_A", true), ("GND", false)] {
        let mut s = setup(false);
        call(
            &mut s,
            "object.add",
            json!({"object":{"type":"pad","name":"g","net":"GND","x":0,"y":2_000_000,"w":500_000,"h":500_000,"layer":"F.Cu"}}),
        );
        let mut input = policy(10.);
        input["policy"]["copper_pour"] = json!({"layers":{"F.Cu":{"net":net,"min_coverage":0.03}}});
        let r = call(&mut s, "task.auto", input);
        assert_eq!(r["recommended_id"].is_string(), expected, "{}", r["search"]);
        assert_eq!(r["search"]["stop_reason"] == "repair_pours", !expected);
    }
}
#[test]
fn same_layer_supplies_can_be_solved_together_without_widening_the_edit_scope() {
    let mut s = setup(false);
    let pad = |name: &str, x: i64| json!({"type":"pad","id":name,"name":name,"net":"B","x":x,"y":1_800_000,"w":650_000,"h":650_000,"layer":"F.Cu"});
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("b1",-5_000_000),pad("b2",5_000_000),
        {"type":"track","id":"t2","net":"B","x":-5_000_000,"x2":5_000_000,"y":1_800_000,"y2":1_800_000,
        "layer":"F.Cu","width":250_000}]}),
    );
    let mut input = policy(10.);
    input["policy"]["simulations"].as_array_mut().unwrap().push(json!({"name":"other","params":{
      "mode":"pi","net":"B","source":"b1","loads":[{"pad":"b2","current_a":1.0}],"max_drop_mv":10}}));
    let result = call(&mut s, "task.auto", input);
    let winner = result["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == result["recommended_id"])
        .unwrap();
    assert_eq!(winner["changes"]["power"].as_array().unwrap().len(), 2);
    assert_eq!(winner["evaluation"]["simulation"]["status"], "satisfied");
}
#[test]
fn an_eroded_strip_cannot_satisfy_the_minimum_copper_neck() {
    let mut s = setup(false);
    call(
        &mut s,
        "board.pour",
        json!({"net":"rail_A","layer":"F.Cu","points":[[-5_500_000,-200_000],[5_500_000,-200_000],[5_500_000,200_000],[-5_500_000,200_000]]}),
    );
    let mut input = policy(60.);
    input["policy"]["power_distribution"]["min_neck_mm"] = json!(1.2);
    let result = call(&mut s, "task.auto", input);
    assert_eq!(result["baseline"]["acceptance"]["physical"], false);
    assert!(result["baseline"]["power_distribution"]["rails"][0]["neck_mm"].is_number());
    assert_eq!(
        result["candidates"],
        json!([]),
        "the original pour is not AI managed"
    );
}
#[test]
fn physical_failures_are_not_valid_alternatives() {
    let mut s = setup(false);
    let mut input = policy(60.);
    input["policy"]["power_distribution"]["max_current_density_a_mm2"] = json!(0.01);
    let result = call(&mut s, "task.auto", input);
    assert_eq!(result["valid_candidates"], 0);
    assert!(result["recommended_id"].is_null());
    assert!(result["candidates"].as_array().unwrap().len() >= 2);
}
#[test]
fn clock_or_signal_network_cannot_be_reclassified_by_a_pi_request() {
    let mut s = setup(false);
    let mut input = policy(10.);
    input["policy"]["simulations"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name":"clock","params":{
      "mode":"si","signal_net":"rail_A","from_pad":"s","to_pad":"t","max_overshoot_pct":10}}));
    assert!(
        s.request("task.auto", input)
            .unwrap_err()
            .contains("不是可规划")
    );
}
