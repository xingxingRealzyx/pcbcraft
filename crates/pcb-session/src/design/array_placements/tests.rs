use super::{DesignSession, Digest, Sha256, Value, json};
use std::fs;

const METHOD: &str = "board.array_placements";

fn board() -> (tempfile::TempDir, DesignSession) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(dir.path().join("sandbox"));
    let symbol = dir.path().join("Mic.kicad_sym");
    let land = dir.path().join("Mic.kicad_mod");
    let path = dir.path().join("Test.IntLib");
    fs::write(
        &symbol,
        r#"(kicad_symbol_lib (version 20231120)
        (symbol "MIC" (property "Reference" "M") (symbol "MIC_1_1"
        (pin passive line (name "OUT") (number "1"))
        (pin passive line (name "GND") (number "2")))))"#,
    )
    .unwrap();
    fs::write(
        &land,
        r#"(footprint "MIC"
        (pad "1" smd rect (at 1 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask"))
        (pad "2" smd rect (at -1 0) (size 0.5 0.5) (layers "F.Cu" "F.Mask")))"#,
    )
    .unwrap();
    let lib = s
        .request(
            "parts.build",
            json!({"path":path,"library_id":"Fixtures","items":[
                {"part_id":"TEST-MIC","format":"kicad","symbol_path":symbol,"footprint_path":land,
                 "origin":{"library_id":"Array","revision":"1","mpn":"TEST-ONLY"}},
                {"part_id":"R","template_id":"R_0603"}
            ]}),
        )
        .unwrap();
    s.request("parts.install",json!({"path":path,"expected_current":"none","expected_sha256":lib["sha256"],"preview":false})).unwrap();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    for name in ["M3", "M2", "M1", "R1"] {
        let part = if name == "R1" { "R" } else { "TEST-MIC" };
        s.request("parts.place", json!({"part_id":part,"reference":name}))
            .unwrap();
    }
    assert!(
        s.request(METHOD, json!({"part_id":"TEST-MIC"}))
            .unwrap_err()
            .contains("原生 PCB")
    );
    s.request("sheet.to_pcb", json!({})).unwrap();
    s.request("board.set_stackup", json!({"board_thickness_nm":1_200_000}))
        .unwrap();
    for (name, changes) in [
        ("M3", json!({"dnp":true})),
        (
            "M2",
            json!({"x":-1_200_003,"y":8_000_009,"rotation":-90,"layer":"Bottom Layer"}),
        ),
    ] {
        let id = fp(&mut s, name)["id"].clone();
        s.request("object.update", json!({"id":id,"changes":changes}))
            .unwrap();
    }
    (dir, s)
}

fn fp<'a>(s: &'a mut DesignSession, name: &str) -> &'a mut Value {
    s.docs[1].file.data["objects"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|o| o["type"] == "footprint" && o["name"] == name)
        .unwrap()
}

#[test]
fn array_placements_use_verified_origins_on_both_faces() {
    let (_home, mut s) = board();
    let before = s.request("document.get", json!({})).unwrap();
    let out = s.request(METHOD, json!({"part_id":"TEST-MIC"})).unwrap();
    let key = fp(&mut s, "M1")["model_key"].clone();
    let x = fp(&mut s, "M1")["x"].clone();
    let file = &s.docs[1].file;
    let hash = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&file.data).unwrap())
    );
    let audit = s.request("parts.audit", json!({})).unwrap();
    assert_eq!(
        out,
        json!({"format":"pcbcraft.array-placements/1","board_sha256":hash,
        "revision":audit["revision"],"thickness_nm":1_200_000,"library_sha256":audit["library"]["sha256"],
        "library_revision":null,"part_id":"TEST-MIC","mpn":"TEST-ONLY","dnp":["M3"],
        "placements":[{"reference":"M1","model_key":key,"origin_nm":[x,0],"side":"top","rotation_deg":0},
                      {"reference":"M2","model_key":key,"origin_nm":[-1_200_003,8_000_009],"side":"bottom","rotation_deg":270}]})
    );
    assert_eq!(s.request("document.get", json!({})).unwrap(), before);
    assert!(crate::design::desktop::live_read(METHOD));
}

#[test]
fn array_placements_reject_stale_or_incomplete_bindings() {
    let (_home, mut s) = board();
    for (p, msg) in [
        (
            json!({"part_id":"TEST-MIC","expected_revision":0}),
            "修订冲突",
        ),
        (json!({"part_id":"R"}), "MPN"),
        (json!({"part_id":"missing"}), "没有已装"),
        (
            json!({"part_id":"TEST-MIC","model_key":"override"}),
            "仅接受",
        ),
    ] {
        let why = s.request(METHOD, p).unwrap_err();
        assert!(why.contains(msg), "{why}");
    }
    let query = json!({"part_id":"TEST-MIC"});
    let pristine = s.docs[1].file.data.clone();
    for (key, v, msg) in [
        ("name", json!("m1"), "重复位号"),
        ("dnp", json!("false"), "布尔值"),
        ("model_key", json!("fake"), "未绑定"),
        ("rotation", json!(77), "基线"),
    ] {
        fp(&mut s, "M2")[key] = v;
        let why = s.request(METHOD, query.clone()).unwrap_err();
        assert!(why.contains(msg), "{key}: {why}");
        s.docs[1].file.data = pristine.clone();
    }
    s.docs[1]
        .file
        .data
        .as_object_mut()
        .unwrap()
        .remove("board_thickness_nm");
    assert!(
        s.request(METHOD, query.clone())
            .unwrap_err()
            .contains("板厚")
    );
    s.docs[1].file.data = pristine;
    for name in ["M1", "M2"] {
        fp(&mut s, name)["dnp"] = json!(true);
    }
    assert!(s.request(METHOD, query).unwrap_err().contains("没有已装"));
}
