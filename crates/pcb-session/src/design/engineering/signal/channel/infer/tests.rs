use super::*;

fn example(left: &str, right: &str) -> Value {
    json!({
        "rules":{"clock_nets":["CLK_P","CLK_N"],"clearance":100_000},
        "objects":[
            {"type":"track","net":"CLK_P","x":0,"y":0,"x2":2_000_000,"y2":0,"width":200_000},
            {"type":"track","net":"CLK_N","x":0,"y":350_000,"x2":2_000_000,"y2":350_000,"width":200_000},
            {"type":"footprint","id":"xtal","name":"X7","library":"CRYSTAL-SMD"},
            {"type":"pad","parent":"xtal","net":left},
            {"type":"pad","parent":"xtal","net":right}
        ]
    })
}

fn add(data: &mut Value, reference: &str, pins: &[&str]) {
    let objects = data["objects"].as_array_mut().unwrap();
    objects.push(json!({"type":"footprint","id":reference,"name":reference}));
    for net in pins {
        objects.push(json!({"type":"pad","parent":reference,"net":net}));
    }
}

#[test]
fn passive_crystal_across_clock_pins_is_not_a_differential_link() {
    let mut data = example("CLK_P", "CLK_N");
    assert!(infer_pairs(&data).is_empty());
    assert!(infer(&data, true).is_empty());
    data["objects"][2]["dnp"] = json!(true);
    assert_eq!(infer_pairs(&data).len(), 1);
    data["objects"][2]["dnp"] = json!(false);
    data["objects"][2]["library"] = json!("GENERIC");
    assert_eq!(infer_pairs(&data).len(), 1);
    data["objects"][2]["symbol_kind"] = json!("crystal");
    assert!(infer_pairs(&data).is_empty());
}

#[test]
fn grounded_case_with_one_series_element_on_either_leg() {
    for (leg, direct, link) in [("CLK_P", "CLK_N", "L3"), ("CLK_N", "CLK_P", "R1")] {
        let mut data = example("inside", direct);
        data["objects"].as_array_mut().unwrap().extend([
            json!({"type":"pad","parent":"xtal","net":"GND"}),
            json!({"type":"pad","parent":"xtal","net":"GND"}),
        ]);
        data["nets"] =
            json!([{"name":"GND","pins":[{"reference":"X7","electrical_type":"power_in"}]}]);
        add(&mut data, link, &[leg, "inside"]);
        add(&mut data, "C12", &["inside", "GND"]);
        add(&mut data, "C3", &["GND", direct]);
        add(&mut data, "U1", &[leg, direct, "VCC", "GND"]);
        assert!(infer_pairs(&data).is_empty());
        assert!(infer(&data, true).is_empty());
        add(&mut data, "J1", &["inside", "other"]);
        assert_eq!(infer_pairs(&data).len(), 1);
    }
}

#[test]
fn insufficient_or_active_evidence_keeps_real_clock_pairs() {
    for extra in [["3V3", "GND"], ["OUT", "OUT"], ["", "GND"]] {
        let mut data = example("CLK_P", "CLK_N");
        for net in extra {
            data["objects"]
                .as_array_mut()
                .unwrap()
                .push(json!({"type":"pad","parent":"xtal","net":net}));
        }
        assert_eq!(infer_pairs(&data).len(), 1);
    }
    let mut data = example("CLK_P", "CLK_N");
    data["nets"] = json!([{"name":"CLK_P","pins":[{"reference":"X7","electrical_type":"output"}]}]);
    assert_eq!(infer(&data, true).len(), 1);
    data["nets"] = json!([]);
    data["objects"][2]["library"] = json!("Crystal Oscillator LVDS");
    assert_eq!(infer_pairs(&data).len(), 1);
    data["objects"][2]["library"] = json!("XTAL-CONNECTOR");
    assert_eq!(infer_pairs(&data).len(), 1);
    let mut data = example("CLK_P", "inside");
    add(&mut data, "L1", &["inside", "CLK_N"]);
    data["objects"][5]["dnp"] = json!(true);
    assert_eq!(infer_pairs(&data).len(), 1);
    let mut data = example("CLK_P", "inside");
    add(&mut data, "U2", &["inside", "CLK_N"]);
    assert_eq!(infer_pairs(&data).len(), 1);
    let mut data = example("CLK_P", "inside");
    add(&mut data, "R2", &["inside", "mid"]);
    add(&mut data, "R3", &["mid", "CLK_N"]);
    assert_eq!(infer_pairs(&data).len(), 1);
}

#[test]
fn explicit_channels_are_still_protected() {
    let mut data = example("CLK_P", "CLK_N");
    data["rules"]["differential_pairs"] =
        json!([{"name":"user pair","positive":"CLK_P","negative":"CLK_N","max_gap":300_000}]);
    assert!(!super::super::channels(&data).is_empty());
}
