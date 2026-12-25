use super::*;
use crate::design::DesignSession;

fn board() -> Document {
    let mut session = DesignSession::default();
    session
        .request("document.new", json!({"kind":"pcb"}))
        .unwrap();
    session
        .request("board.outline", json!({"w":16_000_000,"h":12_000_000}))
        .unwrap();
    let doc = &mut session.docs[0];
    let objects = doc.file.data["objects"].as_array_mut().unwrap();
    objects.push(json!({"type":"footprint","id":"l","name":"IC","x":0,"y":2_000_000,"w":1_000_000,"h":1_000_000}));
    for (net, y, end) in [("P", 0, 4_000_000), ("N", 500_000, 5_000_000)] {
        for (key, x) in [("from", -4_000_000), ("to", end)] {
            objects.push(json!({"type":"pad","net":net,"id":format!("{net}-{key}"),"x":x,"y":y,"layer":"F.Cu","w":250_000,"h":250_000,"shape":"rect"}));
        }
        objects.push(json!({"id":format!("{net}-track"),"type":"track","net":net,"x":-4_000_000,"y":y,"x2":end,"y2":y,"width":200_000,"layer":"F.Cu"}));
    }
    session.docs.pop().unwrap()
}

fn case(mode: &str) -> Value {
    let mut params = match mode {
        "pi" => {
            json!({"net":"P","source":"P-from","loads":[{"pad":"P-to","current_a":0.5}],"max_drop_mv":100.})
        }
        "thermal" => json!({"heat_sources":[{"reference":"IC","watts":0.03}],"max_temp_c":200.}),
        "emc" => {
            json!({"signal_net":"P","from_pad":"P-from","to_pad":"P-to","probe_samples":9,"max_field_ut":1000.})
        }
        _ => {
            json!({"signal_net":"P","from_pad":"P-from","to_pad":"P-to","negative_net":"N","negative_from_pad":"N-from","negative_to_pad":"N-to","max_skew_ps":100.,"max_overshoot_pct":100.})
        }
    };
    params["mode"] = json!(mode);
    json!({"name":mode,"params":params})
}

