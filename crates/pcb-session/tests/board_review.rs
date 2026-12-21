#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

const OPTIMIZE: &str = "board.optimize_power";
const FEED: &str = "+5V";

fn call(session: &mut DesignSession, method: &str, args: Value) -> Value {
    session
        .request(method, args)
        .unwrap_or_else(|err| panic!("{method} failed: {err}"))
}
fn snapshot(session: &mut DesignSession) -> Value {
    call(session, "document.get", json!({}))
}
fn board(objects: &[Value]) -> DesignSession {
    let mut session = DesignSession::default();
    call(&mut session, "document.new", json!({"kind":"pcb"}));
    call(
        &mut session,
        "board.outline",
        json!({"w":16_000_000,"h":16_000_000,"board_thickness_nm":1_600_000}),
    );
    call(
        &mut session,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,"clearance":150_000}}),
    );
    call(&mut session, "object.add_many", json!({"objects":objects}));
    session
}
fn pad(name: &str, net: &str, x: i64, y: i64, diameter: i64) -> Value {
    json!({"id":format!("pad-{name}"),"name":name,"type":"pad","net":net,"x":x,"y":y,
        "w":diameter,"h":diameter,"shape":"rect","layer":"Top Layer"})
}
fn track(id: &str, a: [i64; 2], b: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","net":FEED,"layer":"Top Layer","width":200_000,
        "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]})
}
fn strip() -> DesignSession {
    board(&[
        pad("src", FEED, -5_000_000, 0, 700_000),
        pad("sink", FEED, 5_000_000, 0, 700_000),
        track("feed", [-5_000_000, 0], [5_000_000, 0]),
    ])
}
fn proposal(revision: &Value) -> Value {
    // A 10 mm × 0.2 mm × 35 µm strip at 0.5 A drops 12.315 mV.
    json!({"expected_revision":revision,"preview":true,"net":FEED,"source":"src",
        "loads":[{"pad":"sink","current_a":0.5}],"copper_um":35.,"max_drop_mv":6.})
}
fn feed_width(doc: &Value) -> i64 {
    doc["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "feed")
        .unwrap()["width"]
        .as_i64()
        .unwrap()
}

#[test]
fn power_plan_rechecks_without_writing_and_applies_as_one_undo() {
    let mut s = strip();
    let initial = snapshot(&mut s);
    let mut p = proposal(&initial["revision"]);
    let plan = call(&mut s, OPTIMIZE, p.clone());
    assert_eq!(plan["committed"], false);
    assert_eq!(plan["revision"], initial["revision"]);
    assert_eq!(plan["before"][0]["passed"], false);
    assert_eq!(plan["after"][0]["passed"], true);
    assert!(plan["after"][0]["max_drop_mv"].as_f64().unwrap() <= 6.);
    assert_eq!(plan["drc_valid"], true);
    assert_eq!(plan["unconnected_count"], 0);
    assert_eq!(plan["changes"].as_array().unwrap().len(), 1);
    assert_eq!(plan["changes"][0]["object_id"], "feed");
    assert_eq!(snapshot(&mut s), initial);
    p["preview"] = json!(false);
    let applied = call(&mut s, OPTIMIZE, p);
    assert_eq!(applied["committed"], true);
    assert_eq!(applied["changes"], plan["changes"]);
    let changed = snapshot(&mut s);
    assert_eq!(
        changed["revision"],
        initial["revision"].as_u64().unwrap() + 1
    );
    assert!(feed_width(&changed) > feed_width(&initial));
    assert_eq!(
        feed_width(&changed),
        plan["changes"][0]["new_nm"].as_i64().unwrap()
    );
    call(&mut s, "document.undo", json!({}));
    assert_eq!(snapshot(&mut s)["data"], initial["data"]);
}

#[test]
fn stale_proposal_and_implicit_apply_leave_intervening_edit_untouched() {
    let mut s = strip();
    let mut p = proposal(&snapshot(&mut s)["revision"]);
    let plan = call(&mut s, OPTIMIZE, p.clone());
    call(
        &mut s,
        "object.update",
        json!({"id":"feed","changes":{"width":225_000}}),
    );
    let after = snapshot(&mut s);
    assert_ne!(after["revision"], plan["revision"]);
    p["preview"] = json!(false);
    assert!(s.request(OPTIMIZE, p.clone()).is_err());
    p.as_object_mut().unwrap().remove("expected_revision");
    assert!(s.request(OPTIMIZE, p.clone()).is_err());
    p.as_object_mut().unwrap().remove("preview");
    assert!(s.request(OPTIMIZE, p).is_err());
    assert_eq!(snapshot(&mut s), after);
}

#[test]
fn locked_power_trace_cannot_be_widened_or_ripped_up() {
    let mut s = strip();
    call(
        &mut s,
        "object.update",
        json!({"id":"feed","changes":{"locked":true}}),
    );
    let before = snapshot(&mut s);
    let mut p = proposal(&before["revision"]);
    p["preview"] = json!(false);
    p["reroute"] = json!(true);
    let report = call(&mut s, OPTIMIZE, p);
    assert_eq!(report["committed"], false);
    assert_eq!(report["reroute"]["accepted"], false);
    assert!(report["blocked"]["feed"].is_string());
    assert_eq!(report["passed"], false);
    assert_eq!(snapshot(&mut s), before);
}

#[test]
fn width_ceiling_prevents_false_pass_after_partial_improvement() {
    let mut s = strip();
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,
        "scopes":[{"name":"feed ceiling","nets":[FEED],"layer":"F.Cu","max_track_width":300_000}]}}),
    );
    let initial = snapshot(&mut s);
    let mut p = proposal(&initial["revision"]);
    p["preview"] = json!(false);
    let r = call(&mut s, OPTIMIZE, p);
    assert!(r["blocked"]["feed"].is_string());
    assert_eq!(r["passed"], false);
    assert_eq!(r["after"][0]["passed"], false);
    assert_eq!(r["remaining"][0]["object_id"], "feed");
    assert_eq!(r["drc_valid"], true);
    assert_eq!(feed_width(&snapshot(&mut s)), 300_000);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(snapshot(&mut s)["data"], initial["data"]);
}

