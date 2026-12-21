#![cfg(not(target_arch = "wasm32"))]
//! A pull resistor drives a line through symmetric series components. The
//! trunk remains in place whether the tap slides or a short spur is added.
#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn board() -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":24_000_000,"h":20_000_000}),
    );
    let mut objects = vec![
        json!({"type":"footprint","id":"bias","name":"R45","value":"27k","layer":"F.Cu","x":-7_200_000,"y":0,"w":1_600_000,"h":800_000}),
        json!({"type":"pad","id":"supply","parent":"bias","net":"1V8","mount":"smd","shape":"rect","layer":"F.Cu","x":-8_000_000,"y":0,"w":800_000,"h":900_000}),
        json!({"type":"pad","id":"signal","parent":"bias","net":"WAKE","mount":"smd","shape":"rect","layer":"F.Cu","x":-6_400_000,"y":0,"w":800_000,"h":900_000}),
        json!({"type":"pad","id":"fixed","net":"WAKE","mount":"smd","layer":"F.Cu","x":7_000_000,"y":5_000_000,"w":800_000,"h":800_000}),
        json!({"type":"track","id":"trunk","net":"1V8","layer":"F.Cu","width":480_000,"x":-8_000_000,"y":8_000_000,"x2":-8_000_000,"y2":-8_000_000}),
        json!({"type":"track","id":"cross","net":"WAKE","layer":"F.Cu","width":200_000,"x":-6_400_000,"y":0,"x2":2_000_000,"y2":0}),
        json!({"type":"track","id":"end","net":"WAKE","layer":"F.Cu","width":200_000,"x":2_000_000,"y":0,"x2":7_000_000,"y2":5_000_000}),
    ];
    for sign in [-1, 1] {
        objects.push(json!({"type":"pad","net":"1V8","layer":"F.Cu","x":-8_000_000,"y":sign*8_000_000,"w":700_000,"h":700_000}));
    }
    for (name, x, input, output) in [
        ("R21", -600_000, "BUSP", "OUTP"),
        ("R22", 600_000, "BUSN", "OUTN"),
    ] {
        objects.push(
            json!({"type":"footprint","id":name,"name":name,"value":"33","layer":"F.Cu",
            "x":x,"y":0,"w":800_000,"h":1_800_000,"locked":true}),
        );
        for (net, sign) in [(input, -1), (output, 1)] {
            objects.push(
                json!({"type":"pad","parent":name,"net":net,"mount":"smd","layer":"F.Cu",
                "x":x,"y":sign*900_000,"w":800_000,"h":800_000}),
            );
            objects.push(
                json!({"type":"track","net":net,"layer":"F.Cu","width":200_000,
                "x":x,"y":sign*900_000,"x2":x,"y2":sign*2_600_000}),
            );
            objects.push(json!({"type":"pad","net":net,"layer":"F.Cu",
                "x":x,"y":sign*2_600_000,"w":600_000,"h":600_000}));
        }
    }
    legacy::populate(&mut s, Value::Array(objects));
    s
}

fn policy() -> Value {
    json!({"nets":["WAKE"], "differential_pairs":[
        {"name":"input","positive":"BUSP","negative":"BUSN"},
        {"name":"output","positive":"OUTP","negative":"OUTN"}
    ]})
}

