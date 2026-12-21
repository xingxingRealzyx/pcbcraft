use super::*;

fn connector() -> Part {
    Part {
        id: "J-test".into(),
        name: "Sample".into(),
        prefix: "J".into(),
        value: "JP".into(),
        symbol: Value::Null,
        land: json!({"pads":[
            {"id":"1","number":"1","mount":"smd","shape":"rectangle","xy_mm":[0,-0.5],"size_mm":[0.3,0.85]},
            {"id":"1@2","number":"1","mount":"thru_hole","shape":"oval","xy_mm":[1.,0.],
                "size_mm":[0.799_998_4,1.799_996_4],"drill_mm":0.500_024_4,"drill_x_mm":0.500_024_4,"drill_y_mm":1.499_997},
            {"id":"@npth1","number":"","mount":"np_thru_hole","shape":"circle",
                "size_mm":[0.65,0.65],"drill_mm":0.65,"xy_mm":[-1.,0.]}
        ]}),
        notes: vec![],
        origin: Some(json!({"manufacturer":"Vendor","mpn":"JP"})),
    }
}

fn drawing() -> Value {
    json!({"format":"pcbcraft.land-reference/1","part_id":"J-test","manufacturer":"Vendor","mpn":"JP",
    "source":"JP drawing p1","revision":"A","tolerance_mm":0.05,
    "pads":[
        {"id":"@npth1","shape":"round","mount":"np_thru_hole","size_mm":[0.65,0.65],"drill_mm":[0.65,0.65]},
        {"id":"1@2","size_mm":[0.8,1.8],"drill_mm":[0.5,1.5]},
        {"id":"1","shape":"rect","size_mm":[0.35,0.8],"xy_mm":[0,-0.45]}
    ]})
}

#[test]
fn uses_physical_ids_and_inclusive_nanometre_boundaries() {
    let part = connector();
    let mut doc = drawing();
    let all = compare(&part, &doc).unwrap();
    assert_eq!(all["status"], "match");
    assert_eq!(all["checked_pads"], 3);
    assert_eq!(all["tolerance_nm"], 50_000);
    assert_eq!(all["reference_sha256"], digest(&doc));
    doc["pads"][2]["xy_mm"][1] = json!(-0.449_999);
    let changed = compare(&part, &doc).unwrap();
    assert_ne!(all["reference_sha256"], changed["reference_sha256"]);
    assert_eq!(changed["findings"][0]["field"], "xy_mm[1]");
    assert_eq!(changed["findings"][0]["delta_nm"], -50_001);
}

#[test]
fn reports_slot_and_land_axes_independently() {
    let mut doc = drawing();
    doc["pads"] = json!([{"id":"1@2","size_mm":[1.,2.1],"drill_mm":[0.6,1.7]}]);
    let out = compare(&connector(), &doc).unwrap();
    assert_eq!(out["status"], "review");
    assert_eq!(out["checked_pads"], 1);
    assert_eq!(out["total_pads"], 3);
    assert_eq!(rows(&out, "findings").count(), 4);
    let finding = &out["findings"][2];
    assert_eq!(finding["pad_id"], "1@2");
    assert_eq!(finding["field"], "drill_mm[0]");
    assert_eq!(finding["expected_nm"], 600_000);
    assert_eq!(finding["actual_nm"], 500_024);
    assert_eq!(finding["delta_nm"], -99_976);
    assert_eq!(out["findings"][3]["delta_nm"], -200_003);
}

#[test]
fn missing_evidence_never_gives_a_match() {
    let part = connector();
    let absent = compare(&part, &Value::Null).unwrap();
    assert_eq!(absent["status"], "unverified");
    assert_eq!(absent["checked_pads"], 0);
    let mut doc = drawing();
    doc["pads"][1].as_object_mut().unwrap().remove("drill_mm");
    let incomplete = compare(&part, &doc).unwrap();
    assert_eq!(incomplete["status"], "partial");
    assert_eq!(incomplete["incomplete_pads"], json!(["1@2"]));
    doc["pads"] = json!([{"id":"1@2","drill_mm":[0.5,1.5]}]);
    let subset = compare(&part, &doc).unwrap();
    assert_eq!(subset["status"], "partial");
    assert_eq!(subset["unreferenced_pads"], json!(["1", "@npth1"]));
}

#[test]
fn missing_physical_pad_missing_drill_and_type_mismatches_require_review() {
    let mut doc = drawing();
    doc["pads"] = json!([
        {"id":"9","size_mm":[1,1]},
        {"id":"1","mount":"thru_hole","shape":"oval","drill_mm":[0.2,0.3]}
    ]);
    let out = compare(&connector(), &doc).unwrap();
    assert_eq!(out["status"], "review");
    assert_eq!(out["checked_pads"], 1);
    let fields: Vec<_> = rows(&out, "findings")
        .map(|v| v["field"].as_str().unwrap())
        .collect();
    assert_eq!(
        fields,
        ["id", "shape", "mount", "drill_mm[0]", "drill_mm[1]"]
    );
    assert_eq!(out["findings"][1]["actual"], "rect");
    assert!(out["findings"][3]["actual_nm"].is_null());
}

