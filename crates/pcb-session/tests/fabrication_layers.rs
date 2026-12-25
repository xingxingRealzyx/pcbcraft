#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn run(session: &mut DesignSession, method: &str, args: Value) -> Value {
    session
        .request(method, args)
        .unwrap_or_else(|e| panic!("{method} {e}"))
}

fn board(n: usize) -> DesignSession {
    let mut s = DesignSession::default();
    if n % 2 == 0 {
        run(
            &mut s,
            "document.new",
            json!({"kind":"pcb","layer_count":n}),
        );
    } else {
        // Odd stacks are legacy documents. The editor no longer creates them,
        // but must still plot their actual layers without inserting copper.
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("legacy.PcbDoc");
        let names: Vec<_> = (0..n).map(|i| layer(i, n)).collect();
        let legacy = json!({"format":"pcbcraft.design","version":1,"kind":"pcb","name":"legacy.PcbDoc",
            "data":{"layers":names,"objects":[]}});
        fs::write(&path, legacy.to_string()).unwrap();
        run(&mut s, "document.open", json!({"path":path}));
    }
    run(
        &mut s,
        "board.outline",
        json!({"w":60_000_000,"h":50_000_000}),
    );
    s
}

fn plot(s: &mut DesignSession, format: &str, path: &Path) -> Value {
    run(s, "board.export", json!({"format":format,"path":path}))
}

fn layer(i: usize, n: usize) -> String {
    if i == 0 {
        "F.Cu".into()
    } else if i + 1 == n {
        "B.Cu".into()
    } else {
        format!("In{i}.Cu")
    }
}

fn with_tracks(n: usize) -> DesignSession {
    let mut s = board(n);
    let mut objects = vec![
        json!({"id":"pth","type":"pad","mount":"thru_hole","shape":"circle","net":"A","x":0,"y":0,"w":1_200_000,"h":1_200_000,"drill":500_000}),
    ];
    for i in 0..n {
        objects.push(json!({"type":"track","id":format!("t{i}"),"layer":layer(i,n),"net":"A","x":0,"y":0,"x2":2_000_000 + i,"y2":0,"width":200_000}));
    }
    run(&mut s, "object.add_many", json!({"objects":objects}));
    s
}

#[test]
fn all_copper_images_and_their_numbers_survive_export_and_release() {
    for n in [1, 2, 3, 4, 64] {
        let mut s = with_tracks(n);
        let temp = tempfile::tempdir().unwrap();
        let dest = temp.path().join("release");
        let preview = run(
            &mut s,
            "board.export",
            json!({"format":"release","preview":true,"block_warnings":false}),
        );
        let manifest = &preview["manifest"];
        assert_eq!(manifest["stackup"]["layer_count"], n);
        assert_eq!(manifest["drill_groups"][0]["last_layer"], n);
        assert_eq!(
            manifest["items"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|r| r["name"].as_str().unwrap().ends_with("_Cu.gbr"))
                .count(),
            n
        );
        let path = temp.path().join("plots.svg");
        plot(&mut s, "svg", &path);
        let svg = fs::read_to_string(path).unwrap();
        for i in 0..n {
            let name = layer(i, n);
            let file = format!("Board-{}.gbr", name.replace('.', "_"));
            let data = preview["plots"][&file].as_str().unwrap();
            let side = if i == 0 {
                "Top"
            } else if i + 1 == n {
                "Bot"
            } else {
                "Inr"
            };
            assert!(data.contains(&format!("%TF.FileFunction,Copper,L{},{side}*%", i + 1)));
            assert!(data.contains("X0Y0D03*"));
            assert!(data.contains(&format!("X{}Y0D01*", 2_000_000 + i)));
            assert_eq!(data.matches("D01*").count(), 1);
            assert!(svg.contains(&format!("id='L{}' data-layer='{name}'", i + 1)));
            assert_eq!(manifest["stackup"]["layers"][i]["name"], name);
        }
        assert_eq!(
            svg.matches("<use href='#land-").count(),
            if n == 1 { 0 } else { n }
        );
        let drill = preview["plots"]["Board-PTH.drl"].as_str().unwrap();
        assert!(drill.contains(&format!("TF.FileFunction,Plated,1,{n},PTH")));
        assert_eq!(preview["ready"], true, "{}", manifest["inspection"]);
        let published = run(
            &mut s,
            "board.export",
            json!({"format":"release","preview":false,"block_warnings":false,"path":dest,"expected_revision":manifest["revision"],"preview_sha256":preview["preview_sha256"]}),
        );
        assert_eq!(manifest, &published["manifest"]);
        for (name, raw) in preview["plots"].as_object().unwrap() {
            assert_eq!(
                fs::read_to_string(dest.join(name)).unwrap(),
                raw.as_str().unwrap()
            );
        }
    }
}

