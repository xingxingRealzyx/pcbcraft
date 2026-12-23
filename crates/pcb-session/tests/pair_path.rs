#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

const METHOD: &str = "board.pair_path";

fn run(session: &mut DesignSession, method: &str, params: Value) -> Value {
    session
        .request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn pad(net: &str, name: &str, x: i64, y: i64) -> Value {
    json!({"id":format!("pin-{name}"),"type":"pad","net":net,"name":name,
        "x":x,"y":y,"w":300_000,"h":300_000,"shape":"rect","layer":"F.Cu"})
}

fn track(net: &str, id: &str, from: [i64; 2], to: [i64; 2]) -> Value {
    json!({"id":id,"type":"track","layer":"F.Cu","net":net,"width":150_000,
        "x":from[0],"y":from[1],"x2":to[0],"y2":to[1]})
}

fn pair() -> Vec<Value> {
    vec![
        pad("P", "U1-P", -4_000_000, 0),
        pad("P", "J1-P", 4_000_000, 0),
        track("P", "p", [-4_000_000, 0], [4_000_000, 0]),
        pad("N", "U1-N", -4_000_000, 500_000),
        pad("N", "J1-N", 4_000_000, 500_000),
        track("N", "n", [-4_000_000, 500_000], [4_000_000, 500_000]),
    ]
}

fn board(objects: &[Value]) -> DesignSession {
    let mut session = DesignSession::default();
    run(
        &mut session,
        "document.new",
        json!({"kind":"pcb","layers":[
        {"name":"F.Cu","z_nm":0},{"name":"In1.Cu","z_nm":120_000,"role":"ground"},
        {"name":"In2.Cu","z_nm":530_000,"er":3.8},{"name":"B.Cu","z_nm":1_600_000}]}),
    );
    run(
        &mut session,
        "board.outline",
        json!({"w":30_000_000,"h":20_000_000}),
    );
    run(&mut session, "object.add_many", json!({"objects":objects}));
    session
}

fn rules(session: &mut DesignSession, limit: i64) {
    run(
        session,
        "document.rules",
        json!({"rules":{"differential_pairs":[{
            "name":"USB","positive":"P","negative":"N","max_skew":limit,"reference_net":"RET"
        }]}}),
    );
}

fn params() -> Value {
    json!({"signal_net":"P","from_pad":"U1-P","to_pad":"pin-J1-P",
        "negative_net":"N","negative_from_pad":"pin-U1-N","negative_to_pad":"J1-N"})
}

fn matches_si(session: &mut DesignSession, mut params: Value, result: &Value) {
    params["mode"] = json!("si");
    params["branch_load_pf"] = json!(0.);
    params["ground_net"] = result["reference_net"].clone();
    let sim = run(session, "board.simulate", params);
    let si = &sim["si"];
    assert_eq!(result["skew_ps"], si["skew_ps"]);
    assert_eq!(result["stackup"], si["stackup"]);
    for side in ["positive", "negative"] {
        for key in ["via_count", "delay_ps"] {
            assert_eq!(result[side][key], si[side][key]);
        }
        for (nm, mm) in [
            ("length_nm", "length_mm"),
            ("branch_nm", "branch_length_mm"),
        ] {
            let expected = (si[side][mm].as_f64().unwrap() * 1e6).round() as i64;
            assert_eq!(result[side][nm], expected);
        }
    }
}

#[test]
fn tee_review_is_revision_bound_and_leaves_topology_warning_and_copper_intact() {
    let mut objects = pair();
    objects.extend([
        pad("P", "TEST", 0, -2_000_000),
        track("P", "tap", [0, 0], [0, -2_000_000]),
    ]);
    let mut session = board(&objects);
    rules(&mut session, 100_000);
    let before = run(&mut session, "document.get", json!({}));
    let drc = run(&mut session, "board.drc", json!({}));
    assert!(
        drc["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "PAIR_TOPOLOGY")
    );
    let report = run(&mut session, METHOD, params());
    assert_eq!(report["scope"], "endpoint_path");
    assert_eq!(report["screening_only"], true);
    assert_eq!(report["revision"], before["revision"]);
    assert_eq!(report["document_id"], before["id"]);
    assert_eq!(report["reference_net"], "RET");
    assert_eq!(report["rule_name"], "USB");
    assert_eq!(report["max_skew_nm"], 100_000);
    assert_eq!(report["length_delta_nm"], 0);
    assert_eq!(report["within_limit"], true);
    assert_eq!(report["positive"]["length_nm"], 8_000_000);
    assert_eq!(report["positive"]["branch_count"], 1);
    assert_eq!(report["positive"]["branch_nm"], 2_000_000);
    assert_eq!(
        report["positive"]["object_ids"],
        json!(["pin-U1-P", "p", "pin-J1-P"])
    );
    assert_eq!(report["negative"]["branch_count"], 0);
    assert_eq!(report["negative"]["branch_nm"], 0);
    matches_si(&mut session, params(), &report);
    let mut branch = params();
    branch["to_pad"] = json!("TEST");
    let alternate = run(&mut session, METHOD, branch);
    assert_eq!(alternate["positive"]["length_nm"], 6_000_000);
    assert_eq!(alternate["positive"]["branch_nm"], 4_000_000);
    assert_eq!(
        alternate["positive"]["object_ids"],
        json!(["pin-U1-P", "p", "tap", "pin-TEST"])
    );
    assert_eq!(alternate["length_delta_nm"], 2_000_000);
    assert_eq!(alternate["within_limit"], false);
    assert_eq!(run(&mut session, "document.get", json!({})), before);
    assert_eq!(
        run(&mut session, "board.drc", json!({}))["diagnostics"],
        drc["diagnostics"]
    );
    let mut revision = params();
    revision["expected_revision"] = report["revision"].clone();
    let prepared = session
        .prepare_inspection(METHOD, revision.clone())
        .unwrap();
    rules(&mut session, 200_000);
    assert_eq!(prepared.run().unwrap(), report);
    assert!(
        session
            .prepare_inspection(METHOD, revision.clone())
            .is_err()
    );
    assert!(session.request(METHOD, revision).is_err());
}

#[test]
fn tapped_through_via_and_blind_via_use_only_traversed_depth() {
    for (end, stub) in [("B.Cu", 1_070_000), ("In2.Cu", 0)] {
        let mut objects = pair();
        objects[1]["layer"] = json!("In2.Cu");
        objects[2]["x2"] = json!(0);
        let mut inner = track("P", "inner", [0, 0], [4_000_000, 0]);
        inner["layer"] = json!("In2.Cu");
        objects.extend([
            inner,
            json!({"id":"via","type":"via","net":"P","x":0,"y":0,
            "layers":["F.Cu",end],"diameter":450_000,"drill":200_000}),
        ]);
        let mut session = board(&objects);
        let report = run(&mut session, METHOD, params());
        let side = &report["positive"];
        assert_eq!(side["from_name"], "U1-P");
        assert_eq!(side["from_pad"], "pin-U1-P");
        assert_eq!(side["to_name"], "J1-P");
        assert_eq!(side["to_pad"], "pin-J1-P");
        assert_eq!(side["planar_nm"], 8_000_000);
        assert_eq!(side["via_nm"], 530_000);
        assert_eq!(side["length_nm"], 8_530_000);
        assert_eq!(side["via_count"], 1);
        assert_eq!(side["branch_nm"], stub);
        assert_eq!(side["branch_count"], i64::from(stub > 0));
        assert_eq!(
            side["object_ids"],
            json!(["pin-U1-P", "p", "via", "inner", "pin-J1-P"])
        );
        assert_eq!(report["length_delta_nm"], 530_000);
        assert_eq!(report.get("within_limit"), Some(&Value::Null));
        assert_eq!(report.get("max_skew_nm"), Some(&Value::Null));
        matches_si(&mut session, params(), &report);
        rules(&mut session, 530_000);
        let reversed = run(
            &mut session,
            METHOD,
            json!({"signal_net":"N","from_pad":"J1-N","to_pad":"U1-N",
            "negative_net":"P","negative_from_pad":"J1-P","negative_to_pad":"U1-P"}),
        );
        assert_eq!(reversed["negative"]["length_nm"], side["length_nm"]);
        assert_eq!(
            reversed["negative"]["object_ids"],
            json!(["pin-J1-P", "inner", "via", "p", "pin-U1-P"])
        );
        assert_eq!(reversed["within_limit"], true);
    }
}

#[test]
fn rejects_loops_disconnected_copper_and_pair_shorts() {
    for (extra, reason) in [
        (
            vec![
                track("P", "a", [-4_000_000, 0], [0, -2_000_000]),
                track("P", "b", [0, -2_000_000], [4_000_000, 0]),
            ],
            "闭环",
        ),
        (vec![pad("P", "open", 0, -2_000_000)], "不连通"),
        (vec![track("P", "short", [0, 0], [0, 1_000_000])], "短路"),
    ] {
        let mut objects = pair();
        objects.extend(extra);
        let error = board(&objects).request(METHOD, params()).unwrap_err();
        assert!(error.contains(reason), "{error}");
    }
    let mut objects = pair();
    objects.remove(2);
    assert!(
        board(&objects)
            .request(METHOD, params())
            .unwrap_err()
            .contains("没有连续铜路径")
    );
}

#[test]
fn rejects_missing_ambiguous_repeated_and_incompatible_endpoints() {
    let mut objects = pair();
    let mut alias = pad("P", "alias", 0, 0);
    alias["name"] = json!("U1-P");
    objects.push(alias);
    let mut session = board(&objects);
    assert!(
        session
            .request(METHOD, params())
            .unwrap_err()
            .contains("唯一焊盘")
    );
    let mut explicit = params();
    explicit["from_pad"] = json!("pin-U1-P");
    run(&mut session, METHOD, explicit.clone());
    for (key, value) in [
        ("to_pad", "pin-U1-P"),
        ("negative_to_pad", "J1-P"),
        ("signal_net", ""),
        ("negative_from_pad", "ghost"),
    ] {
        let mut bad = explicit.clone();
        bad[key] = json!(value);
        assert!(session.request(METHOD, bad).is_err());
    }
    let same_net = json!({"signal_net":"N","from_pad":"U1-N","to_pad":"J1-N",
        "negative_net":"N","negative_from_pad":"J1-N","negative_to_pad":"U1-N"});
    assert!(
        session
            .request(METHOD, same_net)
            .unwrap_err()
            .contains("不同网络")
    );
    run(&mut session, "document.new", json!({"kind":"sch"}));
    assert!(
        session
            .request(METHOD, explicit)
            .unwrap_err()
            .contains("原生 PCB")
    );
}

#[test]
fn counts_direct_branches_not_subdivisions_or_remote_forks() {
    let mut objects = pair();
    objects.extend([
        track("P", "tap", [0, 0], [0, -2_000_000]),
        track("P", "fork", [0, -1_000_000], [1_000_000, -1_000_000]),
        track("P", "second", [0, 0], [-1_000_000, -1_000_000]),
        track("P", "repeat", [-3_000_000, 0], [2_000_000, 0]),
    ]);
    let mut session = board(&objects);
    let report = run(&mut session, METHOD, params());
    assert_eq!(report["positive"]["length_nm"], 8_000_000);
    assert_eq!(report["positive"]["branch_count"], 2);
    assert_eq!(report["positive"]["branch_nm"], 4_414_214);
    matches_si(&mut session, params(), &report);
}

#[test]
fn a_reference_plane_does_not_authorize_modeling_a_signal_pour() {
    let mut session = board(&pair());
    run(
        &mut session,
        "board.pour",
        json!({"net":"GND","layer":"In1.Cu"}),
    );
    run(
        &mut session,
        "document.rules",
        json!({"rules":{"differential_pairs":[{
            "name":"USB","positive":"P","negative":"N"
        }]}}),
    );
    let mut query = params();
    query["max_skew_nm"] = json!(1);
    let report = run(&mut session, METHOD, query);
    assert_eq!(report["rule_name"], "USB");
    assert_eq!(report["reference_net"], "GND");
    assert_eq!(report["stackup"]["reference_assumed"], false);
    assert_eq!(report.get("within_limit"), Some(&Value::Null));
    assert_eq!(report.get("max_skew_nm"), Some(&Value::Null));
    run(
        &mut session,
        "board.pour",
        json!({"net":"P","layer":"F.Cu"}),
    );
    assert!(
        session
            .request(METHOD, params())
            .unwrap_err()
            .contains("包含覆铜")
    );
}