#[test]
fn rejects_ambiguous_or_mismatched_references() {
    let mut part = connector();
    for (key, bad) in [
        ("format", json!("unknown")),
        ("part_id", json!("J-wrong")),
        ("mpn", json!("JQ")),
        ("manufacturer", json!("other")),
        ("revision", json!(" ")),
        ("source", Value::Null),
        ("tolerance_mm", json!(-0.000_000_1)),
        ("pads", json!([])),
        ("approved", json!(true)),
    ] {
        let mut doc = drawing();
        doc[key] = bad;
        assert!(compare(&part, &doc).is_err(), "{key}");
    }
    for pad in [
        json!({"id":"1","size_mm":[0.3,0.85]}),
        json!({"id":"missing","xy_mm":[1]}),
        json!({"id":"@npth1","drill_mm":[0,0]}),
        json!({"id":"@npth1","mount":"smd","drill_mm":[0.5,0.5]}),
        json!({"id":"@npth1","size_mm":[1,1],"drill_mm":[2,1]}),
        json!({"id":"@npth1","size_mm":[1,1],"dril_mm":[0.5,0.5]}),
        json!({"id":"@npth1","shape":"oval"}),
    ] {
        let mut doc = drawing();
        doc["pads"][0] = pad;
        assert!(compare(&part, &doc).is_err());
    }
    part.land["pads"][0]["id"] = json!("1@2");
    assert!(compare(&part, &drawing()).is_err());
    part.origin = None;
    assert!(compare(&part, &drawing()).is_err());
}

fn opposed_example() -> (Part, Value) {
    let mut part = connector();
    part.land = json!({"pads":[
        {"id":"L","mount":"smd","xy_mm":[1.,-0.3],"rotation":90,"size_mm":[0.3,0.25]},
        {"id":"R","mount":"smd","xy_mm":[1.,0.3],"size_mm":[0.25,0.3]}
    ]});
    let reference = json!({"format":"pcbcraft.land-reference/1","part_id":part.id,
        "manufacturer":"Vendor","mpn":"JP","source":"drawing","revision":"B",
        "pair_mm":{"axis":"y","ids":["R","L"],"width":[0.25,0.3],
        "gap":[0.3,0.4],"span":[0.8,0.9]}});
    (part, reference)
}

#[test]
fn compares_opposed_lands_along_drawn_axis_with_inclusive_ranges() {
    let (mut part, mut doc) = opposed_example();
    let report = compare(&part, &doc).unwrap();
    assert_eq!(report["status"], "match");
    assert_eq!(report["checked_pads"], 2);
    assert!(report["tolerance_nm"].is_null());
    doc["pair_mm"]["length"] = json!([0.3, 0.3]);
    part.land["pads"][1]["xy_mm"][1] = json!(0.299_999);
    part.land["pads"][1]["size_mm"][0] = json!(0.300_001);
    let report = compare(&part, &doc).unwrap();
    assert_eq!(report["status"], "review");
    assert_eq!(report["blocking"], false);
    let rows = report["findings"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0]["field"], "width");
    assert_eq!(rows[0]["max_nm"], 300_000);
    assert_eq!(rows[0]["delta_nm"], 1.0);
    assert_eq!(rows[1]["field"], "gap");
    assert_eq!(rows[1]["expected"], "0.3–0.4 mm");
    assert_eq!(rows[1]["delta_nm"], -1.0);
}

#[test]
fn span_and_gap_do_not_hide_asymmetry_or_round_half_nanometres() {
    let (mut part, mut doc) = opposed_example();
    doc["pair_mm"]["gap"] = json!([0.2, 0.3]);
    doc["pair_mm"]["span"] = json!([0.9, 0.95]);
    part.land["pads"][0]["size_mm"][0] = json!(0.300_001);
    let report = compare(&part, &doc).unwrap();
    assert_eq!(report["status"], "partial");
    doc["pair_mm"]["length"] = json!([0.3, 0.31]);
    assert_eq!(compare(&part, &doc).unwrap()["status"], "match");
    doc["pair_mm"]["span"] = json!([0.9, 0.9]);
    assert_eq!(
        compare(&part, &doc).unwrap()["findings"][0]["delta_nm"],
        0.5
    );
}

