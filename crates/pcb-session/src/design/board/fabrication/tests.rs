use super::{DesignFile, export};
use serde_json::{Value, json};
use std::fs;

fn board() -> DesignFile {
    DesignFile::new(
        "pcb",
        "Bench.PcbDoc".into(),
        json!({"objects":[
            {"id":"edge","type":"outline","x":0,"y":0,"w":44_000_000,"h":44_000_000},
            {"id":"m1","type":"pad","x":-15_250_000,"y":15_250_000,"w":3_200_000,"h":3_200_000,
              "mount":"np_thru_hole","shape":"circle","drill":3_200_000},
            {"id":"u","type":"footprint","name":"J1","x":2_000_000,"y":-6_000_000,"rotation":90,
                "w":9_000_000,"h":7_000_000,"value":"USB, \"C\"","library":"USB4105"},
            {"id":"sh","parent":"u","type":"pad","number":"SH","x":2_000_000,"y":-6_000_000,
                "shape":"oval","mount":"thru_hole","w":1_000_000,"h":2_100_000,"rotation":90,
                "drill":600_000,"drill_x":600_000,"drill_y":1_700_000,"paste":true,"net":"GND"},
            {"id":"r","type":"footprint","name":"R1","x":0,"y":0,"layer":"B.Cu","rotation":-90,
                "w":2_000_000,"h":1_000_000,"value":"1k","library":"R0603"},
            {"id":"p","type":"pad","x":0,"y":0,"w":900_000,"h":950_000,"parent":"r","rotation":30,
                "layer":"Bottom Layer","shape":"roundrect","roundrect_rratio":200_000},
            {"id":"v","type":"via","layers":["Top Layer","Bottom Layer"],"end_layer":"Bottom Layer","x":-1_000_000,"y":500_001,"diameter":650_000,"drill":300_000,"net":"GND"},
            {"id":"t","type":"track","x":-1_000_000,"y":500_001,"x2":0,"y2":500_001,"layer":"Top","net":"GND","width":200_000},
            {"id":"z","type":"zone","x":0,"y":0,"layer":"B.Cu","net":"GND",
               "points":[[-5_000_000,0],[-10_000_000,0],[-5_000_000,4_000_000]],
               "filled_polygons":[[[-5_500_000,200_000],[-9_000_000,200_000],[-5_500_000,3_000_000]]]},
            {"id":"tx","type":"text","x":0,"y":3_000_000,"text":"SWIFT","layer":"F.SilkS"},
            {"id":"l","type":"silk","x":0,"y":0,"x2":7_000_000,"y2":7_000_000,"layer":"B.SilkS"}
        ]}),
    )
}

#[test]
fn x2_keeps_copper_mask_paste_and_profile_distinct() {
    let dir = tempfile::tempdir().unwrap();
    let result = export(&board(), "gerber", dir.path()).unwrap();
    let layer =
        |key: &str| fs::read_to_string(dir.path().join(format!("Board-{key}.gbr"))).unwrap();
    assert_eq!(result["layers"].as_array().unwrap().len(), 9);
    let front = layer("F_Cu");
    let back = layer("B_Cu");
    assert!(front.contains("%TF.FileFunction,Copper,L1,Top*%"));
    assert!(back.contains("%TF.FileFunction,Copper,L2,Bot*%"));
    for file in [&front, &back] {
        assert!(file.contains("O,2.100000X1.000000*%"));
        assert!(file.contains("X2000000Y-6000000D03*"));
        assert!(file.contains("X-1000000Y500001D03*"));
        assert!(!file.contains("X-15250000Y15250000D03*"));
        assert!(file.ends_with("M02*\n"));
    }
    assert!(front.contains("X0Y500001D01*"));
    assert!(!back.contains("X0Y500001D01*"));
    assert!(back.contains("G36*\nX-5500000Y200000D02*"));
    assert!(!back.contains("X-5000000Y0D02*"));
    assert!(!front.contains("G36*"));
    assert!(layer("B_Paste").contains("21,1,0.540000,0.950000,0,0,30*"));
    assert!(layer("F_Paste").contains("X2000000Y-6000000D03*"));
    assert!(!layer("B_Paste").contains("X2000000Y-6000000D03*"));
    let mask = layer("F_Mask");
    assert!(mask.contains("%TF.FilePolarity,Negative*%"));
    assert!(mask.contains("X-15250000Y15250000D03*"));
    assert!(!mask.contains("X-1000000Y500001D03*"));
    assert!(layer("Edge_Cuts").contains("X-22000000Y-22000000D01*"));
    assert!(layer("F_Silkscreen").contains("D01*"));
    assert!(layer("B_Silkscreen").contains("X7000000Y7000000D01*"));
}