#[test]
fn native_cases_have_real_measurements_and_never_write_the_document() {
    let doc = board();
    let original = doc.file.data.clone();
    assert_eq!(inspect(&doc, &[])["status"], "not_configured");
    for (mode, key) in [
        ("si", "skew_ps"),
        ("pi", "drop_mv"),
        ("emc", "field_ut"),
        ("thermal", "temp_c"),
    ] {
        let mut c = case(mode);
        let one = |v: &Value| inspect(&doc, std::slice::from_ref(v));
        let report = one(&c);
        assert_eq!(report["status"], "satisfied", "{report}");
        assert_eq!(report["cases"][0]["backend"], "cpu");
        let metric = report["cases"][0]["metrics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["key"] == key)
            .unwrap();
        assert_eq!(metric["target"], metric["limit"]);
        assert!(metric["value"].as_f64().unwrap() > 0.);
        c["targets"][key] = json!(0.);
        let reserve = one(&c);
        assert_eq!(reserve["status"], "margin", "{mode}");
        assert_eq!(reserve["decision"], "margin", "{mode}");
        c["params"][format!("max_{key}")] = json!(0.);
        let failed = one(&c);
        assert_eq!(failed["status"], "failed", "{mode}");
        assert_eq!(failed["decision"], "failed", "{mode}");
        if mode == "si" {
            assert_eq!(failed["cases"][0]["verdict"]["level"], "ERROR");
            assert_eq!(failed["cases"][0]["verdict"]["skew_exceeded"], true);
            assert_eq!(failed["cases"][0]["driver"]["qualified"], false);
        }
    }
    assert_eq!(doc.file.data, original);
}

#[test]
fn bad_paths_missing_devices_and_disconnected_supplies_are_unknown() {
    let mut doc = board();
    doc.file.data["objects"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["id"] != "P-track");
    let mut hot = case("thermal");
    hot["params"]["heat_sources"][0]["reference"] = json!("missing");
    let report = inspect(&doc, &[case("pi"), case("si"), case("emc"), hot]);
    assert_eq!(report["status"], "unknown");
    assert_eq!(report["counts"]["unknown"], 4, "{report}");
    for row in report["cases"].as_array().unwrap() {
        assert!(row["error"].is_string());
        assert_eq!(row["metrics"], json!([]));
    }
}

#[test]
fn rejects_ignored_inputs_duplicate_cases_and_loose_targets() {
    for (mode, key, value) in [
        ("pi", "max_dorp_mv", json!(10.)),
        ("thermal", "heat_sources", json!([])),
        ("emc", "negative_net", json!("P")),
        ("si", "negative_net", json!("P")),
        ("si", "negative_to_pad", json!("N-from")),
        ("si", "branch_load_pf", json!(-1.0)),
        ("si", "branch_load_pf", json!("0")),
        ("si", "branch_load_pf", json!(10_001)),
        ("pi", "loads", json!([{"pad":"P-to","current_a":0.}])),
    ] {
        let mut c = case(mode);
        c["params"][key] = value;
        assert!(validate(&[c]).is_err(), "{mode} {key}");
    }
    for (key, value) in [
        ("target", json!({})),
        ("targets", json!({"skew_ps":101.})),
        ("targets", json!({"skew_pd":10.})),
        ("targets", json!({"skew_ps":-1.})),
    ] {
        let mut c = case("si");
        c[key] = value;
        assert!(validate(&[c]).is_err());
    }
    assert!(validate(&[case("si"), case("si")]).is_err());
    let mut matrix = vec![];
    for i in 0..=MAX_EXPLICIT_CASES {
        let mut row = case("pi");
        row["name"] = json!(format!("load {i}"));
        matrix.push(row);
    }
    assert!(validate(&matrix[..MAX_EXPLICIT_CASES]).is_ok());
    assert!(validate(&matrix).is_err());
}

#[test]
fn single_ended_paths_keep_branch_evidence_and_each_limit_is_enforced() {
    let mut doc = board();
    doc.file.data["objects"].as_array_mut().unwrap().extend([
        json!({"type":"track","id":"fork","net":"P","layer":"F.Cu","x":0,"y":0,"x2":0,"y2":-3_000_000,"width":200_000}),
        json!({"type":"pad","id":"third","net":"P","layer":"F.Cu","shape":"rect","w":250_000,"h":250_000,"x":0,"y":-3_000_000}),
    ]);
    doc.file.data["objects"].as_array_mut().unwrap().push(json!({
      "type":"zone","id":"return-plane","layer":"B.Cu","net":"GND","filled":true,
      "filled_polygons":[[[-5_000_000,-4_000_000],[5_000_000,-4_000_000],[5_000_000,4_000_000],[-5_000_000,4_000_000]]]
    }));
    let test = |end: &str, limit: f64| {
        json!({"name":end,"params":{"mode":"si","signal_net":"P",
        "from_pad":"P-from","to_pad":end,"branch_load_pf":0,"load_ohm":45,"load_pf":3,
        "driver_model":{"kind":"thevenin","device":"Synthetic test buffer","from_pad":"P-from",
        "source_kind":"measurement","source_ref":"Fixture 1","conditions":"3.3 V test","rise_ns":0.1,
        "points":[{"current_ma":0,"voltage_v":3.3},{"current_ma":80,"voltage_v":2.5}]},
        "max_overshoot_pct":limit}})
    };
    let r = inspect(&doc, &[test("P-to", 100.), test("third", 0.)]);
    assert_eq!(r["status"], "failed", "{r}");
    assert_eq!(r["counts"]["satisfied"], 1);
    let row = &r["cases"][0];
    assert_eq!(row["model"], "microstrip_abcd_tree");
    assert_eq!(row["branch_load_pf"], 0);
    let p = &row["paths"]["positive"];
    assert_eq!(p["from_pad"], "P-from");
    assert_eq!(p["to_pad"], "P-to");
    assert_eq!(p["branch_length_mm"], 3.0);
    assert_eq!(p["branch_sections"], 1);

    // Same physical T in all three evaluations. Only the evidence changes.
    let status = |simulations| {
        use super::super::{Policy, acceptance, derive_tasks};
        let policy = Policy {
            simulations,
            aesthetic_target: 0,
            ..Policy::default()
        };
        let (scope, _) = derive_tasks("fanout", &policy, &doc.file.data).unwrap();
        let mut report = super::super::evaluate::evaluate(&doc, &policy, None).unwrap();
        assert_eq!(
            report["routing_quality"]["passed"], true,
            "{}",
            report["diagnostics"]
        );
        acceptance::assess(
            &doc,
            &policy,
            &policy.simulations,
            &scope,
            &mut report,
            &Value::Null,
        );
        report["acceptance"]["status"].clone()
    };
    assert_eq!(status(vec![test("P-to", 100.)]), "unverified");
    assert_eq!(
        status(vec![test("P-to", 100.), test("third", 0.)]),
        "warning"
    );
    assert_eq!(
        status(vec![test("P-to", 100.), test("third", 100.)]),
        "satisfied"
    );
}

#[test]
fn inferred_monitors_distinguish_mirrored_contacts_taps_and_series_boundaries() {
    let pairs = [
        json!({"positive":"X","negative":"Y"}),
        json!({"positive":"P","negative":"N","reference_net":"REF"}),
    ];
    let mut pads = vec![];
    for (id, parent, net, x, y) in [
        ("p", "source", "X", 0, 0),
        ("n", "source", "Y", 1, 0),
        ("l0", "left", "X", 0, 10),
        ("r0", "right", "Y", 1, 10),
        ("l1", "left", "P", 0, 12),
        ("r1", "right", "N", 1, 12),
        ("a", "tap", "P", 0, 18),
        ("b", "tap", "N", 1, 18),
        ("c", "tap", "P", 0, 19),
        ("d", "tap", "N", 1, 19),
        ("n2", "plug", "N", -1, 28),
        ("p1", "plug", "P", 0, 28),
        ("n1", "plug", "N", 1, 28),
        ("p2", "plug", "P", 2, 28),
    ] {
        pads.push(json!({"type":"pad","parent":parent,"net":net,"id":id,"x":x,"y":y}));
    }
    let mut data = json!({"objects":pads});
    let cases = infer(&data, &pairs);
    assert_eq!(cases.len(), 3, "{cases:?}");
    validate(&cases).unwrap();
    assert_eq!(cases[0]["params"]["from_pad"], "p");
    assert_eq!(cases[0]["params"]["to_pad"], "l0");
    for (i, (p, n)) in [("p1", "n1"), ("p2", "n2")].iter().enumerate() {
        let params = &cases[i + 1]["params"];
        assert_eq!(params["from_pad"], "l1");
        assert_eq!(params["negative_from_pad"], "r1");
        assert_eq!(params["to_pad"], *p);
        assert_eq!(params["negative_to_pad"], *n);
        assert_eq!(params["branch_load_pf"], 0.0);
        assert_eq!(params["ground_net"], "REF");
    }
    data["objects"].as_array_mut().unwrap().reverse();
    assert_eq!(infer(&data, &pairs), cases);
    let mut same = data.clone();
    for pad in &mut same["objects"].as_array_mut().unwrap()[..4] {
        pad["name"] = pad["net"].clone();
    }
    let distinct = infer(&same, &pairs);
    assert_eq!(distinct.len(), 3);
    validate(&distinct).unwrap();
    same["objects"][0]["id"] = json!("p1");
    assert_eq!(infer(&same, &pairs).len(), 1);
    data["objects"][0]["y"] = json!(27);
    assert_eq!(infer(&data, &pairs).len(), 1);
}

#[test]
fn two_terminal_routes_can_use_ownerless_pads_without_guessing_ties() {
    let mut doc = board();
    let pairs = [json!({"positive":"P","negative":"N"})];
    let monitors = infer(&doc.file.data, &pairs);
    assert_eq!(monitors.len(), 1);
    let results = inspect(&doc, &monitors);
    assert_eq!(results["status"], "satisfied", "{results}");
    doc.file.data["objects"].as_array_mut().unwrap().reverse();
    assert_eq!(infer(&doc.file.data, &pairs), monitors);
    let pads = doc.file.data["objects"].as_array_mut().unwrap();
    for pad in pads
        .iter_mut()
        .filter(|o| o["net"] == "N" && o["type"] == "pad")
    {
        pad["x"] = json!(0);
    }
    assert!(infer(&doc.file.data, &pairs).is_empty());
}

#[test]
fn project_presets_cannot_replace_a_single_ended_scenario() {
    let mut doc = board();
    let mut single = case("si");
    let fields = single["params"].as_object_mut().unwrap();
    for key in [
        "negative_net",
        "negative_from_pad",
        "negative_to_pad",
        "max_skew_ps",
    ] {
        fields.remove(key);
    }
    let cases = [single, case("pi")];
    let clean = inspect(&doc, &cases);
    assert_eq!(clean["status"], "satisfied");
    assert_eq!(clean["cases"][0]["metrics"].as_array().unwrap().len(), 1);
    doc.file.data["parameters"]["simulation"] = json!({
      "negative_net":"N","negative_from_pad":"N-from","negative_to_pad":"N-to","max_skew_ps":0.,
      "max_drop_mv":0.,"loads":[{"pad":"missing","current_a":2.}],"rise_ns":0.001
    });
    assert_eq!(inspect(&doc, &cases), clean);
}

#[test]
fn uncertainty_cannot_override_skew_or_an_explicit_reserve() {
    let mut result = json!({"verdict":{"level":"WARNING","action":"review","qualified":false,"skew_exceeded":false}});
    let mut metric = json!({"target":10.0,"limit":10.0,"status":"failed"});
    assert_eq!(
        decide("si", &result, &[metric.clone()], "failed").unwrap(),
        "warning"
    );
    metric["target"] = json!(8.);
    assert_eq!(
        decide("si", &result, &[metric.clone()], "failed").unwrap(),
        "failed"
    );
    metric["status"] = json!("margin");
    assert_eq!(
        decide("si", &result, &[metric.clone()], "margin").unwrap(),
        "margin"
    );
    result["verdict"]["skew_exceeded"] = json!(true);
    assert!(decide("si", &result, &[metric], "failed").is_err());
}

/// Two interchangeable contact banks on one device. The branch lengths
/// differ, so checking one bank cannot stand in for checking the other.
fn paired_branches() -> (Document, Vec<Value>) {
    let mut doc = board();
    let data = &mut doc.file.data;
    data["rules"]["differential_pairs"] = json!([{
        "name":"link","positive":"P","negative":"N","max_skew":250_000
    }]);
    let objects = data["objects"].as_array_mut().unwrap();
    objects.push(
        json!({"type":"footprint","id":"bank","category":"Connector","name":"X",
        "x":4_500_000,"y":0,"w":1_500_000,"h":6_000_000}),
    );
    for (net, pin, x, y, end) in [
        ("P", 1, 4_000_000, 0, -2_000_000),
        ("N", 2, 5_000_000, 500_000, 3_000_000),
    ] {
        let find = |key| format!("{net}-{key}");
        let from = objects
            .iter_mut()
            .find(|p| p["id"] == find("from"))
            .unwrap();
        from["parent"] = json!("l");
        let to = objects.iter_mut().find(|p| p["id"] == find("to")).unwrap();
        to["parent"] = json!("bank");
        to["number"] = json!(format!("K{pin}"));
        let mut extra = to.clone();
        extra["number"] = json!(format!("L{pin}"));
        extra["id"] = json!(find("tip"));
        extra["y"] = json!(end);
        objects.push(extra);
        objects.push(
            json!({"type":"track","id":find("fork"),"net":net,"layer":"F.Cu",
            "x":x,"y":y,"x2":x,"y2":end,"width":200_000}),
        );
    }
    let mut one = case("si");
    one["params"]["branch_load_pf"] = json!(0.);
    let mut two = one.clone();
    two["name"] = json!("second");
    two["params"]["to_pad"] = json!("P-tip");
    two["params"]["negative_to_pad"] = json!("N-tip");
    (doc, vec![one, two])
}

fn topology(report: &Value) -> &Value {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["code"] == "PAIR_TOPOLOGY")
        .unwrap()
}

