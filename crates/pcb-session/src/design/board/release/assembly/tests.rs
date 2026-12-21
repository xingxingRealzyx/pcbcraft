use super::normalize;
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};
use zip::ZipArchive;

fn prepare(data: &Value, settings: &Value, dir: &Path) -> Result<Value, String> {
    super::prepare(data, settings, dir, &super::parts::LcscSources::new())
}

fn board() -> Value {
    json!({"objects":[
        {"type":"outline","id":"edge","x":0,"y":0,"w":40_000_000,"h":30_000_000},
        {"type":"footprint","id":"u","name":"U2","value":"=2+2 & <贴片>","library":"SOIC","model_key":"model","x":1_000_000,"y":2_000_000,"layer":"Bottom Layer","rotation":90},
        {"type":"pad","parent":"u","mount":"smd","land_id":"1","x":1_000_000,"y":1_000_000,"w":500_000,"h":400_000,"layer":"Bottom Layer","rotation":90},
        {"type":"pad","parent":"u","mount":"smd","land_id":"2","x":1_000_000,"y":4_000_000,"w":500_000,"h":400_000,"layer":"Bottom Layer","rotation":90}
    ],"models":{"model":{"manifest":{"part":{"prefix":"U","value":"=2+2 & <贴片>","origin":{"lcsc":"C12345","mpn":"ChipX",
        "assembly":{"center_mm":[0.3,0.1],"polarity_pad":"1","rotation_offset_deg":-90.001}}}}}}})
}

fn read(path: &Path) -> String {
    let mut zip = ZipArchive::new(File::open(path).unwrap()).unwrap();
    let mut sheet = String::new();
    zip.by_name("xl/worksheets/sheet1.xml")
        .unwrap()
        .read_to_string(&mut sheet)
        .unwrap();
    sheet
}

fn check(report: &Value, code: &str, severity: &str) {
    assert!(
        report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == code && d["severity"] == severity),
        "{report}"
    );
}

#[test]
fn smt_workbooks_have_stable_hashes_and_share_filtered_references() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    let objects = data["objects"].as_array_mut().unwrap();
    for name in ["J1", "J3", "R1", "R2", "R3", "R4", "R5", "TP1"] {
        let mut fp = json!({"type":"footprint","id":name,"name":name,"layer":"Top Layer","value":"100nF","library":"0603"});
        let mut pad = json!({"type":"pad","parent":name,"mount":"smd","land_id":"1","layer":"Top Layer","x":0,"y":0,"w":400_000,"h":400_000});
        match name {
            "J1" => pad["mount"] = json!("thru_hole"),
            "J3" => pad["paste"] = json!(false),
            "R1" => fp["dnp"] = json!(true),
            "R2" => fp["exclude_from_pos_files"] = json!(true),
            "R3" => fp["exclude_from_bom"] = json!(true),
            "R5" => {
                pad["paste"] = json!(false);
                fp["paste_apertures"] =
                    json!([{"layer":"F.Paste","points_nm":[[0,0],[100,0],[0,100]]}]);
            }
            _ => {}
        }
        objects.extend([fp, pad]);
    }
    let run = || prepare(&data, &json!({"exclude":["R4"]}), dir.path()).unwrap();
    let report = run();
    assert_eq!(report["placements"].as_array().unwrap().len(), 2);
    assert_eq!(report["excluded"].as_array().unwrap().len(), 7);
    assert_eq!(report["excluded"][1]["reason"], "no_paste");
    let p = &report["placements"][1];
    assert_eq!(p["reference"], "U2");
    assert_eq!(p["center_source"], "library");
    assert_eq!(p["x_mm"], json!(0.9));
    assert_eq!(p["y_mm"], json!(1.7));
    assert_eq!(p["rotation"], json!(359.999));
    assert_eq!(p["polarity_y_mm"], json!(1.));
    assert_eq!(p["mpn"], "ChipX");
    assert_eq!(p["lcsc"], "C12345");
    let bom = dir.path().join("BOM.xlsx");
    let cpl = dir.path().join("CPL.xlsx");
    let b = read(&bom);
    let c = read(&cpl);
    assert!(b.contains("嘉立创元件编号") && b.contains(">C12345<") && b.contains(">Quantity<"));
    assert!(
        c.contains(">Mid X<")
            && c.contains(">B<")
            && c.contains(">T<")
            && c.contains("<v>359.999</v>")
    );
    for sheet in [b, c] {
        assert!(!sheet.contains("<f>"));
        assert!(sheet.contains("=2+2 &amp; &lt;贴片&gt;"));
        assert!(sheet.contains(">U2<") && sheet.contains(">R5<"));
        for excluded in report["excluded"].as_array().unwrap() {
            assert!(!sheet.contains(&format!(">{}<", excluded["reference"].as_str().unwrap())));
        }
    }
    let bytes = || [fs::read(&bom).unwrap(), fs::read(&cpl).unwrap()];
    let first = bytes();
    assert_eq!(report, run());
    assert_eq!(bytes(), first);
}

