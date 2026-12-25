#![cfg(not(target_arch = "wasm32"))]
//! Same copper and operating points through the native task API, including
//! the mandatory re-evaluation at checkpoint restore and final adoption.
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|err| panic!("{m}: {err}"))
}
fn path(height: i64) -> Vec<Value> {
    let x = 4_000_000 - height;
    let points = if height == 0 {
        vec![[-x, 0], [x, 0]]
    } else {
        vec![[-4_000_000, 0], [-x, height], [x, height], [4_000_000, 0]]
    };
    points.windows(2).enumerate().map(|(i,p)|json!({"type":"track","id":format!("path-{height}-{i}"),"net":"A","layer":"F.Cu","width":200_000,
        "x":p[0][0],"y":p[0][1],"x2":p[1][0],"y2":p[1][1]})).collect()
}
fn board() -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":16_000_000}),
    );
    let mut objects = path(2_000_000);
    for (net, y) in [("A", 0), ("B", -600_000)] {
        for (pin, x) in [("in", -4_000_000), ("out", 4_000_000)] {
            objects.push(
                json!({"type":"pad","id":format!("{net}-{pin}"),"layer":"F.Cu",
              "net":net,"x":x,"y":y,"w":350_000,"h":350_000,"shape":"rect"}),
            );
        }
    }
    objects.push(json!({"type":"track","id":"back","net":"B","layer":"F.Cu",
              "x":-4_000_000,"y":-600_000,"x2":4_000_000,"y2":-600_000,"width":200_000}));
    call(&mut s, "object.add_many", json!({"objects":objects}));
    call(
        &mut s,
        "board.pour",
        json!({"net":"GND","layer":"B.Cu","remove_islands":false}),
    );
    s
}
// Isolate the SI margin fixture from geometric failures. The separate
// zero-allowance tests below use exactly the same copper and endpoints.
fn policy(target: f64, limit: f64) -> Value {
    json!({"movable":[],"aesthetic_target":0,
        "differential_pairs":[{"name":"link","positive":"A","negative":"B","max_gap":250_000,"max_uncoupled":12_000_000}],
        "simulations":[{"name":"receiver","params":{"mode":"si",
        "signal_net":"A","from_pad":"A-in","to_pad":"A-out",
        "negative_net":"B","negative_from_pad":"B-in","negative_to_pad":"B-out",
        "driver_model":{"kind":"thevenin","device":"Synthetic test source","source_kind":"measurement",
        "source_ref":"Test bench fixture A","conditions":"3.3 V, symmetric","from_pad":"A-in","negative_from_pad":"B-in","rise_ns":0.8,
        "points":[{"current_ma":0,"voltage_v":3.3},{"current_ma":40,"voltage_v":1.5}]},
        "load_ohm":45,"load_pf":3,"max_skew_ps":limit,"max_overshoot_pct":100.0},"targets":{"skew_ps":target}}]})
}
fn create(s: &mut DesignSession, p: &Value) -> Value {
    let rev = call(s, "document.get", json!({}))["revision"].clone();
    call(
        s,
        "task.create",
        json!({"objective":"check operating margin","expected_revision":rev,"policy":p}),
    )
}
fn patch(task: &Value, h: i64) -> Value {
    json!({"name":"redraw","task_id":task["task_id"],"remove_ids":["path-2000000-0","path-2000000-1","path-2000000-2"],"add":path(h)})
}
fn adopt(task: &Value) -> Value {
    json!({"task_id":task["task_id"],"candidate_id":task["recommended_id"],
        "expected_revision":task["revision"],"expected_fingerprint":task["review_fingerprint"]})
}

#[test]
fn qualified_clean_baseline_stops_and_cannot_be_replaced() {
    let mut s = board();
    let before = call(&mut s, "document.get", json!({}));
    let task = call(&mut s, "task.auto", json!({"policy":policy(50.,100.)}));
    assert_eq!(
        task["stage"], "satisfied",
        "{}",
        task["baseline"]["acceptance"]
    );
    assert_eq!(task["search"]["attempted"], 0);
    assert_eq!(task["search"]["stop_reason"], "satisfied");
    assert_eq!(task["next_actions"], json!(["keep_baseline"]));
    assert_eq!(task["baseline"]["routing_quality"]["passed"], true);
    let state = call(&mut s, "task.trial", patch(&task, 0));
    assert_eq!(state["candidates"][0]["comparison"]["improved"], false);
    let review = call(&mut s, "task.review", json!({"task_id":task["task_id"]}));
    assert!(review["recommended_id"].is_null());
    assert!(s.request("task.adopt", adopt(&review)).is_err());
    assert_eq!(before, call(&mut s, "document.get", json!({})));
}