fn evaluate_trees(doc: &Document, simulations: Vec<Value>) -> Value {
    use super::super::{Policy, acceptance, derive_tasks, evaluate};
    let policy = Policy {
        simulations,
        aesthetic_target: 0,
        ..Policy::default()
    };
    let (scope, _) = derive_tasks("link", &policy, &doc.file.data).unwrap();
    let mut report = evaluate::evaluate(doc, &policy, None).unwrap();
    assert_eq!(
        topology(&report)["severity"],
        "info",
        "{}",
        report["diagnostics"]
    );
    assert_eq!(topology(&report)["si_status"], "required");
    assert!(
        topology(&report)["locations_nm"]
            .as_array()
            .is_some_and(|r| !r.is_empty())
    );
    acceptance::assess(
        doc,
        &policy,
        &policy.simulations,
        &scope,
        &mut report,
        &Value::Null,
    );
    report
}

#[test]
fn paired_trees_require_explicit_measurements_at_every_contact() {
    let (doc, cases) = paired_branches();
    let evaluate_cases = |inputs| evaluate_trees(&doc, inputs);
    let mut no_branch = cases.clone();
    no_branch[1]["params"]
        .as_object_mut()
        .unwrap()
        .remove("branch_load_pf");

    for partial in [
        vec![],
        no_branch,
        cases[..1].to_vec(),
        vec![cases[0].clone(), case("thermal")],
    ] {
        let report = evaluate_cases(partial);
        assert_eq!(report["acceptance"]["eligible"], false);
        assert_eq!(report["acceptance"]["requires_layout_review"], true);
        assert_eq!(report["acceptance"]["geometric_pairs"], json!(["link"]));
        assert_eq!(topology(&report)["si_status"], "required");
    }
    let reviewed = evaluate_cases(cases.clone());
    assert_eq!(
        reviewed["acceptance"]["status"], "warning",
        "{} {}",
        reviewed["acceptance"], reviewed["diagnostics"]
    );
    assert_eq!(reviewed["acceptance"]["requires_layout_review"], false);
    assert_eq!(reviewed["acceptance"]["requires_review"], true);
    assert_eq!(topology(&reviewed)["si_status"], "warning");
    assert_eq!(topology(&reviewed)["si_cases"], json!(["si", "second"]));
    assert_eq!(
        reviewed["simulation"]["cases"][1]["driver"]["qualified"],
        false
    );
    let mut broken_inputs = cases.clone();
    let mut ambiguous = cases[1].clone();
    ambiguous["name"] = json!("extra");
    ambiguous["params"]["to_pad"] = json!("missing");
    broken_inputs.push(ambiguous);
    let unknown = evaluate_cases(broken_inputs);
    assert_eq!(topology(&unknown)["si_status"], "unknown");
    assert_eq!(unknown["acceptance"]["eligible"], false);
    let mut bad_case = cases[1].clone();
    bad_case["name"] = json!("tight");
    bad_case["params"]["max_skew_ps"] = json!(0.);
    for mut inputs in [cases[..1].to_vec(), cases] {
        inputs.push(bad_case.clone());
        let failed = evaluate_cases(inputs);
        assert_eq!(topology(&failed)["si_status"], "failed");
        assert_eq!(failed["acceptance"]["status"], "failed");
        assert_eq!(failed["acceptance"]["eligible"], false);
    }
}