#[test]
fn declared_centers_take_precedence_over_body_and_then_same_face_pad_estimates() {
    let dir = tempfile::tempdir().unwrap();
    let run =
        |data: &Value, p: &Value| prepare(data, p, dir.path()).unwrap()["placements"][0].clone();
    let mut data = board();
    let p = run(
        &data,
        &json!({"overrides":{"U2":{"center_mm":[-0.1,0.5],"rotation_offset_deg":270}}}),
    );
    assert_eq!(p["center_source"], "override");
    assert_eq!(p["x_mm"], json!(0.5));
    assert_eq!(p["y_mm"], json!(2.1));
    assert_eq!(p["rotation"], json!(0.));
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({"lcsc":"C12345"});
    let pads = run(&data, &json!({}));
    assert_eq!(pads["center_source"], "pads");
    assert_eq!(pads["y_mm"], json!(2.5));
    data["objects"][1]["body_size_nm"] = json!([4_000_000, 1_000_000]);
    data["objects"][1]["body_offset_nm"] = json!([200_000, 0]);
    let body = run(&data, &json!({}));
    assert_eq!(body["center_source"], "body");
    assert_eq!(body["y_mm"], json!(1.8));
}

#[test]
fn stale_references_and_invalid_part_data_block_assembly() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    data["objects"][1]["value"] = json!("substitute");
    let report = prepare(
        &data,
        &json!({"exclude":["R1"],"overrides":{"U2":{"polarity_pad":"absent"}}}),
        dir.path(),
    )
    .unwrap();
    check(&report, "SMT_LCSC_VALUE", "error");
    check(&report, "SMT_POLARITY_PAD", "error");
    check(&report, "SMT_UNKNOWN_REF", "error");
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({});
    data["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"footprint","id":"dup","name":"u2","dnp":true}));
    let second = prepare(&data, &json!({"require_lcsc":true}), dir.path()).unwrap();
    check(&second, "SMT_LCSC_MISSING", "error");
    check(&second, "SMT_DUPLICATE_REF", "error");
    check(&second, "SMT_POLARITY_REVIEW", "warning");
    check(&second, "SMT_ROTATION_REVIEW", "warning");
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({"assembly":{"mount":"exclude"}});
    let third = prepare(&data, &json!({}), dir.path()).unwrap();
    check(&third, "SMT_EMPTY", "error");
    assert_eq!(third["excluded"][0]["reason"], "library");
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({"lcsc": "C205 "});
    check(
        &prepare(&data, &json!({}), dir.path()).unwrap(),
        "SMT_LIBRARY_DATA",
        "error",
    );
    data["models"]["model"]["manifest"]["part"]["origin"] =
        json!({"assembly":{"rotation_offset_deg":1e30}});
    check(
        &prepare(&data, &json!({}), dir.path()).unwrap(),
        "SMT_LIBRARY_DATA",
        "error",
    );
}

#[test]
fn assembly_preflight_rejects_unknown_fields_and_attempts_to_override_sealed_parts() {
    assert_eq!(
        normalize(&json!({})).unwrap(),
        json!({"require_lcsc":false,"exclude":[],"overrides":{}})
    );
    for input in [
        json!({"require_lcsc":1}),
        json!({"ignore_dnp":true}),
        json!({"exclude":["U1","u1"]}),
        json!({"overrides":{"U1":{"lcsc":"C123"}}}),
        json!({"overrides":{"U1":{"rotation_offset_deg":1.0009}}}),
        json!({"overrides":{"U1":{"center_mm":[0,1]}},"exclude":["U1"]}),
        json!({"overrides":{"U1":{"mount":"smt"}}}),
    ] {
        assert!(normalize(&input).is_err(), "{input}");
    }
}