#[test]
fn margin_is_measured_again_on_trial_resume_and_adoption() {
    let mut s = board();
    let task = create(&mut s, &policy(0.1, 100.));
    assert_eq!(task["baseline"]["acceptance"]["status"], "margin");
    assert_eq!(task["baseline"]["hotspots"][0]["code"], "SIMULATION");
    let first = call(&mut s, "task.trial", patch(&task, 1_000_000));
    let miss = &first["candidates"][0];
    assert_eq!(miss["evaluation"]["acceptance"]["status"], "margin");
    assert_eq!(miss["comparison"]["eligible"], false);
    let next = call(&mut s, "task.trial", patch(&task, 0));
    let pass = &next["candidates"][1];
    assert_eq!(pass["evaluation"]["acceptance"]["status"], "satisfied");
    assert_eq!(pass["comparison"]["improved"], true);
    let params = json!({"task_id":task["task_id"]});
    let reviewed = call(&mut s, "task.review", params.clone());
    assert_eq!(reviewed["recommended_id"], "C2");
    let checkpoint = call(&mut s, "task.checkpoint", params.clone());
    call(&mut s, "task.cancel", params);
    let resumed = call(
        &mut s,
        "task.resume",
        json!({"expected_revision":task["revision"],"checkpoint":checkpoint}),
    );
    assert_eq!(resumed["candidates"], reviewed["candidates"]);
    assert!(s.request("task.adopt", adopt(&reviewed)).is_err());
    let review = call(&mut s, "task.review", json!({"task_id":resumed["task_id"]}));
    let committed = call(&mut s, "task.adopt", adopt(&review));
    assert_eq!(
        committed["candidate"]["evaluation"]["simulation"],
        pass["evaluation"]["simulation"]
    );
}

#[test]
fn unknown_is_never_accepted_and_inference_is_advisory() {
    let mut s = board();
    let mut p = policy(50., 100.);
    p["simulations"][0]["params"]["to_pad"] = json!("missing");
    let task = create(&mut s, &p);
    assert_eq!(task["baseline"]["acceptance"]["status"], "unknown");
    let next = call(&mut s, "task.trial", patch(&task, 0));
    assert_eq!(next["valid_candidates"], 0);
    assert_eq!(next["candidates"][0]["comparison"]["eligible"], false);
    call(&mut s, "task.cancel", json!({"task_id":task["task_id"]}));
    p["simulations"] = json!([]);
    let auto = create(&mut s, &p);
    let sim = &auto["baseline"]["simulation"];
    assert_eq!(sim["inferred"], true);
    assert_eq!(sim["cases"].as_array().unwrap().len(), 1);
    assert_eq!(auto["baseline"]["acceptance"]["status"], "unverified");
    let trial = call(&mut s, "task.trial", patch(&auto, 0));
    assert_eq!(
        trial["candidates"][0]["evaluation"]["simulation"]["inputs"],
        sim["inputs"]
    );
    call(&mut s, "task.cancel", json!({"task_id":auto["task_id"]}));
    p["auto_si"] = json!(false);
    let untested = create(&mut s, &p);
    assert_eq!(
        untested["baseline"]["simulation"]["status"],
        "not_configured"
    );
    assert_eq!(untested["baseline"]["acceptance"]["satisfied"], false);
}

#[test]
fn explicit_limits_and_connectivity_cannot_be_traded_for_a_score() {
    let mut s = board();
    let mut p = policy(50., 100.);
    p["differential_pairs"][0]["max_uncoupled"] = json!(0);
    let task = create(&mut s, &p);
    let e = &task["baseline"];
    assert_eq!(e["simulation"]["status"], "satisfied");
    assert_eq!(e["acceptance"]["physical"], false);
    let first = call(&mut s, "task.trial", patch(&task, 0));
    assert_eq!(first["candidates"][0]["comparison"]["eligible"], false);
    let mut broken = patch(&task, 0);
    broken["add"][0]["x2"] = json!(2_000_000);
    let next = call(&mut s, "task.trial", broken);
    let c = &next["candidates"][1];
    assert_eq!(c["evaluation"]["fully_connected"], false);
    assert_eq!(c["comparison"]["eligible"], false);
}