#[test]
fn no_deferral_for_an_island_a_loop_or_ambiguous_contacts() {
    use crate::design::engineering;
    let (doc, _) = paired_branches();
    for edit in ["island", "loop", "unpaired"] {
        let mut copy = doc.preview_copy();
        let objects = copy.file.data["objects"].as_array_mut().unwrap();
        match edit {
            "island" => objects.retain(|p| p["id"] != "P-fork"),
            "loop" => objects.push(json!({"type":"track","id":"loop","net":"P","layer":"F.Cu",
                "x":0,"y":0,"x2":4_000_000,"y2":-2_000_000,"width":200_000})),
            _ => objects.iter_mut().find(|o| o["id"] == "P-tip").unwrap()["number"] = json!("K8"),
        }
        let report = engineering::drc(&copy).unwrap();
        assert_eq!(topology(&report)["severity"], "warning", "{edit}");
        assert!(topology(&report).get("si_scope").is_none());
    }
}

#[test]
fn qualified_branches_can_satisfy_the_pair_without_a_geometry_waiver() {
    let (mut doc, mut cases) = paired_branches();
    doc.file.data["objects"].as_array_mut().unwrap().push(json!({
      "type":"zone","id":"g","layer":"B.Cu","net":"GND","filled":true,
      "points":[[-6_000_000,-4_000_000],[6_000_000,-4_000_000],[6_000_000,4_000_000],[-6_000_000,4_000_000]],
      "filled_polygons":[[[-6_000_000,-4_000_000],[6_000_000,-4_000_000],[6_000_000,4_000_000],[-6_000_000,4_000_000]]]
    }));
    for c in &mut cases {
        c["params"]["load_ohm"] = json!(45.);
        c["params"]["load_pf"] = json!(3.);
        c["params"]["driver_model"] = json!({"kind":"thevenin","device":"Synthetic test buffer","from_pad":"P-from","negative_from_pad":"N-from",
            "source_kind":"measurement","source_ref":"Fixture 2","conditions":"3.3 V test","rise_ns":0.8,
            "points":[{"current_ma":0,"voltage_v":3.3},{"current_ma":60,"voltage_v":0.6}]});
    }
    let report = evaluate_trees(&doc, cases);
    assert_eq!(
        topology(&report)["si_status"],
        "satisfied",
        "{}",
        report["simulation"]
    );
    assert_eq!(
        report["acceptance"]["status"], "satisfied",
        "{} {}",
        report["acceptance"], report["diagnostics"]
    );
}

