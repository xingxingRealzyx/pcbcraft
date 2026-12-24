#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::{fs, path::Path};

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}

// The exposed pad uses two windows (one concave). The small pad still uses
// its own paste margin. No external library or supplier endpoint is needed.
fn fixture(copper: u8, paste: u8) -> Value {
    json!({
        "dataStr":{"head":{"docType":2,"x":50,"y":60,"c_para":{"pre":"U?","name":"Split"}},
            "shape":[
                "R~40~50~~~20~20~#000~1~0~none",
                "P~show~1~1~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~EP^^1~35~55~0~1^^0^^0",
                "P~show~1~2~70~65~0~p2^^70~65^^M60,65h10~#000^^1~56~65~0~IO^^1~65~65~0~2^^0^^0"
            ]},
        "packageDetail":{"dataStr":{"head":{"docType":4,"x":4000,"y":3000,"c_para":{"package":"EP"}},
            "shape":[
                format!("PAD~RECT~4000~3000~12~8~{copper}~~1~0~~0~p1~0~~Y~0~-393.7008~0.2"),
                format!("PAD~RECT~4010~3000~2~2~{copper}~~2~0~~0~p2~0~~Y~0~-0.1~0.2"),
                format!("SOLIDREGION~{paste}~~M 3995 2997 L 3999 2997 L 3999 2999 L 3997 2999 L 3997 3002 L 3995 3002 Z ~solid~gge1~~~~0"),
                format!("SOLIDREGION~{paste}~~M 4001 2997 L 4005 2997 L 4005 3002 L 4001 3002 Z ~solid~gge2~~~~0")
            ]}}
    })
}

fn windows(layer: &str) -> Value {
    json!([
        {"layer":layer,"points_nm":[[-1_270_000,762_000],[-254_000,762_000],[-254_000,254_000],
            [-762_000,254_000],[-762_000,-508_000],[-1_270_000,-508_000]]},
        {"layer":layer,"points_nm":[[254_000,762_000],[1_270_000,762_000],[1_270_000,-508_000],[254_000,-508_000]]}
    ])
}

fn check_pad(pad: &Value) {
    assert_eq!(pad["paste"], false);
    assert!(pad["solder_paste_margin"].is_null() || pad["solder_paste_margin"] == 0);
    assert_eq!(pad["solder_mask_margin"], 50_800);
}

fn install(s: &mut DesignSession, dir: &Path, mut source: Value, expected: &Value) {
    let input = dir.join("split.json");
    fs::write(&input, source.to_string()).unwrap();
    let preview = run(
        s,
        "parts.import",
        json!({"format":"easyeda","part_id":"Split","symbol_path":input,"preview":true}),
    );
    assert_eq!(&preview["paste_apertures"], expected);
    check_pad(&preview["pads"][0]);
    assert_eq!(preview["pads"][1]["paste"], true);
    assert_eq!(preview["pads"][1]["solder_paste_margin"], -25_400);

    // A pin-compatible variant with ordinary pad openings for ECO replacement.
    let plain = dir.join("plain.json");
    let shapes = source["packageDetail"]["dataStr"]["shape"]
        .as_array_mut()
        .unwrap();
    shapes.truncate(2);
    shapes[0] = json!(shapes[0].as_str().unwrap().replace("-393.7008", "0"));
    fs::write(&plain, source.to_string()).unwrap();
    let library = dir.join("Stencil.IntLib");
    let candidate = run(
        s,
        "parts.build",
        json!({"library_id":"Stencil","path":library,"items":[
            {"part_id":"Split","symbol_path":input,"expected_model_key":preview["model_key"]},
            {"part_id":"Plain","symbol_path":plain}
        ]}),
    );
    fs::remove_file(input).unwrap();
    fs::remove_file(plain).unwrap();
    let native = run(
        s,
        "parts.import",
        json!({"format":"pcbcraft","part_id":"Split","path":library,"preview":true}),
    );
    assert_eq!(native["paste_apertures"], preview["paste_apertures"]);
    assert_eq!(native["pads"], preview["pads"]);
    run(
        s,
        "parts.install",
        json!({"path":library,"preview":false,"expected_sha256":candidate["sha256"],"expected_current":"none"}),
    );
}

