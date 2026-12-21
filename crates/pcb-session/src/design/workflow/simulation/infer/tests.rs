use super::*;

fn pairs() -> [Value; 2] {
    [
        json!({"positive":"X","negative":"Y"}),
        json!({"positive":"P","negative":"N"}),
    ]
}

// Series boundary, omitted shunt and inline clamp. The repeated contacts are
// almost vertical with rounding in both axes. No interface-specific names.
fn board() -> Value {
    let mut pads = vec![
        json!({"type":"footprint","id":"omit","dnp":true}),
        json!({"type":"footprint","id":"clamp","model_key":"t"}),
    ];
    for (id, owner, net, x, y) in [
        ("dp", "series1", "X", 0, 0),
        ("dn", "series2", "Y", 0, 500_000),
        ("sp", "series1", "P", 500_000, 0),
        ("sn", "series2", "N", 500_000, 500_000),
        ("omitted", "omit", "N", 700_000, 0),
        ("x1", "clamp", "P", 900_000, 0),
        ("y1", "clamp", "N", 900_000, 500_000),
        ("y2", "clamp", "N", 1_100_000, 500_000),
        ("x2", "clamp", "P", 1_100_000, 0),
        ("po", "end", "P", 2_600_000, 0),
        ("ni", "end", "N", 2_600_254, 500_254),
        ("pi", "end", "P", 2_600_000, 1_000_000),
        ("no", "end", "N", 2_600_254, 1_500_000),
    ] {
        pads.push(json!({"type":"pad","parent":owner,"net":net,"id":id,
            "name":format!("contact-{id}"),"x":x,"y":y}));
    }
    json!({"objects":pads,"models":{"t":{"manifest":{"part":{"origin":{"category":"ESD diodes"}}}}}})
}

fn task(data: &Value, cases: &[Value]) -> Value {
    let tasks = branch_tasks(data, &pairs(), cases);
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0]["id"], "si:branches:P:N");
    tasks.into_iter().next().unwrap()
}

fn reverse(case: &mut Value) {
    let p = &mut case["params"];
    for (a, b) in [
        ("from_pad", "to_pad"),
        ("negative_from_pad", "negative_to_pad"),
    ] {
        let temp = p[a].take();
        p[a] = p[b].take();
        p[b] = temp;
    }
}

#[test]
fn names_or_ids_cover_every_contact_in_one_direction() {
    let mut data = board();
    let mut cases = differential(&data, &pairs());
    assert_eq!(cases.len(), 2);
    assert_eq!(cases[0]["params"]["to_pad"], "pi");
    assert_eq!(cases[0]["params"]["negative_to_pad"], "ni");
    assert_eq!(task(&data, &cases[..1])["status"], "MISSING");
    for key in ["from_pad", "to_pad", "negative_from_pad", "negative_to_pad"] {
        cases[1]["params"][key] = json!(format!(
            "contact-{}",
            cases[1]["params"][key].as_str().unwrap()
        ));
    }
    let covered = task(&data, &cases);
    assert_eq!(covered["common_terminal"]["positive_id"], "sp");
    assert_eq!(covered["status"], "COVERED");
    data["objects"].as_array_mut().unwrap().reverse();
    assert_eq!(task(&data, &cases), covered);
    reverse(&mut cases[1]);
    assert_eq!(task(&data, &cases)["status"], "MISSING");
    reverse(&mut cases[0]);
    assert_eq!(task(&data, &cases)["status"], "COVERED");
}