#[test]
fn invalid_policies_are_rejected_before_occupying_a_board() {
    let mut s = board();
    for p in [
        policy(21., 20.),
        json!({"goal":"ignore"}),
        json!({"aesthetic_target":101}),
        json!({"aesthetic_tolerance":-1}),
    ] {
        assert!(s.request("task.auto", json!({"policy":p})).is_err());
        assert_eq!(call(&mut s, "task.next", json!({}))["active"], false);
    }
}

#[test]
fn automatic_feedback_uses_the_measured_delay_and_stops_after_coverage() {
    let mut s = board();
    call(
        &mut s,
        "object.remove_many",
        json!({"ids":["path-2000000-0","path-2000000-1","path-2000000-2"]}),
    );
    let points = [
        [-4_000_000, 0],
        [-4_000_000, 1_200_000],
        [-3_600_000, 1_600_000],
        [3_600_000, 1_600_000],
        [4_000_000, 1_200_000],
        [4_000_000, 0],
    ];
    let turn: Vec<_> = points
        .windows(2)
        .enumerate()
        .map(|(i, p)| {
            json!({"type":"track","id":format!("u-{i}"),"net":"A","layer":"F.Cu","width":200_000,
        "x":p[0][0],"y":p[0][1],"x2":p[1][0],"y2":p[1][1]})
        })
        .collect();
    call(&mut s, "object.add_many", json!({"objects":turn}));
    let before = call(&mut s, "document.get", json!({}));
    let task = call(
        &mut s,
        "task.auto",
        json!({"steps":12,"policy":policy(10.,25.)}),
    );
    assert_eq!(task["baseline"]["simulation"]["status"], "margin");
    let first = &task["candidates"][0];
    assert_eq!(first["name"], "仿真偏斜补偿 · A", "{}", task["search"]);
    assert_eq!(first["changes"]["updated"], 5);
    assert_eq!(first["comparison"]["delta"]["bend_count"], 0);
    assert_eq!(first["evaluation"]["simulation"]["status"], "satisfied");
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    assert_eq!(task["search"]["stop_reason"], "satisfied");
    assert_eq!(task["valid_candidates"], 2);
    assert!(task["remaining_budget"].as_u64().unwrap() > 0);
    assert_eq!(call(&mut s, "document.get", json!({})), before);
    let result = call(&mut s, "task.adopt", adopt(&task));
    assert_eq!(
        result["candidate"]["evaluation"]["acceptance"]["satisfied"],
        true
    );
}

#[test]
fn estimated_overshoot_does_not_trigger_a_reroute_or_a_verified_pass() {
    let mut s = board();
    let mut p = policy(50., 100.);
    let params = &mut p["simulations"][0]["params"];
    params.as_object_mut().unwrap().remove("driver_model");
    params["source_ohm"] = json!(10);
    params["load_ohm"] = json!(100_000);
    params["rise_ns"] = json!(0.1);
    params["max_overshoot_pct"] = json!(0.0);
    let task = call(&mut s, "task.auto", json!({"policy":p}));
    let baseline = &task["baseline"];
    assert_eq!(baseline["simulation"]["status"], "failed");
    assert_eq!(baseline["simulation"]["decision"], "warning");
    assert_eq!(baseline["acceptance"]["satisfied"], false);
    assert_eq!(baseline["acceptance"]["eligible"], false);
    assert_eq!(task["stage"], "warning");
    assert_eq!(task["search"]["attempted"], 0);
    assert_eq!(task["next_actions"], json!(["review_simulation"]));
}

// Same high-impedance receiver and 10-ohm stimulus in both trials. Only the
// source evidence changes, so a nominal miss alone cannot select a strategy.
fn overshoot_policy(measured: bool) -> Value {
    let mut p = policy(50., 100.);
    let params = &mut p["simulations"][0]["params"];
    params["load_ohm"] = json!(100_000);
    params["max_overshoot_pct"] = json!(10.);
    if measured {
        params["driver_model"]["rise_ns"] = json!(0.1);
        params["driver_model"]["points"][1]["voltage_v"] = json!(2.9);
    } else {
        params.as_object_mut().unwrap().remove("driver_model");
        params["source_ohm"] = json!(10.);
        params["rise_ns"] = json!(0.1);
        params["step_v"] = json!(3.3);
    }
    p
}