fn add_vias(s: &mut DesignSession, n: usize) {
    let last_inner = layer(n - 2, n);
    run(
        s,
        "object.add_many",
        json!({"objects":[
            {"id":"a","type":"via","net":"A","x":3_000_000,"y":0,"layer":"In1.Cu","end_layer":"F.Cu","via_type":"blind","tented":false},
            {"id":"b","type":"via","net":"A","x":4_000_000,"y":0,"layers":["In1.Cu",last_inner],"via_type":"buried","tented":false},
            {"id":"c","type":"via","net":"A","x":5_000_000,"y":0,"layer":"B.Cu","end_layer":last_inner,"via_type":"micro","tented":false},
            {"id":"d","type":"via","net":"A","x":6_000_000,"y":0,"via_type":"through"}
        ]}),
    );
}

#[test]
fn drill_groups_flash_only_spanned_planes_and_step_uses_actual_depths() {
    for n in [4, 64] {
        let mut s = board(n);
        add_vias(&mut s, n);
        // Connect adjacent vias on their common layer before producing NC files.
        run(
            &mut s,
            "object.add_many",
            json!({"objects":[
                {"type":"track","net":"A","layer":"In1.Cu","x":3_000_000,"y":0,"x2":4_000_000,"y2":0,"width":200_000},
                {"type":"track","net":"A","layer":layer(n - 2, n),"x":4_000_000,"y":0,"x2":5_000_000,"y2":0,"width":200_000},
                {"type":"track","net":"A","layer":"B.Cu","x":5_000_000,"y":0,"x2":6_000_000,"y2":0,"width":200_000}
            ]}),
        );
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("package");
        let drills = plot(&mut s, "drill", &dir);
        assert_eq!(drills["holes"], 4);
        assert_eq!(drills["drill_groups"].as_array().unwrap().len(), 4);
        for (file, role, x) in [
            ("Blind-L1-L2".to_owned(), "1,2,Blind".to_owned(), 3),
            (
                format!("Buried-L2-L{}", n - 1),
                format!("2,{},Buried", n - 1),
                4,
            ),
            (
                format!("Micro-L{}-L{n}", n - 1),
                format!("{},{n},Blind", n - 1),
                5,
            ),
            ("PTH".to_owned(), format!("1,{n},PTH"), 6),
        ] {
            let data = fs::read_to_string(dir.join(format!("Board-{file}.drl"))).unwrap();
            assert!(data.contains(&format!("TF.FileFunction,Plated,{role}")));
            assert!(data.contains(&format!("X{x}.000000Y0.000000")));
            assert_eq!(data.matches("Y0.000000").count(), 1);
        }
        let gbr = tmp.path().join("gerber");
        plot(&mut s, "gerber", &gbr);
        let image = |name: &str| fs::read_to_string(gbr.join(format!("Board-{name}.gbr"))).unwrap();
        for i in 0..n {
            let data = image(&layer(i, n).replace('.', "_"));
            assert_eq!(data.contains("X3000000Y0D03*"), i <= 1);
            assert_eq!(data.contains("X4000000Y0D03*"), i > 0 && i + 1 < n);
            assert_eq!(data.contains("X5000000Y0D03*"), i >= n - 2);
            assert!(data.contains("X6000000Y0D03*"));
        }
        for (side, x) in [("F", 3), ("B", 5)] {
            let mask = image(&format!("{side}_Mask"));
            assert!(mask.contains(&format!("X{x}000000Y0D03*")));
            assert_eq!(mask.matches("D03*").count(), 1);
        }
        let step = tmp.path().join("board.step");
        let result = plot(&mut s, "step", &step);
        assert_eq!(result["board_solids"], 3);
        let raw = fs::read_to_string(step).unwrap();
        assert!(raw.contains("FACETED_BREP('BOARD L1-L2'"));
        assert!(raw.contains(&format!("FACETED_BREP('BOARD L2-L{}'", n - 1)));
        assert!(raw.contains(&format!("FACETED_BREP('BOARD L{}-L{n}'", n - 1)));
    }
}