#[test]
fn independent_stencil_windows_keep_physical_faces_and_concave_contours() {
    let mut file = board();
    file.data["rules"] = json!({"solder_paste_margin":50_000});
    file.data["objects"][2]["rotation"] = json!(45);
    file.data["objects"][3]["rotation"] = json!(45);
    file.data["objects"][3]["paste"] = json!(false);
    let baseline = tempfile::tempdir().unwrap();
    export(&file, "gerber", baseline.path()).unwrap();
    assert!(!baseline.path().join("Board-F_Paste.gbr").exists());

    // J1 is on the front, at (2,-6) mm rotated +45 degrees. The back
    // window is also viewed from the top and must not be mirrored.
    file.data["objects"][2]["paste_apertures"] = json!([
        {"layer":"F.Paste","points_nm":[
            [0,0],[400_000,0],[400_000,200_000],[200_000,200_000],[200_000,400_000],[0,400_000]
        ]},
        {"layer":"F.Paste","points_nm":[
            [-400_000,0],[-200_000,0],[-200_000,400_000],[-400_000,400_000]
        ]},
        {"layer":"B.Paste","points_nm":[[100_000,0],[400_000,0],[100_000,300_000]]}
    ]);
    let dir = tempfile::tempdir().unwrap();
    export(&file, "gerber", dir.path()).unwrap();
    let front = fs::read_to_string(dir.path().join("Board-F_Paste.gbr")).unwrap();
    let back = fs::read_to_string(dir.path().join("Board-B_Paste.gbr")).unwrap();
    assert!(front.contains("%TF.FileFunction,Paste,Top*%"));
    assert!(back.contains("%TF.FileFunction,Paste,Bot*%"));
    assert_eq!(front.matches("G36*").count(), 2);
    assert_eq!(front.matches("G37*").count(), 2);
    assert!(front.contains(concat!(
        "G36*\nX2000000Y-6000000D02*\nX2282843Y-5717157D01*\n",
        "X2141421Y-5575736D01*\nX2000000Y-5717157D01*\n",
        "X1858579Y-5575736D01*\nX1717157Y-5717157D01*\nX2000000Y-6000000D01*\nG37*"
    )));
    assert!(front.contains("G36*\nX1717157Y-6282843D02*"));
    assert!(!front.contains("D03*"));
    assert_eq!(back.matches("G36*").count(), 1);
    assert!(back.contains(concat!(
        "G36*\nX2070711Y-5929289D02*\nX2282843Y-5717157D01*\n",
        "X1858579Y-5717157D01*\nX2070711Y-5929289D01*\nG37*"
    )));
    assert!(back.contains("X0Y0D03*"));
    assert!(back.contains("21,1,0.540000,1.050000,0,0,30*"));
    for key in ["F_Cu", "B_Cu", "F_Mask", "B_Mask"] {
        let layer = format!("Board-{key}.gbr");
        assert_eq!(
            fs::read(dir.path().join(&layer)).unwrap(),
            fs::read(baseline.path().join(&layer)).unwrap(),
            "{layer}"
        );
    }
}