#[test]
fn large_ground_apertures_warn_and_independent_split_windows_replace_them() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    let run = |v: &Value| prepare(v, &json!({}), dir.path()).unwrap();
    data["objects"][1]["library"] = json!("QFN-80");
    data["objects"][3]["w"] = json!(6_500_000);
    data["objects"][3]["h"] = json!(6_500_000);
    check(&run(&data), "SMT_LARGE_PASTE", "warning");
    data["objects"][3]["paste"] = json!(false);
    data["objects"][1]["paste_apertures"] = json!([{"layer":"B.Paste","points_nm":[[0,0],[1_000_000,0],[1_000_000,1_000_000],[0,1_000_000]]}]);
    assert!(run(&data)["diagnostics"].as_array().unwrap().is_empty());
    data["objects"][1]["paste_apertures"] = json!([{"layer":"B.Paste","points_nm":[[0,0],[2_000_000,0],[2_000_000,2_000_000],[0,2_000_000]]}]);
    check(&run(&data), "SMT_LARGE_PASTE", "warning");
}

#[test]
fn cpl_coordinate_span_must_fit_board() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    let mut fp = data["objects"][1].clone();
    fp["id"] = json!("v");
    fp["name"] = json!("U3");
    let mut pad = data["objects"][2].clone();
    pad["parent"] = json!("v");
    data["objects"].as_array_mut().unwrap().extend([fp, pad]);
    let report = prepare(
        &data,
        &json!({"overrides":{"U3":{"center_mm":[100.,0.]}}}),
        dir.path(),
    )
    .unwrap();
    check(&report, "SMT_CPL_SPAN", "error");
    check(&report, "SMT_OUTSIDE", "warning");
}

#[test]
fn only_audited_sources_defer_missing_orientation_to_one_order_note() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    data["models"]["model"]["manifest"]["part"]["origin"]["assembly"] =
        json!({"center_mm":[0.1,0.3]});
    let sources = super::parts::LcscSources::from([(
        "u".into(),
        json!({"source_revision":"r4","lcsc":"C12345"}),
    )]);
    let unverified = prepare(&data, &json!({}), dir.path()).unwrap();
    check(&unverified, "SMT_POLARITY_REVIEW", "warning");
    check(&unverified, "SMT_ROTATION_REVIEW", "warning");
    let run = |settings: Value| super::prepare(&data, &settings, dir.path(), &sources).unwrap();
    let reviewed = run(json!({}));
    assert_eq!(reviewed["diagnostics"].as_array().unwrap().len(), 1);
    check(&reviewed, "SMT_ORIENTATION_PREVIEW", "info");
    assert_eq!(reviewed["diagnostics"][0]["references"], json!(["U2"]));
    assert_eq!(
        reviewed["placements"][0]["lcsc_source"]["source_revision"],
        "r4"
    );
    assert!(reviewed["placements"][0]["rotation_offset_deg"].is_null());
    assert_eq!(reviewed["placements"][0]["polarity_pad"], "");
    check(
        &run(json!({"overrides":{"U2":{"polarity_pad":"unknown"}}})),
        "SMT_POLARITY_PAD",
        "error",
    );
    let explicit = run(json!({"overrides":{"U2":{"polarity_pad":"1","rotation_offset_deg":0}}}));
    assert_eq!(explicit["diagnostics"], json!([]));
    assert_eq!(explicit["placements"][0]["orientation_preview"], false);
}