#[test]
fn kicad_even_stacks_roundtrip_and_odd_stacks_never_get_silently_padded() {
    for n in [1, 2, 3, 4, 64] {
        let mut s = with_tracks(n);
        if n >= 4 {
            add_vias(&mut s, n);
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("board.kicad_pcb");
        if n % 2 == 1 {
            let err = s
                .request("board.export", json!({"format":"kicad","path":path}))
                .unwrap_err();
            assert!(err.contains("偶数铜层"));
            assert!(!path.exists());
            continue;
        }
        plot(&mut s, "kicad", &path);
        let raw = fs::read_to_string(&path).unwrap();
        assert_eq!(raw.matches("(type \"dielectric\")").count(), n - 1);
        let report = pcb_io::kicad::parse(&raw, "board").unwrap();
        let doc = &report.doc;
        let mut reloaded = DesignSession::default();
        run(&mut reloaded, "document.open", json!({"path":path}));
        let profile = run(&mut reloaded, "board.stackup", json!({}));
        assert_eq!(profile["layer_count"], n);
        assert_eq!(
            profile["board_thickness_nm"],
            if n == 64 { 4_800_000 } else { 1_600_000 }
        );
        let snapshot = run(&mut reloaded, "document.get", json!({}));
        let actual_layers = &snapshot["data"]["layers"];
        let actual_drills: Vec<_> = snapshot["data"]["drawing"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["layer"] == "Drills")
            .collect();
        if n >= 4 {
            assert!(actual_drills.iter().any(|o| {
                o["drill_layers"]
                    .as_array()
                    .is_some_and(|l| l.len() == n - 2)
            }));
            assert!(
                snapshot["data"]["objects"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|o| o["via_type"] == "micro")
            );
        }

        for i in 0..n {
            assert_eq!(doc.layers[i].name, layer(i, n));
            assert_eq!(actual_layers[i]["name"], layer(i, n));
            assert_eq!(actual_layers[i]["copper_nm"], 35_000);
            assert_eq!(profile["layers"][i]["name"], layer(i, n));
            assert_eq!(profile["layers"][i]["z_nm"], actual_layers[i]["z_nm"]);
            let id = if i == 0 {
                0
            } else if i + 1 == n {
                2
            } else {
                2 * i + 2
            };
            assert_eq!(usize::from(doc.layers[i].id.0), id);
            assert_eq!(doc.tracks[i].layer, doc.layers[i].id);
        }
        if n >= 4 {
            for via in ["blind", "buried", "micro"] {
                assert!(raw.contains(&format!("(via {via}\n")));
            }
            assert_eq!(doc.vias[1].from, doc.layers[1].id);
            assert_eq!(doc.vias[1].to, doc.layers[n - 2].id);
        }
        if let Some(cli) = std::env::var_os("PCBCRAFT_TEST_KICAD_CLI") {
            let output = std::process::Command::new(cli)
                .args([
                    "pcb",
                    "drc",
                    "--format",
                    "json",
                    "--save-board",
                    "--refill-zones",
                    "--output",
                ])
                .arg(tmp.path().join("drc.json"))
                .arg(&path)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            let reloaded = fs::read_to_string(&path).unwrap();
            let actual = pcb_io::kicad::parse(&reloaded, "board").unwrap();
            assert_eq!(actual.doc.tracks.len(), n);
            assert_eq!(actual.doc.vias.len(), doc.vias.len());
            assert_eq!(reloaded.matches("(type \"copper\")").count(), n);
        }
    }
}

#[test]
fn inner_plane_pours_empty_planes_and_outer_only_lands_remain_distinct() {
    let mut session = board(64);
    run(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"id":"land","type":"pad","mount":"thru_hole","layers":["F.Cu","B.Cu"],"net":"A","shape":"circle",
                "x":4_000_000,"y":0,"w":1_200_000,"h":1_200_000,"drill":500_000},
            {"id":"keepout","type":"keepout","layers":["In1.Cu","In62.Cu"],"x":-4_000_000,"y":0,"w":1_200_000,"h":1_200_000}
        ]}),
    );
    run(
        &mut session,
        "board.pour",
        json!({"net":"A","layer":"In62.Cu"}),
    );
    let temp = tempfile::tempdir().unwrap();
    // This fixture deliberately omits the inner annulus. Inspect the staged
    // plots while the isolated plane prevents a manufacturing release.
    let result = run(
        &mut session,
        "board.export",
        json!({"format":"release","preview":true,"block_warnings":false}),
    );
    assert_eq!(result["ready"], false);
    assert_eq!(result["manifest"]["inspection"]["unconnected_count"], 1);
    assert_eq!(result["manifest"]["stackup"]["layer_count"], 64);
    let image = |key: &str| {
        result["plots"][format!("Board-{key}_Cu.gbr")]
            .as_str()
            .unwrap()
    };
    for key in ["F", "B"] {
        assert!(image(key).contains("X4000000Y0D03*"));
    }
    let empty = image("In61");
    assert!(empty.contains("Copper,L62,Inr"));
    assert!(!empty.contains("D03*") && !empty.contains("G36*"));
    let poured = image("In62");
    assert!(poured.contains("G36*"));
    assert!(!poured.contains("D03*"));
    let pcb = temp.path().join("board.kicad_pcb");
    let error = session
        .request("board.export", json!({"format":"kicad","path":pcb}))
        .unwrap_err();
    assert!(error.contains("局部焊环"));
    assert!(!pcb.exists());
    run(
        &mut session,
        "object.update",
        json!({"id":"land","changes":{"layers":["*.Cu"]}}),
    );
    plot(&mut session, "kicad", &pcb);
    let raw = fs::read_to_string(pcb).unwrap();
    assert!(raw.contains("(layers \"*.Cu\" \"*.Mask\")"));
    assert!(raw.contains("(layers \"In1.Cu\" \"In62.Cu\")"));
}