#[test]
fn invalid_stencil_never_writes_partial_gerbers() {
    for (x, rotation, window) in [
        (
            0,
            0,
            json!({"layer":"F.Cu","points_nm":[[0,0],[100,0],[0,100]]}),
        ),
        (
            0,
            0,
            json!({"layer":"F.Paste","points_nm":[[0,0],[0,100],[0,200]]}),
        ),
        // Rounding maps two adjacent vertices to (1,1) but leaves non-zero area.
        (
            0,
            45,
            json!({"layer":"F.Paste","points_nm":[[1,0],[2,0],[200,200],[0,200]]}),
        ),
        // The local polygon fits but the rotated world position exceeds 4.6.
        (
            9_999_999_999_i64,
            90,
            json!({"layer":"B.Paste","points_nm":[[0,0],[100,0],[0,-100]]}),
        ),
    ] {
        let mut file = board();
        let fp = &mut file.data["objects"][2];
        fp["x"] = json!(x);
        fp["rotation"] = json!(rotation);
        fp["paste_apertures"] = json!([window]);
        let dir = tempfile::tempdir().unwrap();
        assert!(export(&file, "gerber", dir.path()).is_err(), "{window}");
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn single_copper_layer_rejects_back_stencil_instead_of_dropping_it() {
    let mut file = board();
    file.data["objects"].as_array_mut().unwrap().truncate(4);
    file.data["layers"] = json!(["F.Cu"]);
    file.data["objects"][2]["paste_apertures"] =
        json!([{"layer":"B.Paste","points_nm":[[0,0],[100,0],[0,100]]}]);
    let dir = tempfile::tempdir().unwrap();
    let error = export(&file, "gerber", dir.path()).unwrap_err();
    assert!(error.contains("底层钢网"), "{error}");
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

#[test]
fn g85_slot_rotates_around_pad_centre_and_plating_is_separate() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(export(&board(), "drill", dir.path()).unwrap()["holes"], 3);
    let plated = fs::read_to_string(dir.path().join("Board-PTH.drl")).unwrap();
    let mechanical = fs::read_to_string(dir.path().join("Board-NPTH.drl")).unwrap();
    assert!(plated.contains("T01C0.300000\nT02C0.600000"));
    assert!(plated.contains("X2.550000Y-6.000000G85X1.450000Y-6.000000"));
    assert!(plated.contains("X-1.000000Y0.500001"));
    assert!(!plated.contains("-15.250000"));
    assert!(mechanical.contains("T01C3.200000"));
    assert!(mechanical.contains("X-15.250000Y15.250000"));
    assert!(!mechanical.contains("G85"));
}

#[test]
fn position_is_csv_escaped_and_bottom_side_keeps_editor_coordinates() {
    let mut file = board();
    file.data["objects"][4]["x"] = json!(-3_000_001);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out.csv");
    assert_eq!(export(&file, "position", &dest).unwrap()["placements"], 2);
    let rows = fs::read_to_string(dest).unwrap();
    assert!(rows.contains("\"J1\",\"USB, \"\"C\"\"\",\"USB4105\",2.000000,-6.000000,90,top"));
    assert!(rows.contains("\"R1\",\"1k\",\"R0603\",-3.000001,0.000000,270,bottom"));
}

#[test]
fn unsupported_shapes_never_become_a_different_board() {
    for (index, key, replacement) in [
        (0, "x2", json!(8_000_000)),
        (1, "net", json!("GND")),
        (3, "drill_y", json!(2_500_000)),
        (3, "drill_offset_x", json!(100_000)),
        (5, "shape", json!("custom")),
        (5, "paste_apertures", json!([])),
        (6, "end_layer", json!("In1.Cu")),
        (7, "mid_x", json!(500_000)),
        (8, "filled_polygons", Value::Null),
        (8, "layer", json!("In2.Cu")),
        (9, "text", json!("⚠")),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut file = board();
        if key == "x2" {
            file.data["objects"][index]["y2"] = json!(1_000_000);
        }
        file.data["objects"][index][key] = replacement;
        assert!(export(&file, "gerber", dir.path()).is_err(), "{key}");
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn mechanical_preview_has_cutouts_and_identifies_approximate_components() {
    let mut file = board();
    file.data["board_thickness_nm"] = json!(1_200_000);
    file.data["objects"][4]["height_nm"] = json!(750_000);
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("preview.step");
    let output = export(&file, "step", &dest).unwrap();
    assert_eq!(output["envelopes"], 2);
    assert_eq!(output["diagnostics"].as_array().unwrap().len(), 2);
    let step = fs::read_to_string(dest).unwrap();
    assert!(step.starts_with("ISO-10303-21;\nHEADER;"));
    assert!(step.ends_with("END-ISO-10303-21;\n"));
    assert_eq!(step.matches("FACETED_BREP(").count(), 3);
    assert!(step.contains("FACETED_BREP('ENVELOPE R1'"));
    assert!(step.contains("FACETED_BREP('BOARD'"));
    assert_eq!(step.matches("=FACE_BOUND(").count(), 6);
    assert!(step.contains(",-1.350000))"));
    assert!(step.contains(",1.600000))"));
}

#[test]
fn inline_board_export_uses_native_engines_and_preserves_design() {
    let (_home, mut session) = crate::design::parts::fixture();
    session
        .request("document.new", json!({"kind":"sch","name":"Fab"}))
        .unwrap();
    session
        .request("parts.place", json!({"part_id":"R_0603"}))
        .unwrap();
    session.request("sheet.to_pcb", json!({})).unwrap();
    // Keep both plated slots and non-plated holes in this CAM fixture without
    // relying on a connector with shorted, unassigned split contacts.
    session
        .request(
            "object.add_many",
            json!({"objects":[board().data["objects"][0],board().data["objects"][1],
            {"type":"pad","net":"SH","x":-13_000_000,"y":-10_000_000,"layer":"F.Cu",
             "mount":"thru_hole","shape":"oval","w":1_000_000,"h":2_100_000,
             "drill":600_000,"drill_x":600_000,"drill_y":1_700_000},
            {"type":"pad","net":"TEST","x":-13_000_000,"y":-14_000_000,"layer":"B.Cu","w":800_000,"h":800_000},
            {"type":"silk","x":0,"y":16_000_000,"x2":1_000_000,"y2":16_000_000,"layer":"F.SilkS","width":150_000},
            {"type":"silk","x":0,"y":16_000_000,"x2":1_000_000,"y2":16_000_000,"layer":"B.SilkS","width":150_000}]}),
        )
        .unwrap();
    let snapshot = session.request("document.get", json!({})).unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (format, files) in [("gerber", 9), ("drill", 2), ("position", 1), ("step", 1)] {
        let path = dir.path().join(format);
        let args = json!({"format":format,"path":path});
        let result = session.request("board.export", args.clone()).unwrap();
        assert_eq!(result["engine"], "pcbcraft");
        assert_eq!(result["files"].as_array().unwrap().len(), files);
        assert!(session.request("board.export", args).is_err());
        assert_eq!(
            session.request("document.get", json!({})).unwrap(),
            snapshot
        );
    }
}

#[test]
fn legacy_radius_and_canonical_profile_produce_the_same_gerber() {
    let mut file = board();
    file.data["objects"][0]["radius"] = json!(3_000_000);
    let (points, closed) = super::gerber::outline(&file.data["objects"][0]).unwrap();
    assert!(closed);
    assert_eq!(points.len(), 64);
    assert_eq!(points[0], (22_000_000, 19_000_000));
    assert_eq!(points[15], (19_000_000, 22_000_000));
    let profile = |f: &DesignFile| {
        let dir = tempfile::tempdir().unwrap();
        export(f, "gerber", dir.path()).unwrap();
        fs::read_to_string(dir.path().join("Board-Edge_Cuts.gbr")).unwrap()
    };
    let legacy = profile(&file);
    assert!(!legacy.contains("X22000000Y22000000"));
    file.data["objects"][0] = json!({"id":"edge","type":"outline","x":0,"y":0,"points":points});
    assert_eq!(legacy, profile(&file));
}

#[test]
fn domestic_rs274x_keeps_x2_geometry_and_reads_all_cam_primitives() {
    let mut file = board();
    file.data["layers"] = json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    file.data["objects"].as_array_mut().unwrap().push(json!({
        "id":"i","type":"via","layer":"In1.Cu","end_layer":"In2.Cu","x":1,"y":2,
        "diameter":650_000,"drill":300_000,"net":"GND"
    }));
    let dir = tempfile::tempdir().unwrap();
    let legacy = tempfile::tempdir().unwrap();
    export(&file, "gerber", legacy.path()).unwrap();
    let result = super::export_rs274x(&file, dir.path()).unwrap();
    export(&file, "drill", dir.path()).unwrap();
    let roles = result["file_functions"].as_object().unwrap();
    assert_eq!(roles.len(), 11);
    assert_eq!(roles["Board-In2_Cu.gbr"], "Copper,L3,Inr");
    for name in roles.keys() {
        let image = fs::read_to_string(dir.path().join(name)).unwrap();
        let x2 = fs::read_to_string(legacy.path().join(name)).unwrap();
        assert!(image.starts_with("%FSLAX46Y46*%\n%MOMM*%\n%LPD*%\n"));
        assert!(!image.contains("%TF."));
        assert_eq!(image, &x2[x2.find("%FSLAX46Y46*%").unwrap()..]);
    }
    let report = super::verify_plots(&file, dir.path()).unwrap();
    assert_eq!(report["valid"], true);
    assert_eq!(report["gerbers"], 11);
    assert_eq!(report["regions"], 1);
    assert_eq!(report["drill_files"], 3);
    assert_eq!(report["holes"], 4);
    assert_eq!(report["slots"], 1);
    assert_eq!(report["profile_edges"], 4);
    assert_eq!(
        report["profile_bounds_nm"],
        json!([-22_000_000, -22_000_000, 22_000_000, 22_000_000])
    );
    assert_eq!(report["sha256"].as_object().unwrap().len(), 14);
    assert!(report["sha256"]["Board-Buried-L2-L3.drl"].is_string());
    assert!(super::verify_plots(&file, legacy.path()).is_err());
}

#[test]
fn domestic_readback_rejects_individual_nm_errors_and_layer_changes() {
    let file = board();
    let dir = tempfile::tempdir().unwrap();
    super::export_rs274x(&file, dir.path()).unwrap();
    export(&file, "drill", dir.path()).unwrap();
    super::verify_plots(&file, dir.path()).unwrap();
    for (name, before, after) in [
        ("F_Cu.gbr", "%MOMM*%", "%MOIN*%"),
        ("F_Cu.gbr", "%LPD*%", "%LPC*%"),
        ("F_Cu.gbr", "0.200000", "0.200001"),
        ("F_Cu.gbr", "X0Y500001D01*", "X0Y500000D01*"),
        ("F_Cu.gbr", "X2000000Y-6000000D03*", "X2000000Y-6000001D03*"),
        ("F_Mask.gbr", "3.200000", "3.200001"),
        ("F_Paste.gbr", "O,2.100000", "R,2.100000"),
        ("B_Paste.gbr", "0,0,30*", "0,0,31*"),
        ("B_Paste.gbr", "0.360000", "0.360001"),
        ("B_Cu.gbr", "X-5500000Y200000D01*", "X-5500001Y200000D01*"),
        ("B_Cu.gbr", "G37*", "G36*"),
        ("Edge_Cuts.gbr", "X-22000000", "X-21999999"),
        ("B_Silkscreen.gbr", "M02*", "M02*\nD10*"),
        ("PTH.drl", "T01C0.300000", "T01C0.300001"),
        ("PTH.drl", "G85X1.450000", "G85X1.450001"),
        ("PTH.drl", "G90", "G91"),
        ("PTH.drl", "Plated,1,2", "Plated,1,3"),
        ("NPTH.drl", "NON_PLATED", "PLATED"),
    ] {
        let path = dir.path().join(format!("Board-{name}"));
        let original = fs::read_to_string(&path).unwrap();
        assert!(original.contains(before), "{name} {before}");
        fs::write(&path, original.replacen(before, after, 1)).unwrap();
        let message = super::verify_plots(&file, dir.path()).unwrap_err();
        assert!(message.contains(name), "{message}");
        fs::write(&path, original).unwrap();
    }
    let extra = dir.path().join("Stale.gbr");
    fs::write(&extra, "G01*\nM02*\n").unwrap();
    assert!(super::verify_plots(&file, dir.path()).is_err());
    fs::remove_file(extra).unwrap();
    fs::remove_file(dir.path().join("Board-B_Mask.gbr")).unwrap();
    assert!(super::verify_plots(&file, dir.path()).is_err());
}

#[test]
fn domestic_readback_preserves_empty_planes_and_no_drill_boards() {
    let mut file = board();
    file.data["layers"] = json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]);
    file.data["objects"]
        .as_array_mut()
        .unwrap()
        .retain(|o| o["type"] == "outline" || o["type"] == "track");
    let dir = tempfile::tempdir().unwrap();
    super::export_rs274x(&file, dir.path()).unwrap();
    let report = super::verify_plots(&file, dir.path()).unwrap();
    assert_eq!(report["holes"], 0);
    assert_eq!(report["gerbers"], 7);
    assert_eq!(report["strokes"], 5);
    assert_eq!(report["flashes"], 0);
    assert_eq!(report["regions"], 0);
    assert_eq!(report["layers"][1]["strokes"], 0);
}

#[test]
fn fabrication_rejects_crossing_touching_and_retraced_profile_edges() {
    // No zones or assembly output. Neither the pour engine nor the placement
    // list will validate these profiles on behalf of the CAM writer.
    for points in [
        json!([[-10, -10], [10, -10], [-10, 8], [6, 10]]),
        json!([[0, 0], [10, 0], [10, 10], [4, 0], [0, 10]]),
        json!([[0, 0], [10, 0], [4, 0], [10, 10], [0, 10]]),
        json!([[0, 0], [0, 10], [0, 4], [10, 10], [10, 0]]),
    ] {
        let mut file = board();
        file.data["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|o| o["type"] == "outline" || o["type"] == "track");
        file.data["objects"][0]["points"] = points.clone();
        let dir = tempfile::tempdir().unwrap();
        for error in [
            super::export_rs274x(&file, dir.path()).unwrap_err(),
            export(&file, "gerber", dir.path()).unwrap_err(),
        ] {
            assert!(error.contains("板框"), "{error} {points}");
        }
        assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    }
}

#[test]
fn segmented_profile_with_cutouts_is_checked_as_one_layer() {
    let mut file = board();
    let objects = file.data["objects"].as_array_mut().unwrap();
    objects.retain(|o| o["type"] == "track");
    // Unordered, mixed direction and including a straightened split.
    for (i, (x, y, x2, y2)) in [
        (-10, 10, 0, 10),
        (10, 10, 0, 10),
        (10, -10, 10, 10),
        (-10, -10, -10, 10),
        (-10, -10, 10, -10),
    ]
    .into_iter()
    .enumerate()
    {
        objects.push(json!({"id":format!("edge-{i}"),"type":"outline",
            "x":x*1_000_000,"y":y*1_000_000,"x2":x2*1_000_000,"y2":y2*1_000_000}));
    }
    for x in [-4, 4] {
        objects.push(
            json!({"id":format!("slot-{x}"),"type":"outline","x":x*1_000_000,"y":0,
            "w":2_000_000,"h":6_000_000,"radius":1_000_000}),
        );
    }
    let dir = tempfile::tempdir().unwrap();
    super::export_rs274x(&file, dir.path()).unwrap();
    let info = super::verify_plots(&file, dir.path()).unwrap();
    assert!(info["profile_edges"].as_u64().unwrap() > 100);
    let slot = file.data["objects"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap();
    slot["x"] = json!(10_000_000);
    let err = super::export_rs274x(&file, dir.path()).unwrap_err();
    assert!(err.contains("轮廓相交"), "{err}");
}

#[test]
fn dnp_removes_only_its_automatic_and_independent_stencil_features() {
    let mut file = board();
    file.data["objects"][2]["paste_apertures"] = json!([
        {"layer":"F.Paste","points_nm":[[0,0],[300_000,0],[300_000,100_000]]},
        {"layer":"B.Paste","points_nm":[[0,0],[300_000,0],[300_000,100_000]]}
    ]);
    file.data["objects"].as_array_mut().unwrap().swap(2, 3);
    let fitted = tempfile::tempdir().unwrap();
    let skipped = tempfile::tempdir().unwrap();
    export(&file, "gerber", fitted.path()).unwrap();
    export(&file, "drill", fitted.path()).unwrap();
    file.data["objects"][3]["dnp"] = json!(true);
    export(&file, "gerber", skipped.path()).unwrap();
    export(&file, "drill", skipped.path()).unwrap();
    // The release reader must accept the matching stencil and reject one
    // from a different population variant, even with identical copper.
    let cam = tempfile::tempdir().unwrap();
    super::export_rs274x(&file, cam.path()).unwrap();
    export(&file, "drill", cam.path()).unwrap();
    super::verify_plots(&file, cam.path()).unwrap();
    file.data["objects"][3]["dnp"] = json!(false);
    assert!(super::verify_plots(&file, cam.path()).is_err());
    let back = "Board-B_Paste.gbr";
    assert!(fitted.path().join("Board-F_Paste.gbr").exists());
    assert!(!skipped.path().join("Board-F_Paste.gbr").exists());
    assert!(
        fs::read_to_string(fitted.path().join(back))
            .unwrap()
            .contains("G36*")
    );
    let retained = fs::read_to_string(skipped.path().join(back)).unwrap();
    assert!(!retained.contains("G36*") && retained.contains("D03*"));
    for e in fs::read_dir(fitted.path()).unwrap() {
        let entry = e.unwrap();
        if !entry.file_name().to_string_lossy().contains("_Paste") {
            assert_eq!(
                fs::read(entry.path()).unwrap(),
                fs::read(skipped.path().join(entry.file_name())).unwrap()
            );
        }
    }
}

#[test]
fn dnp_is_visible_in_board_bom_but_not_in_position_or_step() {
    let mut file = board();
    file.data["objects"][2]["dnp"] = json!(true);
    let dir = tempfile::tempdir().unwrap();
    let bom = dir.path().join("parts.csv");
    let pos = dir.path().join("positions.csv");
    let step = dir.path().join("assembly.step");
    assert_eq!(export(&file, "bom", &bom).unwrap()["parts"], 2);
    let rows = fs::read_to_string(bom).unwrap();
    assert!(
        rows.lines()
            .any(|r| r.starts_with("\"J1\"") && r.ends_with(",DNP"))
    );
    assert!(
        rows.lines()
            .any(|r| r.starts_with("\"R1\"") && r.ends_with(",Fit"))
    );
    assert_eq!(export(&file, "position", &pos).unwrap()["placements"], 1);
    let rows = fs::read_to_string(pos).unwrap();
    assert!(rows.contains("\"R1\"") && !rows.contains("\"J1\""));
    assert_eq!(export(&file, "step", &step).unwrap()["envelopes"], 1);
    let model = fs::read_to_string(step).unwrap();
    assert!(model.contains("ENVELOPE R1") && !model.contains("ENVELOPE J1"));
}

#[test]
fn concave_pad_cam_uses_the_contour_for_each_layer_and_checks_population() {
    let mut file = board();
    file.data["objects"].as_array_mut().unwrap().truncate(4);
    file.data["objects"][3] = json!({"type":"pad","parent":"u","id":"p","number":"1","mount":"smd","layer":"F.Cu","shape":"polygon","x":2_000_000,"y":-6_000_000,"rotation":90,"w":2_000_000,"h":1_000_000,"solder_mask_margin":50000,
      "polygon_nm":[[-1_000_000,-500_000],[1_000_000,-500_000],[1_000_000,-200_000],[100_000,-200_000],[100_000,200_000],[1_000_000,200_000],[1_000_000,500_000],[-1_000_000,500_000]]});
    let dir = tempfile::tempdir().unwrap();
    super::export_rs274x(&file, dir.path()).unwrap();
    export(&file, "drill", dir.path()).unwrap();
    super::verify_plots(&file, dir.path()).unwrap();
    let layer =
        |key: &str| fs::read_to_string(dir.path().join(format!("Board-F_{key}.gbr"))).unwrap();
    for key in ["Cu", "Paste"] {
        let plot = layer(key);
        assert_eq!(plot.matches("G36*").count(), 1);
        assert!(plot.contains("X2200000Y-5900000D01*\nX1800000Y-5900000D01*"));
        assert!(!plot.contains("D03*"));
    }
    let mask = layer("Mask");
    assert!(mask.contains("X2150000Y-5850000D01*"));
    file.data["objects"][2]["dnp"] = true.into();
    assert!(super::verify_plots(&file, dir.path()).is_err());
    let dnp = tempfile::tempdir().unwrap();
    export(&file, "gerber", dnp.path()).unwrap();
    assert!(!dnp.path().join("Board-F_Paste.gbr").exists());
    assert!(dnp.path().join("Board-F_Cu.gbr").exists());
    file.data["objects"][3]["solder_mask_margin"] = json!(-700_000);
    assert!(export(&file, "gerber", tempfile::tempdir().unwrap().path()).is_err());
}