#[test]
fn reroute_replaces_the_failed_supply_and_preserves_its_pads() {
    let mut s = board(&[
        pad("src", FEED, -5_000_000, 0, 700_000),
        pad("sink", FEED, 5_000_000, 0, 700_000),
        track("a", [-5_000_000, 0], [-2_000_000, 3_000_000]),
        track("b", [-2_000_000, 3_000_000], [2_000_000, 3_000_000]),
        track("c", [2_000_000, 3_000_000], [5_000_000, 0]),
    ]);
    let initial = snapshot(&mut s);
    let mut p = proposal(&initial["revision"]);
    p["reroute"] = json!(true);
    p["reroute_width_nm"] = json!(500_000);
    let preview = call(&mut s, OPTIMIZE, p.clone());
    assert_eq!(preview["reroute"]["accepted"], true, "{preview}");
    assert_eq!(snapshot(&mut s), initial);
    p["preview"] = json!(false);
    let report = call(&mut s, OPTIMIZE, p);
    assert_eq!(report["reroute"]["accepted"], true);
    assert_eq!(report["reroute"]["removed"].as_array().unwrap().len(), 3);
    assert_eq!(report["before"][0]["passed"], false);
    assert_eq!(report["after"][0]["passed"], true);
    let modified = snapshot(&mut s);
    let objects = modified["data"]["objects"].as_array().unwrap();
    for item in initial["data"]["objects"].as_array().unwrap() {
        if item["type"] == "track" {
            assert!(!objects.iter().any(|x| x["id"] == item["id"]));
        } else {
            assert!(objects.contains(item));
        }
    }
    for item in report["reroute"]["added"].as_array().unwrap() {
        assert!(objects.contains(item));
    }
    let drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true);
    assert_eq!(drc["unconnected_count"], 0);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(snapshot(&mut s)["data"], initial["data"]);
}

#[test]
fn whole_board_does_not_pass_a_clean_but_unbudgeted_supply() {
    let mut s = strip();
    let before = snapshot(&mut s);
    let r = call(
        &mut s,
        "board.simulate",
        json!({"mode":"board","backend":"cpu"}),
    );
    assert_eq!(r["drc"]["valid"], true);
    assert_eq!(r["passed"], false);
    assert_eq!(r["complete"], false);
    assert_eq!(r["coverage"]["total"], 1);
    assert_eq!(r["coverage"]["counts"]["untested"], 1);
    assert_eq!(r["coverage"]["nets"][0]["net"], FEED);
    assert_eq!(r["ground"]["passed"], false);
    assert!(r["ground"]["message"].is_string());
    assert_eq!(snapshot(&mut s), before);
}

#[test]
fn ground_sheet_matches_one_cell_wide_strip_and_rejects_layer_teleportation() {
    // A 16 mm square board has 0.25 mm cells. Align both terminals
    // to cell centres so the strip contains exactly 32 squares in series.
    let mut strip = track("return", [-4_125_000, 125_000], [3_875_000, 125_000]);
    strip["net"] = json!("GND");
    strip["width"] = json!(250_000);
    let mut s = board(&[
        pad("minus", "GND", -4_125_000, 125_000, 250_000),
        pad("load", "GND", 3_875_000, 125_000, 250_000),
        strip,
    ]);
    let p = json!({"mode":"ground","ground_net":"GND","ground_source":"minus",
        "ground_loads":[{"pad":"load","current_a":0.5}],"copper_um":35.,"copper_temp_c":20.});
    let r = call(&mut s, "board.simulate", p.clone());
    let g = &r["ground"];
    let expected = 32. * 1.7241e-8 / 35e-6 * 0.5;
    assert_eq!(g["assumed"], false);
    assert!((g["max_drop_mv"].as_f64().unwrap() - expected * 1e3).abs() < 1e-6);
    assert!((g["copper_loss_w"].as_f64().unwrap() - expected * 0.5).abs() < 1e-9);
    call(
        &mut s,
        "object.update",
        json!({"id":"pad-load","changes":{"layer":"Bottom Layer"}}),
    );
    let before = snapshot(&mut s);
    assert!(s.request("board.simulate", p).is_err());
    assert_eq!(snapshot(&mut s), before);
}

#[test]
fn desktop_power_worker_never_overwrites_a_concurrent_edit() {
    let mut session = strip();
    let original = snapshot(&mut session);
    let mut p = proposal(&original["revision"]);
    p["preview"] = json!(false);
    let a = session
        .prepare_power_optimization(p.clone())
        .unwrap()
        .run()
        .unwrap();
    let b = session
        .prepare_power_optimization(p)
        .unwrap()
        .run()
        .unwrap();
    let r = session.apply_power_optimization(a).unwrap();
    assert!(r["committed"] == true);
    let updated = snapshot(&mut session);
    assert_eq!(updated["revision"], r["revision"]);
    assert!(session.apply_power_optimization(b).is_err());
    assert_eq!(snapshot(&mut session), updated);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(snapshot(&mut session)["data"], original["data"]);
}