#[test]
fn stacked_microvias_with_shared_endpoint_are_not_duplicate_through_drills() {
    let mut s = board(4);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"a","type":"via","net":"A","x":0,"y":0,"layer":"F.Cu","end_layer":"In1.Cu","via_type":"micro"},
            {"id":"b","type":"via","net":"A","x":0,"y":0,"layer":"In1.Cu","end_layer":"In2.Cu","via_type":"micro"}
        ]}),
    );
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("drill");
    let result = plot(&mut s, "drill", &dir);
    assert_eq!(result["holes"], 2);
    assert!(dir.join("Board-Micro-L1-L2.drl").exists());
    assert!(dir.join("Board-Micro-L2-L3.drl").exists());
    assert!(!dir.join("Board-PTH.drl").exists());
    assert_eq!(
        plot(&mut s, "step", &temp.path().join("board.step"))["board_solids"],
        3
    );
}

#[test]
fn irregular_copper_depths_and_dielectrics_survive_interchange() {
    let mut s = board(4);
    let layers = json!([
        {"name":"F.Cu","copper_nm":35_000,"z_nm":0},
        {"name":"In1.Cu","role":"ground","copper_nm":17_001,"z_nm":160_000,"er":4.05},
        {"name":"In2.Cu","role":"mixed","copper_nm":18_000,"z_nm":1_310_000,"er":4.2},
        {"name":"B.Cu","copper_nm":35_000,"z_nm":1_600_000,"er":4.45}
    ]);
    run(&mut s, "board.set_stackup", json!({"layers":layers}));
    add_vias(&mut s, 4);
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("custom.kicad_pcb");
    plot(&mut s, "kicad", &path);
    let mut reader = DesignSession::default();
    run(&mut reader, "document.open", json!({"path":path}));
    let profile = run(&mut reader, "board.stackup", json!({}));
    for i in 0..4 {
        for key in ["z_nm", "copper_nm", "name", "er"] {
            if !layers[i][key].is_null() {
                assert_eq!(profile["layers"][i][key], layers[i][key]);
            }
        }
    }
    assert_eq!(profile["layers"][1]["role"], "power");
    assert_eq!(profile["layers"][2]["role"], "mixed");
}

#[test]
fn jlcpcb_maps_each_copper_image_to_its_physical_layer_number() {
    for n in (2..=64).step_by(2) {
        let mut s = with_tracks(n);
        let preview = run(
            &mut s,
            "board.export",
            json!({"format":"release","preview":true,"block_warnings":true,
            "manufacturing":{"profile":"jlcpcb"}}),
        );
        let m = &preview["manifest"];
        assert_eq!(preview["ready"], true, "{n} layers: {}", m["inspection"]);
        let job = &m["manufacturing"];
        assert_eq!(job["geometry"]["valid"], true);
        assert_eq!(job["geometry"]["holes"], 1);
        assert_eq!(job["geometry"]["gerbers"], n + 3);
        let plots = job["plots"].as_array().unwrap();
        for i in 0..n {
            let name = format!("Board-{}.gbr", layer(i, n).replace('.', "_"));
            let archive = if i == 0 {
                "TopCopper.gbr".to_owned()
            } else if i + 1 == n {
                "BottomCopper.gbr".to_owned()
            } else {
                format!("InnerLayer{}.gbr", i + 1)
            };
            let plot = plots.iter().find(|r| r["name"] == name).unwrap();
            assert_eq!(plot["archive_name"], archive);
            let raw = preview["plots"][&name].as_str().unwrap();
            assert!(!raw.contains("%TF."));
            assert!(raw.contains(&format!("X{}Y0D01*", 2_000_000 + i)));
        }
    }
}