#[test]
fn invalid_or_unpaired_cases_do_not_cover_a_branch() {
    let data = board();
    let cases = differential(&data, &pairs());
    for (key, v) in [
        ("mode", json!("emc")),
        ("signal_net", json!("X")),
        ("from_pad", json!("x1")),
        ("negative_from_pad", json!("omitted")),
        ("negative_to_pad", json!("no")),
        ("branch_load_pf", json!(-0.01)),
        ("branch_load_pf", json!(10001)),
        ("max_skew_ps", json!(-1)),
    ] {
        let mut changed = cases.clone();
        changed[0]["params"][key] = v;
        assert_eq!(task(&data, &changed)["status"], "MISSING", "{key}");
    }
    for key in ["max_skew_ps", "branch_load_pf", "max_overshoot_pct"] {
        let mut changed = cases.clone();
        changed[0]["params"].as_object_mut().unwrap().remove(key);
        assert_eq!(task(&data, &changed)["status"], "MISSING", "{key}");
    }
    let mut duplicate = cases.clone();
    duplicate[1]["params"] = cases[0]["params"].clone();
    assert_eq!(task(&data, &duplicate)["status"], "MISSING");
    duplicate[1]["params"]["to_pad"] = json!("po");
    duplicate[1]["params"]["negative_to_pad"] = json!("no");
    duplicate[0]["name"] = duplicate[1]["name"].clone();
    assert_eq!(task(&data, &duplicate)["status"], "MISSING");
}

#[test]
fn ambiguous_names_require_ids_and_unknown_common_pads_are_not_guessed() {
    let mut data = board();
    let mut cases = differential(&data, &pairs());
    let pads = data["objects"].as_array_mut().unwrap();
    for pad in pads
        .iter_mut()
        .filter(|pad| pad["net"] == "P" && pad["parent"] == "end")
    {
        pad["name"] = json!("duplicate");
    }
    assert_eq!(task(&data, &cases)["status"], "COVERED");
    cases[0]["params"]["to_pad"] = json!("duplicate");
    assert_eq!(task(&data, &cases)["status"], "MISSING");
    let missing = branch_tasks(&data, &pairs()[1..], &[]);
    assert_eq!(missing[0]["status"], "MISSING");
    assert!(missing[0]["common_terminal"].is_null());
    data["objects"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["id"] != "po" && o["id"] != "no");
    assert!(branch_tasks(&data, &pairs(), &[]).is_empty());
}

#[test]
fn separate_contact_banks_require_all_rows_and_ordinary_multidrop_is_unchanged() {
    let mut data = board();
    let objects = data["objects"].as_array_mut().unwrap();
    objects.retain(|o| o["parent"] != "end");
    objects.push(json!({"type":"footprint","id":"bank","category":"Connector"}));
    for (row, k) in ["K", "L", "M"].iter().enumerate() {
        for (column, net) in [(8, "P"), (9, "N")] {
            let name = format!("{k}{column}");
            objects.push(
                json!({"type":"pad","parent":"bank","net":net,"id":name,"number":name,
                "x":2_000_000+row*500_000,"y":column*500_000}),
            );
        }
    }
    let cases = differential(&data, &pairs());
    assert_eq!(cases.len(), 3);
    assert_eq!(task(&data, &cases)["status"], "COVERED");
    assert_eq!(task(&data, &cases[1..])["status"], "MISSING");
    for pad in data["objects"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .filter(|o| o["parent"] == "bank")
    {
        pad["parent"] = pad["x"].to_string().into();
    }
    assert!(branch_tasks(&data, &pairs(), &cases).is_empty());
}

#[test]
fn a_fitted_shunt_to_the_declared_reference_is_not_a_driver() {
    let mut data = board();
    let mut rules = pairs();
    rules[1]["reference_net"] = json!("return");
    let cases = differential(&data, &rules);
    data["objects"].as_array_mut().unwrap().extend([
        json!({"type":"pad","id":"near","parent":"load","net":"P"}),
        json!({"type":"pad","id":"far","parent":"load","net":"return"}),
    ]);
    assert_eq!(differential(&data, &rules), cases);
    assert_eq!(branch_tasks(&data, &rules, &cases)[0]["status"], "COVERED");
    rules[1]["reference_net"] = json!("another");
    assert_eq!(branch_tasks(&data, &rules, &cases)[0]["status"], "MISSING");
}