fn footprint(doc: &Value) -> &Value {
    let objects = doc["data"]["objects"].as_array().unwrap();
    check_pad(objects.iter().find(|o| o["land_id"] == "1").unwrap());
    objects.iter().find(|o| o["type"] == "footprint").unwrap()
}

fn placed_windows(layer: &str, mirrored: bool) -> Value {
    let mut result = windows(layer);
    if mirrored {
        for region in result.as_array_mut().unwrap() {
            for xy in region["points_nm"].as_array_mut().unwrap() {
                xy[0] = json!(-xy[0].as_i64().unwrap());
            }
        }
    }
    result
}

fn check_plot(dir: &Path, side: &str, mirrored: bool) {
    let read =
        |layer: &str| fs::read_to_string(dir.join(format!("Board-{side}_{layer}.gbr"))).unwrap();
    let paste = read("Paste");
    // Footprint (2, -1) mm, rotated 90 degrees. Check each closed contour,
    // including the inset corner of the first window and the gap between them.
    assert_eq!(paste.matches("G36*").count(), 2, "{paste}");
    if mirrored {
        assert!(
            paste.contains(concat!(
                "G36*\nX1238000Y270000D02*\nX1238000Y-746000D01*\n",
                "X1746000Y-746000D01*\nX1746000Y-238000D01*\n",
                "X2508000Y-238000D01*\nX2508000Y270000D01*\n",
                "X1238000Y270000D01*\nG37*"
            )),
            "{paste}"
        );
        assert!(
            paste.contains(concat!(
                "G36*\nX1238000Y-1254000D02*\nX1238000Y-2270000D01*\n",
                "X2508000Y-2270000D01*\nX2508000Y-1254000D01*\n",
                "X1238000Y-1254000D01*\nG37*"
            )),
            "{paste}"
        );
    } else {
        assert!(
            paste.contains(concat!(
                "G36*\nX1238000Y-2270000D02*\nX1238000Y-1254000D01*\n",
                "X1746000Y-1254000D01*\nX1746000Y-1762000D01*\n",
                "X2508000Y-1762000D01*\nX2508000Y-2270000D01*\n",
                "X1238000Y-2270000D01*\nG37*"
            )),
            "{paste}"
        );
        assert!(
            paste.contains(concat!(
                "G36*\nX1238000Y-746000D02*\nX1238000Y270000D01*\n",
                "X2508000Y270000D01*\nX2508000Y-746000D01*\n",
                "X1238000Y-746000D01*\nG37*"
            )),
            "{paste}"
        );
    }
    let second = if mirrored {
        "X2000000Y-3540000D03*"
    } else {
        "X2000000Y1540000D03*"
    };
    assert_eq!(paste.matches("D03*").count(), 1, "{paste}");
    assert!(paste.contains("R,0.457200X0.457200*%"));
    assert!(paste.contains(second));
    let other = if side == "F" { "B" } else { "F" };
    let opposite = dir.join(format!("Board-{other}_Paste.gbr"));
    if opposite.exists() {
        let blank = fs::read_to_string(opposite).unwrap();
        assert!(!blank.contains("G36*") && !blank.contains("D03*"));
    }
    for layer in ["Cu", "Mask"] {
        let plot = read(layer);
        assert_eq!(plot.matches("D03*").count(), 2);
        assert!(plot.contains("X2000000Y-1000000D03*"));
        assert!(plot.contains(second));
        assert!(!plot.contains("G36*"));
    }
}

fn check_side(s: &mut DesignSession, output: &Path, side: &str, mirrored: bool) {
    let doc = run(s, "document.get", json!({}));
    assert_eq!(
        footprint(&doc)["paste_apertures"],
        placed_windows(&format!("{side}.Paste"), mirrored)
    );
    let audit = run(s, "parts.audit", json!({}));
    assert_eq!(audit["counts"]["baseline"], 1, "{audit}");
    run(s, "board.export", json!({"format":"gerber","path":output}));
    check_plot(output, side, mirrored);
}

