use super::super::inspect_reference;
use super::*;

fn fill(left: i64, right: i64) -> [Value; 2] {
    [
        json!([[left, -1_000_000], [right, -1_000_000], [right, 1_000_000]]),
        json!([[left, -1_000_000], [right, 1_000_000], [left, 1_000_000]]),
    ]
}

fn fixture(edge: i64) -> Value {
    json!({"layers":["F.Cu","In1.Cu","In2.Cu","B.Cu"],
    "rules":{"clearance":125_000},
    "objects":[
        {"type":"track","id":"line","layer":"F.Cu","net":"S",
            "x":0,"y":0,"x2":4_000_000,"y2":0,"width":150_000},
        {"type":"pad","id":"terminal","name":"P1","net":"S","layer":"F.Cu",
            "mount":"thru_hole","shape":"circle","x":0,"y":0,"w":1_000_000,
            "h":1_000_000,"drill":600_000,"plated":true},
        {"type":"zone","id":"plane","layer":"In1.Cu","net":"R","filled":true,
            "clearance":150_000,"filled_polygons":fill(edge,5_000_000)}
    ]})
}

fn check(data: &Value, terminal_only: bool) -> Value {
    let lines = rows(data)
        .filter(|o| o["net"] == "S" && o["type"] == "track")
        .filter_map(Trace::from)
        .collect::<Vec<_>>();
    let mut info = json!({});
    let mut issues = vec![];
    inspect_reference(
        data,
        &json!({"reference_net":"R","name":"pair"}),
        "S",
        &lines,
        &mut HashMap::new(),
        &mut info,
        &mut issues,
    );
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0]["actual_nm"], info["unreferenced_nm"]);
    if terminal_only {
        assert_eq!(issues[0]["code"], "TERMINAL_CLEARANCE", "{info}");
        assert_eq!(issues[0]["severity"], "info");
        let topology = &info["return_topology"];
        assert_eq!(topology["terminal_clearance_nm"], info["unreferenced_nm"]);
        assert_eq!(topology["plane_gap_nm"], 0);
    } else {
        assert_eq!(issues[0]["code"], "RETURN_PATH", "{info}");
        assert_eq!(issues[0]["severity"], "warning");
    }
    info
}

#[test]
fn evidence_survives_at_either_or_both_ends() {
    let mut data = fixture(650_000);
    let info = check(&data, true);
    assert_eq!(info["unreferenced_nm"], 650_000);
    let gap = &info["unreferenced_spans"][0];
    assert_eq!(gap["gap_kind"], "terminal_clearance");
    assert_eq!(gap["locations_nm"], json!([[0, 0], [650_000, 0]]));
    assert_eq!(gap["terminal_id"], "terminal");
    data["objects"][0]["x"] = json!(4_000_000);
    data["objects"][0]["x2"] = json!(0);
    data["objects"][1]["shape"] = json!("rect");
    check(&data, true);
    let mut other = data["objects"][1].clone();
    other["id"] = json!("far");
    other["x"] = json!(4_000_000);
    data["objects"].as_array_mut().unwrap().push(other);
    data["objects"][2]["filled_polygons"] = json!(fill(650_000, 3_350_000));
    let info = check(&data, true);
    assert_eq!(info["unreferenced_nm"], 1_300_000);
    assert_eq!(info["unreferenced_span_count"], 2);
}

#[test]
fn only_local_zone_pad_clearance_and_rounding_are_applicable() {
    check(&fixture(652_000), true);
    check(&fixture(652_001), false);
    let mut data = fixture(720_000);
    data["rules"]["clearance_matrix"] = json!([{"a":"via","b":"zone","clearance":220_000}]);
    check(&data, false);
    data["rules"]["clearance_matrix"][0]["a"] = json!("pad");
    check(&data, true);
    let mut data = fixture(850_000);
    data["objects"][1]["shape"] = json!("rect");
    data["objects"][1]["w"] = json!(1_400_000);
    check(&data, false);
}

#[test]
fn unproven_pad_or_pass_through_keeps_the_warning() {
    for (key, value) in [
        ("net", json!("other")),
        ("plated", json!(false)),
        ("plated", Value::Null),
        ("drill", json!(0)),
        ("drill", json!(1_000_000)),
        ("drill_x", json!(400_000)),
        ("mount", json!("smd")),
        ("mount", json!("np_thru_hole")),
        ("layers", json!(["F.Cu", "B.Cu"])),
        ("x", json!(1)),
    ] {
        let mut data = fixture(650_000);
        data["objects"][1][key] = value;
        check(&data, false);
    }
    for (x, y, x2, y2) in [(0, 0, -1_500_000, 0), (0, -1_500_000, 0, 1_500_000)] {
        let mut data = fixture(650_000);
        data["objects"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"track","id":"cross","layer":"B.Cu","net":"S",
                "x":x,"y":y,"x2":x2,"y2":y2,"width":150_000}));
        let info = check(&data, false);
        assert_eq!(info["return_topology"]["terminal_clearance_nm"], 0);
    }
}

#[test]
fn missing_fill_full_segment_and_independent_split_are_not_terminal_clearances() {
    let mut data = fixture(650_000);
    data["objects"][2]["filled"] = json!(false);
    check(&data, false);
    data = fixture(650_000);
    data["objects"][0]["x2"] = json!(650_000);
    check(&data, false);
    data = fixture(650_000);
    let mut triangles = fill(650_000, 2_000_000).to_vec();
    triangles.extend(fill(2_010_000, 5_000_000));
    data["objects"][2]["filled_polygons"] = json!(triangles);
    let info = check(&data, false);
    assert_eq!(info["return_topology"]["plane_gap_nm"], 10_000);
    assert_eq!(info["return_topology"]["terminal_clearance_nm"], 650_000);
    assert_eq!(info["unreferenced_nm"], 660_000);
}
