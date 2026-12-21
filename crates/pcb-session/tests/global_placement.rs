#![cfg(not(target_arch = "wasm32"))]
//! A signal chain zigzags between two fixed terminals. A translation cannot
//! reduce the lengths of the three nets entirely inside this group.
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn list(v: &Value) -> &[Value] {
    v.as_array()
        .unwrap_or_else(|| panic!("expected an array, got {v}"))
}

fn objects(doc: &Value) -> &[Value] {
    list(&doc["data"]["objects"])
}

fn object<'a>(doc: &'a Value, id: &Value) -> &'a Value {
    objects(doc).iter().find(|o| o["id"] == *id).unwrap()
}

fn board() -> DesignSession {
    let mut s = DesignSession::default();
    // Restore the legacy placement fixture exactly as in the CLI recipe.
    // Its unbound footprints exercise optimization only, never publication.
    for line in include_str!("../../../docs/design-global.ndjson").lines() {
        let row: Value = serde_json::from_str(line).unwrap();
        let method = row["method"].as_str().unwrap();
        if method == "task.auto" {
            break;
        }
        call(&mut s, method, row["params"].clone());
    }
    let doc = call(&mut s, "document.get", json!({}));
    assert_eq!(doc["data"]["detached"], true);
    assert_eq!(
        objects(&doc)
            .iter()
            .filter(|o| o["type"] == "footprint")
            .count(),
        6
    );
    s
}

fn adopt(s: &mut DesignSession, task: &Value) -> Value {
    let result = call(
        s,
        "task.adopt",
        json!({
            "task_id":task["task_id"], "expected_revision":task["revision"],
            "candidate_id":task["recommended_id"], "expected_fingerprint":task["review_fingerprint"]
        }),
    );
    assert_eq!(result["committed"], true);
    assert_eq!(call(s, "board.drc", json!({}))["valid"], true);
    assert_eq!(
        call(s, "board.connectivity", json!({}))["fully_connected"],
        true
    );
    result
}

fn inner_lengths(doc: &Value) -> f64 {
    objects(doc)
        .iter()
        .filter(|o| {
            o["type"] == "track" && matches!(o["net"].as_str(), Some("PRE" | "MIX" | "POST"))
        })
        .map(|o| {
            let delta = |a: &str, b: &str| o[b].as_f64().unwrap() - o[a].as_f64().unwrap();
            delta("x", "x2").hypot(delta("y", "y2"))
        })
        .sum()
}

#[test]
fn rebuilds_internal_layout_between_fixed_terminals_and_undoes_in_one_step() {
    let mut s = board();
    let before = call(&mut s, "document.get", json!({}));
    let task = call(&mut s, "task.auto", json!({"steps":12}));
    assert_eq!(task["baseline"]["valid"], true);
    assert_eq!(task["baseline"]["fully_connected"], true);
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    assert_eq!(task["policy"]["movable"], json!(["R1", "R2", "R3", "R4"]));
    assert_eq!(call(&mut s, "document.get", json!({})), before);

    let regions = list(&task["search"]["regions"]);
    assert!(
        regions.iter().any(|r| {
            let members = list(&r["members"]);
            let anchors = list(&r["anchors"]);
            members.len() == 4
                && anchors.contains(&json!("J9"))
                && anchors.contains(&json!("U9"))
                && list(&r["nets"]).len() == 5
                && r["alternatives"].as_u64().unwrap() > 0
        }),
        "{regions:?}"
    );
    let choices = list(&task["candidates"]);
    assert!(
        choices
            .iter()
            .any(|c| c["name"].as_str().unwrap().contains("功能区")
                && list(&c["moved"]).len() >= 3
                && c["comparison"]["improved"] == true)
    );

    let result = adopt(&mut s, &task);
    let winner = &result["candidate"];
    assert_eq!(winner["moved"], task["policy"]["movable"]);
    // Lower bound along the terminal axis is 35 mm less four 1.6 mm pad pitches.
    let metrics = &winner["evaluation"]["metrics"];
    assert_eq!(metrics["track_length_nm"], 28_600_000);
    assert_eq!(metrics["bend_count"], 0);
    let after = call(&mut s, "document.get", json!({}));
    assert!(inner_lengths(&after) < inner_lengths(&before));

    for o in objects(&before) {
        if o["type"] == "pad" {
            let new = object(&after, &o["id"]);
            assert_eq!((&new["net"], &new["parent"]), (&o["net"], &o["parent"]));
        }
        if ["u9", "j9"]
            .iter()
            .any(|id| o["id"] == *id || o["parent"] == *id)
        {
            assert_eq!(object(&after, &o["id"]), o);
        }
    }
    call(&mut s, "document.undo", json!({}));
    assert_eq!(
        call(&mut s, "document.get", json!({}))["data"],
        before["data"]
    );
}

#[test]
fn a_locked_pad_and_an_out_of_scope_pin_limit_the_entire_search() {
    let mut s = board();
    // R3 has a locked child on MIX. R4 straddles POST and the excluded AUDIO_OUT.
    call(
        &mut s,
        "object.update",
        json!({"id":"p21","changes":{"locked":true}}),
    );
    let task = call(
        &mut s,
        "task.auto",
        json!({"steps":8,
        "policy":{"nets":["AUDIO_IN","PRE","MIX","POST"]}}),
    );
    let allowed = json!(["R1", "R2"]);
    assert_eq!(task["policy"]["movable"], allowed);
    let in_scope = |name: &Value| list(&allowed).contains(name);
    for r in list(&task["search"]["regions"]) {
        assert!(list(&r["members"]).iter().all(in_scope));
    }
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    for c in list(&task["candidates"]) {
        assert!(list(&c["moved"]).iter().all(in_scope));
        assert!(!list(&c["changes"]["nets"]).contains(&json!("AUDIO_OUT")));
    }
    let before = call(&mut s, "document.get", json!({}));
    adopt(&mut s, &task);
    let after = call(&mut s, "document.get", json!({}));
    for o in objects(&before) {
        if o["net"] == "AUDIO_OUT"
            || ["r3", "r4"]
                .iter()
                .any(|id| o["id"] == *id || o["parent"] == *id)
        {
            assert_eq!(object(&after, &o["id"]), o);
        }
    }
}