#[test]
fn estimated_envelope_solves_all_corners_and_cannot_clear_real_failures() {
    let doc = board();
    let bounds: Envelope =
        serde_json::from_value(json!({"source_tolerance_pct":10,"load_tolerance_pct":20})).unwrap();
    let mut c = case("si");
    assert!(bounds.validate(&[c.clone()]).is_err());
    for (k, v) in [
        ("source_ohm", 45.),
        ("load_pf", 5.),
        ("load_ohm", 50.),
        ("step_v", 3.3),
        ("rise_ns", 1.),
    ] {
        c["params"][k] = json!(v);
    }
    bounds.validate(&[c.clone()]).unwrap();
    let r = with_envelope(&doc, &[c.clone()], Some(&bounds));
    let first = &r["cases"][0];
    assert_eq!(first["verdict"]["qualified"], false);
    assert_eq!(first["envelope"]["production_qualified"], false);
    assert_eq!(first["decision"], "satisfied", "{first}");
    let corners = first["envelope"]["corners"].as_array().unwrap();
    assert_eq!(corners.len(), 4);
    assert_eq!(corners[0]["source_ohm"], 40.5);
    assert_eq!(corners[0]["load_pf"], 4.);
    assert_eq!(corners[3]["load_pf"], 6.);
    assert_eq!(inspect(&doc, &[c.clone()])["decision"], "warning");
    c["params"]["require_overshoot"] = json!(true);
    assert_ne!(
        with_envelope(&doc, &[c.clone()], Some(&bounds))["decision"],
        "satisfied"
    );
    c["params"]["require_overshoot"] = json!(false);
    c["params"]["max_skew_ps"] = json!(0.01);
    assert_ne!(
        with_envelope(&doc, &[c], Some(&bounds))["decision"],
        "satisfied"
    );
}