fn crossing(evaluation: &Value) -> bool {
    evaluation["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == "PAIR_COMPONENT_CROSSING" && d["net"] == "WAKE")
}

#[test]
fn supply_tap_trials_clear_series_parts_without_touching_the_trunk() {
    let mut s = board();
    let original = call(&mut s, "document.get", json!({}));
    let task = call(&mut s, "task.auto", json!({"steps":6,"policy":policy()}));
    assert!(
        crossing(&task["baseline"]),
        "{}",
        task["baseline"]["diagnostics"]
    );
    assert_eq!(task["policy"]["movable"], json!(["R45"]));
    assert_eq!(call(&mut s, "document.get", json!({})), original);
    let checkpoint = call(
        &mut s,
        "task.checkpoint",
        json!({"task_id":task["task_id"]}),
    );
    let moves: Vec<_> = task["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["moved"] == json!(["R45"]))
        .collect();
    assert!(moves.len() >= 2, "{}", task["search"]);
    for c in moves.iter().take(2) {
        let e = &c["evaluation"];
        assert!(!crossing(e), "{}", e["diagnostics"]);
        assert_eq!(e["valid"], true, "{}", e["diagnostics"]);
        assert_eq!(e["fully_connected"], true);
        assert_eq!(
            c["changes"]["placements"][0]["from_nm"],
            json!([-7_200_000, 0])
        );
    }
    for (n, candidate) in moves.iter().take(2).enumerate() {
        let patch = checkpoint["trials"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == candidate["name"])
            .unwrap();
        let removed = patch["remove_ids"].as_array().unwrap();
        assert_eq!(removed.len(), 2);
        for id in ["cross", "end"] {
            assert!(removed.contains(&json!(id)));
        }
        let branches: Vec<_> = patch["add"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["net"] == "1V8")
            .collect();
        assert_eq!(branches.len(), n);
        if let Some(line) = branches.first() {
            assert_eq!(line["type"], "track");
            assert_eq!(line["layer"], "F.Cu");
            assert_eq!(line["width"], 480_000);
            assert_eq!(line["x"], -8_000_000);
            assert_eq!(line["y"], line["y2"]);
            assert_eq!(
                line["x2"].as_i64().unwrap() + 800_000,
                patch["updates"][0]["changes"]["x"].as_i64().unwrap()
            );
        }
    }
    let first = &moves[0]["changes"]["placements"][0]["to_nm"];
    assert_eq!(*first, json!([-7_200_000, 5_000_000]));
    assert!(
        moves[1]["changes"]["placements"][0]["to_nm"][0]
            .as_i64()
            .unwrap()
            > 0
    );
}

#[test]
fn explicit_exclusion_or_locked_child_disables_tap_search() {
    for lock in [false, true] {
        let mut s = board();
        let mut p = policy();
        if lock {
            call(
                &mut s,
                "object.update",
                json!({"id":"supply","changes":{"locked":true}}),
            );
        } else {
            p["follow_power_taps"] = json!(false);
        }
        let task = call(&mut s, "task.auto", json!({"steps":3,"policy":p}));
        assert!(crossing(&task["baseline"]));
        assert_eq!(task["policy"]["movable"], json!([]));
        assert!(
            task["candidates"]
                .as_array()
                .unwrap()
                .iter()
                .all(|c| c["moved"] == json!([]))
        );
    }
}

#[test]
fn keeps_pitch_and_tap_offset_on_an_interrupted_row_of_loads() {
    let mut s = board();
    // Land centres are 0.18 mm off the rail centre, but within its copper.
    call(
        &mut s,
        "object.update",
        json!({"id":"trunk","changes":{"x":-7_820_000,"x2":-7_820_000}}),
    );
    legacy::populate(
        &mut s,
        json!([
            {"type":"footprint","id":"peer","name":"R15","value":"27k","layer":"F.Cu","x":-7_200_000,"y":2_100_000,"w":1_600_000,"h":800_000,"locked":true},
            {"type":"pad","parent":"peer","net":"1V8","mount":"smd","shape":"rect","layer":"F.Cu","x":-8_000_000,"y":2_100_000,"w":800_000,"h":900_000},
            {"type":"pad","parent":"peer","net":"ENABLE","mount":"smd","shape":"rect","layer":"F.Cu","x":-6_400_000,"y":2_100_000,"w":800_000,"h":900_000}
        ]),
    );
    let task = call(&mut s, "task.auto", json!({"steps":5,"policy":policy()}));
    let first = task["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["moved"] == json!(["R45"]))
        .unwrap_or_else(|| panic!("{}", task["search"]));
    assert_eq!(
        first["changes"]["placements"][0]["to_nm"],
        json!([-7_200_000, 4_200_000])
    );
    assert_eq!(first["changes"]["nets"], json!(["WAKE"]));
    assert_eq!(first["evaluation"]["valid"], true);
    assert_eq!(first["evaluation"]["fully_connected"], true);
    assert!(!crossing(&first["evaluation"]));
}

#[test]
fn resume_rechecks_the_channel_and_never_grants_general_power_edit_rights() {
    let mut s = board();
    let original = call(&mut s, "document.get", json!({}));
    let task = call(&mut s, "task.auto", json!({"steps":6,"policy":policy()}));
    let task_id = &task["task_id"];
    let checkpoint = call(&mut s, "task.checkpoint", json!({"task_id":task_id}));
    assert_eq!(checkpoint["policy"]["follow_power_taps"], true);
    assert_eq!(task["search"]["channel_nets"], json!(["WAKE"]));
    assert_eq!(task["baseline"]["metrics"]["channel_crossings"], 1);
    let winner = task["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == task["recommended_id"])
        .expect("a channel-free proposal");
    assert_eq!(winner["evaluation"]["metrics"]["channel_crossings"], 0);
    assert_eq!(winner["comparison"]["delta"]["channel_crossings"], -1);
    call(&mut s, "task.cancel", json!({"task_id":task_id}));
    let resume =
        |trial: &Value| json!({"checkpoint":trial,"expected_revision":original["revision"]});

    let mut no_pair = checkpoint.clone();
    no_pair["policy"]["differential_pairs"] = json!([]);
    no_pair["trials"] = json!([]);
    assert!(s.request("task.resume", resume(&no_pair)).is_err());

    let mut tampered = checkpoint.clone();
    let branch = tampered["trials"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .flat_map(|t| t["add"].as_array_mut().unwrap().iter_mut())
        .find(|o| o["net"] == "1V8")
        .unwrap();
    branch["width"] = json!(200_000);
    assert!(s.request("task.resume", resume(&tampered)).is_err());

    let mut erase = checkpoint.clone();
    erase["trials"][0]["remove_ids"] = json!(["trunk"]);
    assert!(s.request("task.resume", resume(&erase)).is_err());
    assert_eq!(call(&mut s, "document.get", json!({})), original);
    let replay = call(&mut s, "task.resume", resume(&checkpoint));
    let review = call(&mut s, "task.review", json!({"task_id":replay["task_id"]}));
    assert_eq!(review["recommended_id"], task["recommended_id"]);
}