#[test]
fn reversed_unrouted_parts_can_rotate_and_replay_without_swapping_nets() {
    let mut s = board();
    let routed = call(&mut s, "document.get", json!({}));
    let traces: Vec<_> = objects(&routed)
        .iter()
        .filter(|o| o["type"] == "track")
        .map(|o| &o["id"])
        .collect();
    call(&mut s, "object.remove_many", json!({"ids":traces}));
    let flip: Vec<_> = (1..=4)
        .map(|n| json!({"id":format!("r{n}"),"changes":{"rotation":180}}))
        .collect();
    call(&mut s, "object.update_many", json!({"updates":flip}));

    let task = call(&mut s, "task.auto", json!({"steps":12}));
    assert_eq!(task["baseline"]["fully_connected"], false);
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    let id = json!({"task_id":task["task_id"]});
    let checkpoint = call(&mut s, "task.checkpoint", id.clone());
    call(&mut s, "task.cancel", id);
    let resumed = call(
        &mut s,
        "task.resume",
        json!({"expected_revision":task["revision"],"checkpoint":checkpoint}),
    );
    assert_eq!(resumed["candidates"], task["candidates"]);
    let review = call(&mut s, "task.review", json!({"task_id":resumed["task_id"]}));
    let result = adopt(&mut s, &review);
    let placements = list(&result["candidate"]["changes"]["placements"]);
    let after = call(&mut s, "document.get", json!({}));
    assert!(
        placements
            .iter()
            .any(|p| p["from_deg"] == 180 && p["to_deg"] == 0),
        "{placements:?}"
    );
    let offset = |pad: &Value, part: &Value| {
        ["x", "y"].map(|k| pad[k].as_i64().unwrap() - part[k].as_i64().unwrap())
    };
    for p in placements.iter().filter(|p| p["from_deg"] == 180) {
        let part = objects(&after)
            .iter()
            .find(|o| o["name"] == p["reference"])
            .unwrap();
        assert_eq!(part["rotation"], p["to_deg"]);
        let initial = object(&routed, &part["id"]);
        for pad in objects(&after)
            .iter()
            .filter(|pad| pad["parent"] == part["id"])
        {
            let orig = object(&routed, &pad["id"]);
            assert_eq!(
                (&pad["net"], &pad["parent"]),
                (&orig["net"], &orig["parent"])
            );
            let [x, y] = offset(orig, initial);
            let expected = match p["to_deg"].as_i64().unwrap() {
                0 => [x, y],
                90 => [-y, x],
                270 => [y, -x],
                other => panic!("unexpected final rotation {other}"),
            };
            assert_eq!(offset(pad, part), expected);
        }
    }
}

#[test]
fn compatible_regions_are_combined_and_rechecked_before_adoption() {
    let mut s = board();
    // Split the central link at two fixed terminals. No coordinates or
    // grouping information are supplied to the search itself.
    call(
        &mut s,
        "object.remove_many",
        json!({"ids":["t20","t21","t22"]}),
    );
    call(
        &mut s,
        "object.update",
        json!({"id":"p21","changes":{"net":"LINE_IN"}}),
    );
    for (net, sign) in [("MIX", -1), ("LINE_IN", 1)] {
        let x = sign * 2_700_000;
        let y = -sign * 1_500_000;
        call(
            &mut s,
            "object.add_many",
            json!({"objects":[
                {"type":"pad","layer":"F.Cu","net":net,"x":x,"y":y,"w":600_000,"h":600_000},
                {"type":"track","layer":"F.Cu","net":net,"x":x,"y":y,"x2":x,"y2":-sign*5_000_000,"width":200_000}
            ]}),
        );
    }
    let task = call(&mut s, "task.auto", json!({"steps":6}));
    assert_eq!(task["stage"], "ready", "{}", task["search"]);
    let regions = list(&task["search"]["regions"]);
    assert_eq!(regions.len(), 2);
    for group in [json!(["R1", "R2"]), json!(["R3", "R4"])] {
        assert!(regions.iter().any(|r| r["members"] == group));
        assert!(
            list(&task["candidates"])
                .iter()
                .any(|c| c["moved"] == group && c["comparison"]["improved"] == true)
        );
    }

    let result = adopt(&mut s, &task);
    let winner = &result["candidate"];
    assert_eq!(
        winner["moved"], task["policy"]["movable"],
        "{}",
        winner["name"]
    );
    assert_eq!(list(&winner["changes"]["nets"]).len(), 6);
    let length = |c: &Value| {
        c["evaluation"]["metrics"]["track_length_nm"]
            .as_u64()
            .unwrap()
    };
    assert!(
        list(&task["candidates"])
            .iter()
            .filter(|c| list(&c["moved"]).len() == 2 && c["comparison"]["eligible"] == true)
            .all(|c| length(c) > length(winner))
    );
}