// A low projecting pin and a raised logo must not determine the upper shell's
// envelope. The extra unreferenced coordinate is a curve construction point.
fn shell(data: &mut Value, extra: &str) {
    use sha2::{Digest, Sha256};
    let more = if extra.contains("#42=EDGE_CURVE") {
        ",#43"
    } else {
        ""
    };
    let raw = format!(
        "ISO-10303-21;HEADER;ENDSEC;DATA;
#1=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#2=ADVANCED_BREP_SHAPE_REPRESENTATION('',(#3),#4);
#3=MANIFOLD_SOLID_BREP('',#5);
#5=CLOSED_SHELL('',(#6));#6=ADVANCED_FACE('',(#7),#58,.T.);
#7=FACE_OUTER_BOUND('',#9,.T.);#9=EDGE_LOOP('',(#34,#35,#36{more}));
#34=ORIENTED_EDGE('',*,*,#30,.T.);#35=ORIENTED_EDGE('',*,*,#31,.T.);
#36=ORIENTED_EDGE('',*,*,#32,.T.);#43=ORIENTED_EDGE('',*,*,#42,.T.);
#60=VERTEX_POINT('',#8);#61=EDGE_CURVE('',#20,#60,#59,.T.);
#8=CARTESIAN_POINT('',(200,0,4));
#10=CARTESIAN_POINT('',(-2,-1,4)); #11=CARTESIAN_POINT('',(2,-1,4));
#12=CARTESIAN_POINT('',(2,1,4)); #13=CARTESIAN_POINT('',(-2,1,4));
#14=CARTESIAN_POINT('',(6,1,0)); #15=CARTESIAN_POINT('',(0.8,0.8,4.1));
#20=VERTEX_POINT('',#10); #21=VERTEX_POINT('',#11);
#22=VERTEX_POINT('',#12); #23=VERTEX_POINT('',#13);
#24=VERTEX_POINT('',#14); #25=VERTEX_POINT('',#15);
#30=EDGE_CURVE('',#20,#21,#51,.T.); #31=EDGE_CURVE('',#22,#23,#52,.T.);
#32=EDGE_CURVE('',#24,#25,#53,.T.);{extra}
ENDSEC;END-ISO-10303-21;"
    );
    let b = &mut data["models"]["model"];
    b["manifest"]["facets"] = json!({"body":{"status":"ready","mount_side":"top",
        "coordinate_unit":"mm","rotation_unit":"deg","rotation_order":"XYZ",
        "rotation_xyz":[0,0,90],"translation_xyz":[0.7,-0.4,0],
        "contact_anchors":[{"pad_id":"1"}],"registration_tolerance_mm":0.01,
        "source":{"path":"part.step","sha256":format!("{:x}",Sha256::digest(raw.as_bytes()))}}});
    let land = json!({"pads":[{"id":"1","xy_mm":[1,0]},{"id":"2","xy_mm":[-2,0]}]}).to_string();
    b["manifest"]["facets"]["land"] = json!({"source":{"path":"land.json","sha256":format!("{:x}",Sha256::digest(land.as_bytes()))}});
    b["resources"] = json!({"part.step":raw,"land.json":land});
}

#[test]
fn registered_upper_body_precedes_pad_estimates_and_handles_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    let run = |d: &Value| prepare(d, &json!({}), dir.path()).unwrap()["placements"][0].clone();
    shell(&mut data, "");
    assert_eq!(run(&data)["center_source"], "library");
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({});
    let p = run(&data);
    assert_eq!(p["center_source"], "step");
    assert_eq!(p["x_mm"], json!(1.4));
    assert_eq!(p["y_mm"], json!(1.3));
    assert!(read(&dir.path().join("CPL.xlsx")).contains("<v>1.3</v>"));
    data["objects"][2]["y"] = json!(3_000_000);
    check(
        &prepare(&data, &json!({}), dir.path()).unwrap(),
        "SMT_ORIGIN_REVIEW",
        "warning",
    );
    data["objects"][2]["y"] = json!(1_000_000);
    for obj in &mut data["objects"].as_array_mut().unwrap()[1..] {
        obj["layer"] = json!("Top Layer");
    }
    assert_eq!(run(&data)["y_mm"], json!(2.7));
    data["objects"][1]["body_size_nm"] = json!([2_000_000, 2_000_000]);
    assert_eq!(run(&data)["center_source"], "body");
}

#[test]
fn uncertain_step_geometry_cannot_silently_move_a_mixed_mount_part() {
    let dir = tempfile::tempdir().unwrap();
    let mut data = board();
    data["models"]["model"]["manifest"]["part"]["origin"] = json!({});
    data["objects"].as_array_mut().unwrap().push(json!(
        {"type":"pad","parent":"u","mount":"thru_hole","land_id":"shell"}));
    for extra in [
        "#40=MAPPED_ITEM('a',#41,#42);",
        "#40=ITEM_DEFINED_TRANSFORMATION('',#41,#42);",
        "#40=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT($,.METRE.));",
        "#42=EDGE_CURVE('',#20,#99,#1,.T.);",
        "#40=VERTEX_POINT('',#41);#41=CARTESIAN_POINT('',(8,2,1.6));#42=EDGE_CURVE('',#20,#40,#1,.T.);",
    ] {
        shell(&mut data, extra);
        let report = prepare(&data, &json!({}), dir.path()).unwrap();
        check(&report, "SMT_ORIGIN_REVIEW", "warning");
        let p = &report["placements"][0];
        assert_eq!(p["center_source"], "origin");
        assert_eq!(p["y_mm"], json!(2.));
    }
}
