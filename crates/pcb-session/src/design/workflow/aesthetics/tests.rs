use super::{BTreeSet, Value, aligned, inspect, json};

fn board() -> Value {
    json!({"objects":[
        {"type":"outline","x":0,"y":0,"w":40_000_000,"h":30_000_000},
        {"type":"footprint","name":"R1","id":"first","library":"R_0603","x":-3_000_000,"y":0,"w":1_600_000,"h":800_000},
        {"type":"footprint","name":"R2","id":"mid","library":"R_0603","x":500_000,"y":250_000,"w":1_600_000,"h":800_000},
        {"type":"footprint","name":"R3","id":"last","library":"R_0603","x":3_000_000,"y":0,"w":1_600_000,"h":800_000,"rotation":180},
        {"type":"footprint","name":"J1","id":"port","library":"Header","x":3_000_000,"y":-14_500_000,"w":6_000_000,"h":1_000_000},
        {"type":"pad","net":"BUS","parent":"first","x":-3_000_000,"y":0,"w":500_000,"h":500_000},
        {"type":"pad","net":"BUS","parent":"last","x":3_000_000,"y":0,"w":500_000,"h":500_000},
        {"type":"track","net":"BUS","x":-3_000_000,"y":0,"x2":3_000_000,"y2":0},
        {"type":"text","layer":"F.SilkS","text":"A","x":-2_000_000,"y":-4_000_000,"size":800_000}
    ]})
}

fn component(report: &Value, key: &str) -> i64 {
    report["components"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == key)
        .and_then(|item| item["score"].as_i64())
        .unwrap()
}

#[test]
fn evidence_scales_and_translates_without_changing_grades() {
    let mut data = board();
    let before = inspect(&data);
    assert_eq!(before["components"].as_array().unwrap().len(), 8);
    for o in data["objects"].as_array_mut().unwrap() {
        for key in ["x", "y", "x2", "y2", "w", "h", "size"] {
            if let Some(value) = o[key].as_i64() {
                let delta = match key {
                    "x" | "x2" => 12_000_000,
                    "y" | "y2" => -60_000_000,
                    _ => 0,
                };
                o[key] = json!(value * 3 + delta);
            }
        }
    }
    assert_eq!(inspect(&data), before);
}

#[test]
fn absence_of_visual_evidence_does_not_count_as_a_failure() {
    let mut data = board();
    data["objects"].as_array_mut().unwrap().truncate(3);
    data["objects"][1]["layer"] = json!("Bottom Layer");
    let report = inspect(&data);
    assert_eq!(report["components"], json!([]));
    assert_eq!(report["assessed"], false);
    assert_eq!(report["score"], 5000);
}

#[test]
fn alignment_corrects_pitch_without_touching_anchors_or_locked_items() {
    let mut data = board();
    let baseline = inspect(&data);
    let names = BTreeSet::from(["R2".to_owned()]);
    let batches = aligned(&data, &names);
    assert_eq!(
        batches[0],
        vec![json!({"id":"mid","changes":{"x":0,"y":0}})]
    );
    data["objects"][2]["x"] = json!(0);
    data["objects"][2]["y"] = json!(0);
    let tidied = inspect(&data);
    for key in ["alignment", "spacing"] {
        assert!(component(&baseline, key) < component(&tidied, key));
        assert_eq!(component(&tidied, key), 10000);
    }
    assert_eq!(component(&tidied, "orientation"), 10000);
    assert!(aligned(&data, &names).is_empty());
    data["objects"][2]["rotation"] = json!(90);
    assert!(component(&inspect(&data), "orientation") < 10000);
    data["objects"][2]["y"] = json!(300_000);
    data["objects"][2]["locked"] = json!(true);
    assert!(aligned(&data, &names).is_empty());
    data["objects"][2]["locked"] = json!(false);
    data["objects"][6]["parent"] = json!("mid");
    data["objects"][6]["locked"] = json!(true);
    assert!(aligned(&data, &names).is_empty());
}

#[test]
fn centered_and_mirrored_ports_both_score_well() {
    let mut data = board();
    let unbalanced = component(&inspect(&data), "connectors");
    assert!(unbalanced < 10000);
    data["objects"][4]["x"] = json!(0);
    assert_eq!(component(&inspect(&data), "connectors"), 10000);
    let mut peer = data["objects"][4].clone();
    data["objects"][4]["x"] = json!(-5_000_000);
    peer["x"] = json!(5_000_000);
    peer["id"] = json!("port2");
    peer["name"] = json!("J2");
    data["objects"].as_array_mut().unwrap().push(peer);
    assert_eq!(component(&inspect(&data), "connectors"), 10000);
    data["objects"][0]["points"] = json!([[0, 0], [40_000_000, 0], [0, 30_000_000]]);
    assert!(
        inspect(&data)["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["key"] != "connectors" && c["key"] != "balance")
    );
}

#[test]
fn splitting_a_trace_cannot_improve_its_grade() {
    let mut data = board();
    let original = inspect(&data);
    data["objects"][7]["x2"] = json!(0);
    data["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"track","net":"BUS","x":0,"y":0,"x2":3_000_000,"y2":0}));
    assert_eq!(inspect(&data), original);
    data["objects"][9]["y2"] = json!(3_000_000);
    let bend = component(&inspect(&data), "routing");
    assert!(bend < 10000);
    data["objects"][9]["x2"] = json!(0);
    assert!(component(&inspect(&data), "routing") < bend);
}

#[test]
fn silk_uses_visible_text_and_the_correct_board_face() {
    let mut data = board();
    data["objects"][8]["x"] = json!(3_000_000);
    data["objects"][8]["y"] = json!(0);
    assert_eq!(component(&inspect(&data), "silkscreen"), 0);
    data["objects"][8]["layer"] = json!("B.SilkS");
    assert_eq!(component(&inspect(&data), "silkscreen"), 10000);
    data["objects"][8]["hidden"] = json!(true);
    assert!(
        inspect(&data)["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["key"] != "silkscreen")
    );
}

#[test]
fn paired_alignment_moves_both_parts_or_only_the_unlocked_peer() {
    let mut data = board();
    let names = BTreeSet::from(["R1".to_owned(), "R2".to_owned()]);
    data["objects"].as_array_mut().unwrap().truncate(3);
    let both = aligned(&data, &names);
    assert_eq!(both[0].len(), 2);
    assert!(both[0].iter().all(|edit| edit["changes"]["y"] == 125_000));
    data["objects"][1]["locked"] = json!(true);
    assert_eq!(
        aligned(&data, &names),
        vec![vec![json!({"id":"mid","changes":{"x":500_000,"y":0}})]]
    );
    data["objects"].as_array_mut().unwrap().push(json!({
        "type":"footprint", "name":"U1", "id":"fixed", "w":400_000,"h":400_000, "x":500_000,"y":-500_000
    }));
    assert!(aligned(&data, &names).is_empty());
}

#[test]
fn common_supply_rails_do_not_imply_a_functional_group() {
    let mut data = board();
    let initial = component(&inspect(&data), "clustering");
    data["objects"][6]["x"] = json!(8_000_000);
    assert!(component(&inspect(&data), "clustering") < initial);
    for idx in [5, 6] {
        data["objects"][idx]["net"] = json!("3V3");
    }
    assert!(
        inspect(&data)["components"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["key"] != "clustering")
    );
}