#[test]
fn split_windows_survive_library_board_and_rotated_gerber_round_trip() {
    for (copper, paste, side) in [(1, 5, "F"), (2, 6, "B")] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let session = || DesignSession::with_library_home(dir.join("sandbox"));
        let mut s = session();
        let expected = windows(&format!("{side}.Paste"));
        install(&mut s, dir, fixture(copper, paste), &expected);
        run(&mut s, "document.new", json!({"kind":"sch"}));
        run(
            &mut s,
            "parts.place",
            json!({"part_id":"Split","reference":"U1"}),
        );
        run(&mut s, "sheet.to_pcb", json!({}));
        let pcb = run(&mut s, "document.get", json!({}));
        let fp = footprint(&pcb);
        assert_eq!(fp["paste_apertures"], expected);
        run(
            &mut s,
            "object.update",
            json!({"id":fp["id"],"changes":{"x":2_000_000,"y":-1_000_000,"rotation":90}}),
        );
        run(
            &mut s,
            "board.outline",
            json!({"w":20_000_000,"h":20_000_000}),
        );
        let path = dir.join("split.PcbDoc");
        run(&mut s, "document.save_as", json!({"path":path}));

        let mut reopened = session();
        run(&mut reopened, "document.open", json!({"path":path}));
        check_side(&mut reopened, &dir.join("plots"), side, false);
        let opposite = if side == "F" { "B" } else { "F" };
        for (layer, active, name) in [
            ("Bottom Layer", opposite, "flipped"),
            ("Top Layer", side, "restored"),
        ] {
            run(
                &mut reopened,
                "object.update",
                json!({"id":fp["id"],"changes":{"layer":layer}}),
            );
            check_side(&mut reopened, &dir.join(name), active, name == "flipped");
        }

        // Deleting just the independent windows must invalidate the instance.
        let mut file: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        let altered = file["data"]["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["type"] == "footprint")
            .unwrap();
        altered.as_object_mut().unwrap().remove("paste_apertures");
        let copy = dir.join("altered.PcbDoc");
        fs::write(&copy, file.to_string()).unwrap();
        let mut edited = session();
        run(&mut edited, "document.open", json!({"path":copy}));
        let audit = run(&mut edited, "parts.audit", json!({}));
        assert_eq!(audit["counts"]["changed"], 1);
        assert_eq!(audit["items"][0]["origin"]["reason"], "instance_mismatch");
        let release = run(
            &mut edited,
            "board.export",
            json!({"format":"release","preview":true,"block_warnings":false}),
        );
        assert_eq!(release["ready"], false);
        assert!(release["parts_error"].is_string());
    }
}

#[test]
fn eco_replaces_windows_on_an_already_flipped_footprint() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(dir.path().join("sandbox"));
    install(&mut s, dir.path(), fixture(1, 5), &windows("F.Paste"));
    run(&mut s, "document.new", json!({"kind":"sch"}));
    run(
        &mut s,
        "parts.place",
        json!({"part_id":"Split","reference":"U1"}),
    );
    let sheet = run(&mut s, "document.get", json!({}));
    run(&mut s, "sheet.to_pcb", json!({}));
    let pcb = run(&mut s, "document.get", json!({}));
    let id = &footprint(&pcb)["id"];
    run(
        &mut s,
        "object.update",
        json!({"id":id,"changes":{"layer":"Bottom Layer","rotation":90}}),
    );

    let params = json!({"document_id":sheet["id"],"board_id":pcb["id"]});
    for part in ["Plain", "Split"] {
        let mut bind = json!({"document_id":sheet["id"],"id":sheet["data"]["objects"][0]["id"],
            "part_id":part,"preview":true});
        let preview = run(&mut s, "parts.bind", bind.clone());
        bind["preview"] = json!(false);
        bind["expected_revision"] = preview["revision"].clone();
        run(&mut s, "parts.bind", bind);
        let change = run(&mut s, "sheet.eco", params.clone());
        let mut apply = params.clone();
        apply["expected_revision"] = change["sheet_revision"].clone();
        apply["board_revision"] = change["board_revision"].clone();
        run(&mut s, "sheet.apply_eco", apply);
        let board = run(&mut s, "document.get", json!({}));
        let fp = board["data"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["id"] == *id)
            .unwrap();
        assert_eq!(fp["layer"], "Bottom Layer");
        assert_eq!(fp["rotation"], 90);
        if part == "Plain" {
            assert!(fp.get("paste_apertures").is_none());
        } else {
            assert_eq!(fp["paste_apertures"], placed_windows("B.Paste", true));
        }
        let audit = run(&mut s, "parts.audit", json!({}));
        assert_eq!(audit["counts"]["baseline"], 1, "{audit}");
        assert_eq!(
            run(&mut s, "sheet.eco", params.clone())["changes"],
            json!([])
        );
    }
}