#[test]
fn opposed_reference_rejects_invalid_ranges_and_mixed_formats() {
    let (part, doc) = opposed_example();
    for bad in [
        json!({"axis":"x","ids":["L","R"]}),
        json!({"axis":"z","ids":["L","R"],"length":[1,2]}),
        json!({"axis":"x","ids":["R","R"],"gap":[1,1]}),
        json!({"axis":"x","ids":["L","R"],"width":[2,1]}),
        json!({"axis":"x","ids":["L","R"],"gap":[0,1]}),
        json!({"axis":"x","ids":["L","R"],"length":[1,2],"gap":[1,2],"span":[2,2]}),
        json!({"axis":"x","ids":["L","R"],"width":[1,2],"approved":true}),
    ] {
        let mut bad_doc = doc.clone();
        bad_doc["pair_mm"] = bad;
        assert!(compare(&part, &bad_doc).is_err());
    }
    for key in ["pads", "tolerance_mm"] {
        let mut bad_doc = doc.clone();
        bad_doc[key] = drawing()[key].clone();
        assert!(compare(&part, &bad_doc).is_err());
    }
}

#[test]
fn opposed_pads_require_coverage_and_correct_orientation() {
    let (part, mut doc) = opposed_example();
    for (key, bad) in [
        ("rotation", json!(45)),
        ("mount", json!("thru_hole")),
        ("xy_mm", json!([1.1, 0.3])),
        ("xy_mm", json!([1., -0.25])),
    ] {
        let (mut changed, _) = opposed_example();
        changed.land["pads"][1][key] = bad;
        let report = compare(&changed, &doc).unwrap();
        assert_eq!(report["status"], "review");
        assert_eq!(report["blocking"], true);
    }
    doc["pair_mm"].as_object_mut().unwrap().remove("width");
    assert_eq!(compare(&part, &doc).unwrap()["status"], "partial");
    doc["pair_mm"]["ids"][1] = json!("missing");
    let out = compare(&part, &doc).unwrap();
    assert_eq!(out["status"], "review");
    assert_eq!(out["unreferenced_pads"], json!(["L"]));
    assert_eq!(out["checked_pads"], 1);
}

#[test]
fn nominal_differences_do_not_hide_misalignment_or_a_missing_pad() {
    let part = connector();
    let mut reference = drawing();
    reference["tolerance_mm"] = json!(0);
    reference["pads"] = json!([{"id":"1","mount":"smd","shape":"oval",
        "size_mm":[0.35,0.8],"xy_mm":[0,-0.45]}]);
    let report = compare(&part, &reference).unwrap();
    assert_eq!(report["status"], "review");
    assert_eq!(report["blocking"], false);
    assert!(report["blocking_finding"].is_null());
    assert_eq!(rows(&report, "findings").count(), 4);

    let mut forged = reference.clone();
    forged["blocking"] = json!(false);
    assert!(compare(&part, &forged).is_err());
    for (key, value) in [
        ("xy_mm", json!([0.16, -0.5])),
        ("mount", json!("thru_hole")),
    ] {
        let mut changed = reference.clone();
        changed["pads"][0][key] = value;
        assert_eq!(compare(&part, &changed).unwrap()["blocking"], true);
    }
    let mut explicit = reference.clone();
    explicit["tolerance_mm"] = json!(0.01);
    assert_eq!(compare(&part, &explicit).unwrap()["blocking"], true);
    reference["pads"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"9","size_mm":[1.,1.]}));
    let mixed = compare(&part, &reference).unwrap();
    assert_eq!(mixed["blocking"], true);
    assert_eq!(mixed["blocking_finding"], 4);
    assert_eq!(mixed["findings"][4]["field"], "id");
}

#[test]
fn only_a_larger_concentric_plated_bore_with_annulus_is_advisory() {
    let mut part = connector();
    part.land["pads"][1] = json!({"id":"1@2","mount":"thru_hole","shape":"circle",
        "xy_mm":[1,0],"size_mm":[1.6,1.6],"drill_mm":1.1,"plated":true});
    let mut reference = drawing();
    reference["tolerance_mm"] = json!(0);
    reference["pads"] = json!([{"id":"1@2","drill_mm":[1.02,1.02],"xy_mm":[1,0]}]);
    let report = compare(&part, &reference).unwrap();
    assert_eq!(report["status"], "review");
    assert_eq!(report["blocking"], false);
    for (key, value) in [
        ("drill_mm", json!(0.95)),
        ("drill_y_mm", json!(1.3)),
        ("xy_mm", json!([1.1, 0])),
        ("plated", json!(false)),
        ("mount", json!("np_thru_hole")),
        ("size_mm", json!([1.1, 1.1])),
    ] {
        let mut changed = connector();
        changed.land = part.land.clone();
        changed.land["pads"][1][key] = value;
        assert_eq!(
            compare(&changed, &reference).unwrap()["blocking"],
            true,
            "{key}"
        );
    }
    reference["pads"][0]
        .as_object_mut()
        .unwrap()
        .remove("xy_mm");
    assert_eq!(compare(&part, &reference).unwrap()["blocking"], true);
}