#[test]
fn independent_layout_repair_does_not_promote_an_estimated_miss_to_a_hotspot() {
    let mut s = board();
    let mut p = overshoot_policy(false);
    p["differential_pairs"][0]["max_uncoupled"] = json!(0);
    let task = call(&mut s, "task.auto", json!({"policy":p,"steps":1}));
    let b = &task["baseline"];
    let case = &b["simulation"]["cases"][0];
    assert_eq!(case["verdict"]["overshoot_exceeded"], true);
    assert_eq!(case["verdict"]["qualified"], false);
    assert_eq!(case["decision"], "warning");
    assert_eq!(b["acceptance"]["physical"], false);
    assert!(task["search"]["attempted"].as_u64().unwrap() > 0);
    assert!(
        b["hotspots"]
            .as_array()
            .unwrap()
            .iter()
            .all(|h| h["code"] != "SIMULATION"),
        "{}",
        b["hotspots"]
    );
}

#[test]
fn qualified_overshoot_alone_prompts_exploration_without_a_hard_failure() {
    let mut s = board();
    let before = call(&mut s, "document.get", json!({}));
    let task = call(
        &mut s,
        "task.auto",
        json!({"policy":overshoot_policy(true),"steps":1}),
    );
    let b = &task["baseline"];
    let case = &b["simulation"]["cases"][0];
    assert_eq!(case["reference_analysis"]["status"], "stable");
    assert_eq!(case["verdict"]["qualified"], true);
    assert_eq!(case["verdict"]["overshoot_exceeded"], true);
    assert_eq!(case["verdict"]["skew_exceeded"], false);
    assert_eq!(case["status"], "failed");
    assert_eq!(case["verdict"]["level"], "WARNING");
    assert_eq!(case["verdict"]["action"], "optimize");
    assert_eq!(case["decision"], "warning");
    assert_eq!(b["acceptance"]["blockers"], json!([]));
    assert!(
        b["hotspots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|h| h["code"] == "SIMULATION" && h["case"] == "receiver")
    );
    assert!(task["search"]["attempted"].as_u64().unwrap() > 0);
    assert_eq!(before, call(&mut s, "document.get", json!({})));
}

#[test]
fn explicit_pair_skew_blocks_even_with_an_estimated_overshoot() {
    let mut s = board();
    let mut p = overshoot_policy(false);
    p["simulations"][0]["params"]["max_skew_ps"] = json!(0.);
    p["simulations"][0]["targets"]["skew_ps"] = json!(0.);
    let task = create(&mut s, &p);
    let b = &task["baseline"];
    let case = &b["simulation"]["cases"][0];
    assert_eq!(case["verdict"]["qualified"], false);
    assert_eq!(case["verdict"]["overshoot_exceeded"], true);
    assert_eq!(case["verdict"]["skew_exceeded"], true);
    assert_eq!(case["verdict"]["level"], "ERROR");
    assert_eq!(case["verdict"]["action"], "block");
    assert_eq!(case["decision"], "failed");
    assert_eq!(b["acceptance"]["eligible"], false);
    assert!(!b["acceptance"]["blockers"].as_array().unwrap().is_empty());
}

#[test]
fn missing_breakout_budget_must_not_make_a_warning_acceptable() {
    for goal in ["sufficient", "optimize"] {
        let mut s = board();
        let mut p = policy(50., 100.);
        p["goal"] = json!(goal);
        p["differential_pairs"][0]
            .as_object_mut()
            .unwrap()
            .remove("max_uncoupled");
        let task = create(&mut s, &p);
        let b = &task["baseline"];
        assert_eq!(b["valid"], true);
        assert_eq!(b["fully_connected"], true);
        assert_eq!(b["simulation"]["status"], "satisfied");
        assert_eq!(b["routing_quality"]["by_code"]["PAIR_UNCOUPLED"], 2);
        assert_eq!(b["acceptance"]["satisfied"], false);
        assert_eq!(b["acceptance"]["eligible"], false);
        assert_eq!(task["stage"], "explore");
        let trial = call(&mut s, "task.trial", patch(&task, 0));
        assert_eq!(trial["candidates"][0]["comparison"]["eligible"], false);
    }
}
