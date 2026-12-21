//! Exercises only native data and small library fixtures. No installation,
//! system footprint path or external command is required.
use super::*;
use std::fs;

fn sheet() -> (tempfile::TempDir, DesignSession) {
    let (dir, mut s) = fixture();
    s.request("document.new", json!({"kind":"sch","name":"Native"}))
        .unwrap();
    (dir, s)
}
fn get(s: &mut DesignSession) -> Value {
    s.request("document.get", json!({})).unwrap()
}

#[test]
fn builtins_have_sealed_symbol_and_land_geometry() {
    let (_home, mut s) = fixture();
    let result = s
        .request("parts.list", json!({"query":"stm32f405"}))
        .unwrap();
    assert_eq!(result["total"], 1);
    assert_eq!(result["items"][0]["part_id"], "STM32F405RGT6");
    let mcu = s
        .request("parts.inspect", json!({"part_id":"STM32F405RGT6"}))
        .unwrap();
    assert_eq!(mcu["pins"][19]["name"], "PA4");
    assert_eq!(mcu["pins"][63]["name"], "VDD");
    assert_eq!(mcu["pads"][0]["xy_mm"], json!([-5.675, 3.75]));
    assert_eq!(mcu["pads"][63]["xy_mm"], json!([-3.75, 5.675]));

    let mut ids = BTreeSet::new();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    for part in catalog::all() {
        assert!(ids.insert(&part.id));
        let added = s
            .request("parts.place", json!({"part_id":part.id}))
            .unwrap();
        let components = &added["documents"][0]["data"]["objects"];
        let revision = &added["documents"][0]["revision"];
        let obj = components.as_array().unwrap().last().unwrap();
        assert_eq!(obj["component_id"], part.id);
        let check = s
            .request(
                "component.validate",
                json!({"instance_id":obj["id"],"expected_revision":revision}),
            )
            .unwrap();
        assert_eq!(check["facet_status"]["symbol"], "ready", "{check}");
        assert_eq!(check["facet_status"]["land"], "ready", "{check}");
    }
    let board = s.request("sheet.to_pcb", json!({})).unwrap();
    assert!(s.request("parts.audit", json!({})).unwrap()["part_lock"].is_object());
    let board = &board["documents"][1]["data"];
    let fps = rows(board, "objects")
        .filter(|o| o["type"] == "footprint")
        .count();
    assert_eq!(fps, ids.len());
    let slots: Vec<_> = rows(board, "objects")
        .filter(|o| o["number"] == "SH")
        .collect();
    assert_eq!(slots.len(), 4);
    assert!(slots.iter().all(|slot| slot["paste"] == true));
    assert_eq!(slots[0]["drill_x"], 600_000);
    assert_eq!(slots[0]["drill_y"], 1_700_000);
    assert_eq!(slots[1]["drill_y"], 1_400_000);
    assert_eq!(
        rows(board, "objects")
            .filter(|o| o["mount"] == "np_thru_hole" && o["net"] == "")
            .count(),
        2
    );
}

#[test]
fn placement_is_atomic_and_autonumbers() {
    let (_home, mut s) = sheet();
    s.request(
        "parts.place",
        json!({"part_id":"R_0603","x":0,"y":0,"value":"4k7"}),
    )
    .unwrap();
    let before = get(&mut s);
    let r = &before["data"]["objects"][0];
    assert_eq!(r["name"], "R1");
    assert_eq!(r["symbol_kind"], "resistor");
    assert_eq!(r["pins"][0]["x"], -5_080_000);
    assert_eq!(r["pins"][0]["y"], 0);
    for args in [
        json!({"part_id":"R_0603","reference":"R1"}),
        json!({"part_id":"R_0603","expected_revision":0}),
        json!({"part_id":"R_0603","y":"no"}),
        json!({"part_id":"missing"}),
    ] {
        assert!(s.request("parts.place", args).is_err());
    }
    assert_eq!(get(&mut s), before);
    s.request("parts.place", json!({"part_id":"R_0603"}))
        .unwrap();
    let after = get(&mut s);
    let r2 = &after["data"]["objects"][1];
    assert_eq!(r2["name"], "R2");
    assert!(r2["x"].as_i64().unwrap() > 10_160_000);
    assert_eq!(after["data"]["models"].as_object().unwrap().len(), 1);
    s.request("document.undo", json!({})).unwrap();
    assert_eq!(get(&mut s)["data"], before["data"]);
}

#[test]
fn imports_are_standalone_and_keep_repeated_contacts_and_nonplated_holes() {
    let dir = tempfile::tempdir().unwrap();
    let symbol = dir.path().join("Test.kicad_sym");
    let footprint = dir.path().join("Test.kicad_mod");
    let native = dir.path().join("Standalone.SchDoc");
    fs::write(
        &symbol,
        r#"(kicad_symbol_lib (version 20231120)
        (symbol "Push" (property "Reference" "SW") (symbol "Push_1_1"
           (pin passive line (name "A") (number "1"))
           (pin passive line (name "B") (number "2"))))
        (symbol "PushAlt" (extends "Push") (property "Reference" "SW")))"#,
    )
    .unwrap();
    fs::write(&footprint,r#"(footprint "Button" (solder_mask_margin 0.05)
       (pad "B" smd rect (at -1 3 90) (size 1.2 1.4) (layers "B.Cu" "B.Mask") (solder_mask_margin -0.02))
       (pad "A" thru_hole oval (at 1 3) (size 1.0 2.1) (drill oval 0.6 1.7) (layers "*.Cu" "*.Mask" "F.Paste"))
       (pad "A" smd roundrect (at 2 3) (size 0.8 1) (layers "F.Cu" "F.Mask") (roundrect_rratio 0.25))
       (pad "" np_thru_hole circle (at 4 -2) (size 0.6 0.6) (drill 0.6) (layers "*.Cu" "*.Mask")))"#).unwrap();
    let (home, mut s) = sheet();
    let v = get(&mut s);
    let mut args = json!({"symbol_path":symbol,"footprint_path":footprint,"preview":true});
    let names = s.request("parts.import", args.clone()).unwrap();
    assert_eq!(names["symbol_names"], json!(["Push", "PushAlt"]));
    args["symbol_name"] = json!("PushAlt");
    let unmapped = s.request("parts.import", args.clone()).unwrap();
    assert!(unmapped["mapping_error"].is_string());
    for bad in [
        json!({}),
        json!({"1":"A","2":"A"}),
        json!({"1":"B","2":"A","3":"X"}),
    ] {
        args["mapping"] = bad;
        assert!(s.request("parts.import", args.clone()).unwrap()["mapping_error"].is_string());
    }
    args["mapping"] = json!({"1":"A","2":"B"});
    args["preview"] = true.into();
    let preview = s.request("parts.import", args.clone()).unwrap();
    assert_eq!(get(&mut s), v);
    assert_eq!(preview["pin_pad_map"].as_array().unwrap().len(), 3);
    args["preview"] = false.into();
    args["preview_id"] = json!("custom:stale");
    assert!(s.request("parts.import", args.clone()).is_err());
    args["part_id"] = json!("Switch");
    let path = dir.path().join("Switch.IntLib");
    let saved = s
        .request(
            "parts.build",
            json!({"path":path,"library_id":"Switches","items":[args]}),
        )
        .unwrap();
    assert_eq!(get(&mut s), v);
    assert!(
        s.request("parts.place", json!({"part_id":"Switch"}))
            .is_err()
    );
    let prior = s
        .request("parts.install", json!({"path":path,"preview":true}))
        .unwrap();
    s.request("parts.install",json!({"path":path,"preview":false,"expected_current":prior["current_sha256"],"expected_sha256":saved["sha256"]})).unwrap();
    s.request("document.save_as", json!({"path":native}))
        .unwrap();
    fs::remove_file(symbol).unwrap();
    fs::remove_file(footprint).unwrap();
    let mut reopened = DesignSession::with_library_home(home.path().to_owned());
    reopened
        .request("document.open", json!({"path":native}))
        .unwrap();
    let id = "Switch";
    let restored = reopened
        .request("parts.inspect", json!({"part_id":id}))
        .unwrap();
    assert_eq!(restored["pads"], preview["pads"]);
    reopened
        .request("parts.place", json!({"part_id":id}))
        .unwrap();
    assert_eq!(get(&mut reopened)["data"]["objects"][0]["name"], "SW1");
    reopened.request("sheet.to_pcb", json!({})).unwrap();
    let board = get(&mut reopened);
    let pads: Vec<_> = rows(&board["data"], "objects")
        .filter(|o| o["type"] == "pad")
        .collect();
    assert_eq!(pads[0]["y"], -3_000_000);
    assert_eq!(pads[0]["rotation"], 90);
    assert_eq!(pads[0]["layer"], "Bottom Layer");
    assert_eq!(pads[0]["paste"], false);
    assert_eq!(pads[1]["paste"], true);
    assert_eq!(pads[0]["solder_mask_margin"], -20_000);
    assert_eq!(pads[1]["solder_mask_margin"], 50_000);
    assert_eq!(pads[2]["roundrect_rratio"], 250_000);
    assert_eq!(pads[0]["net"], "Net-SW1-2");
    assert_eq!(pads[1]["net"], "Net-SW1-1");
    assert_eq!(pads[1]["net"], pads[2]["net"]);
    assert_eq!(pads[2]["number"], "A");
    assert_ne!(pads[1]["land_id"], pads[2]["land_id"]);
    assert_eq!(pads[3]["net"], "");
}

#[test]
fn custom_pads_and_invalid_libraries_fail_before_mutation() {
    let dir = tempfile::tempdir().unwrap();
    let fp = dir.path().join("Custom.kicad_mod");
    let (_home, mut s) = sheet();
    let before = get(&mut s);
    for bad in [
        r#"(footprint "x" (pad "A" smd custom (at 2 2) (size 1 1) (layers "F.Cu")))"#,
        r#"(footprint "x" (pad "B" thru_hole oval (at 0 0) (size 1 2) (drill oval 2 5) (layers "*.Cu")))"#,
        r#"(footprint "x" (pad "A" smd rect (at 1 1) (size NaN 1) (layers "F.Cu")))"#,
        r#"(footprint "x" (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu" "F.Paste") (solder_paste_margin_ratio -0.1)))"#,
        r#"(footprint "x" (fp_rect (layer "F.Cu")) (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu")))"#,
        "(footprint bad",
    ] {
        fs::write(&fp, bad).unwrap();
        assert!(
            s.request("parts.import", json!({"footprint_path":fp,"preview":true}))
                .is_err()
        );
    }
    assert_eq!(get(&mut s), before);
}

#[test]
fn candidate_and_document_models_are_not_placement_authority() {
    let temp = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(temp.path().to_owned());
    let path = temp.path().join("Candidate.IntLib");
    let item = json!({"part_id":"R_0603","template_id":"R_0603"});
    let args = json!({"items":[item],"library_id":"Draft","path":path});
    s.request("parts.build", args.clone()).unwrap();
    assert!(s.request("parts.build", args).is_err());
    assert_eq!(s.request("parts.list", json!({})).unwrap()["total"], 0);
    let lib = s.request("document.open", json!({"path":path})).unwrap()["active"].clone();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    let before = get(&mut s);
    for (m, p) in [
        ("parts.place", json!({"part_id":"R_0603"})),
        ("parts.inspect", json!({"part_id":"R_0603"})),
        (
            "sheet.place_component",
            json!({"library_id":lib,"component_id":"R_0603","reference":"R1","x":0,"y":0}),
        ),
        (
            "object.add",
            json!({"object":{"type":"component","x":0,"y":0}}),
        ),
        (
            "object.add_many",
            json!({"objects":[{"type":"text","x":0,"y":0},{"type":"component","x":0,"y":0}]}),
        ),
    ] {
        assert!(s.request(m, p).is_err(), "{m}");
    }
    assert_eq!(get(&mut s), before);
    let (_home, mut other) = sheet();
    other
        .request("parts.place", json!({"part_id":"R_0603"}))
        .unwrap();
    let original = get(&mut other);
    s.request(
        "document.recover_copy",
        json!({"kind":"sch","name":"Old","data":original["data"]}),
    )
    .unwrap();
    assert!(s.request("parts.audit", json!({})).unwrap()["part_lock"].is_null());
    assert!(s.request("sheet.to_pcb", json!({})).is_err());
    s.request(
        "document.clipboard_copy",
        json!({"ids":[original["data"]["objects"][0]["id"]]}),
    )
    .unwrap();
    assert!(s.request("document.clipboard_paste", json!({})).is_err());
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    assert!(
        s.request(
            "object.add",
            json!({"object":{"type":"footprint","x":0,"y":0}})
        )
        .is_err()
    );
}

#[test]
fn auditing_detects_changed_pad_pin_and_cached_model_but_allows_movement() {
    let (_home, mut s) = sheet();
    let details = s
        .request("parts.inspect", json!({"part_id":"R_0603"}))
        .unwrap();
    let key = details["model_key"].as_str().unwrap();
    assert!(
        s.request(
            "parts.place",
            json!({"part_id":"R_0603","expected_model_key":"stale"})
        )
        .is_err()
    );
    s.request(
        "parts.place",
        json!({"part_id":"R_0603","expected_model_key":key}),
    )
    .unwrap();
    let audit = |s: &mut DesignSession| s.request("parts.audit", json!({})).unwrap();
    let lock = audit(&mut s)["part_lock"].clone();
    assert!(lock.is_object());
    let original = s.docs[0].file.data.clone();
    s.docs[0].file.data["objects"][0]["pins"][0]["x"] = json!(0);
    assert_eq!(
        audit(&mut s)["items"][0]["origin"]["reason"],
        "instance_mismatch"
    );
    assert!(s.request("sheet.to_pcb", json!({})).is_err());
    s.docs[0].file.data = original.clone();
    s.docs[0].file.data["models"][key]["manifest"]["name"] = json!("Fake");
    assert_eq!(
        audit(&mut s)["items"][0]["origin"]["reason"],
        "model_key_mismatch"
    );
    s.docs[0].file.data = original;
    s.request("sheet.to_pcb", json!({})).unwrap();
    let id = s.docs[1].file.data["objects"][0]["id"].clone();
    s.request(
        "object.update",
        json!({"id":id,"changes":{"x":100,"rotation":90}}),
    )
    .unwrap();
    assert_eq!(audit(&mut s)["part_lock"], lock);
    let pad = s.docs[1].file.data["objects"][1]["id"].clone();
    assert!(
        s.request("object.update", json!({"id":pad,"changes":{"w":100}}))
            .is_err()
    );
    assert!(s.request("object.remove", json!({"id":pad})).is_err());
    assert!(
        s.request("object.remove_many", json!({"ids":[pad]}))
            .is_err()
    );
    s.docs[1].file.data["objects"][1]["plated"] = json!(true);
    assert_eq!(audit(&mut s)["counts"]["changed"], 1);
    s.docs[1].file.data["objects"][1]
        .as_object_mut()
        .unwrap()
        .remove("plated");
    assert_eq!(audit(&mut s)["part_lock"], lock);
    s.docs[1].file.data["objects"][1]["w"] = json!(100);
    assert_eq!(audit(&mut s)["counts"]["changed"], 1);
    let out = s
        .request(
            "board.export",
            json!({"format":"release","block_warnings":true,"preview":true}),
        )
        .unwrap();
    assert_eq!(out["ready"], false);
    assert!(out["parts_error"].is_string());
    s.request("object.remove_many", json!({"ids":[id, pad]}))
        .unwrap();
    assert_eq!(audit(&mut s)["total"], 0);
}

#[test]
fn native_candidate_can_be_authored_before_the_first_release() {
    let home = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(home.path().to_owned());
    let part = home.path().join("Test.PcbPart");
    let lib = home.path().join("Test.IntLib");
    let output = home.path().join("Export.PcbPart");
    let items = json!([{"part_id":"Test","template_id":"R_0603"}]);
    let single = s
        .request(
            "parts.build",
            json!({"library_id":"Test","items":items,"path":part}),
        )
        .unwrap();
    assert_eq!(single["format"], "pcbcraft.part/1");
    let result=s.request("parts.build",json!({"library_id":"Test","path":lib,"items":[{"part_id":"Test","format":"pcbcraft","path":part}]})).unwrap();
    assert!(
        s.request("parts.export", json!({"part_id":"Test","path":output}))
            .is_err()
    );
    s.request("parts.install",json!({"path":lib,"preview":false,"expected_current":"none","expected_sha256":result["sha256"]})).unwrap();
    let receipt = s
        .request("parts.export", json!({"part_id":"Test","path":output}))
        .unwrap();
    assert_eq!(receipt["part_id"], "Test");
    let data = s
        .request("parts.inspect", json!({"part_id":"Test"}))
        .unwrap();
    assert_eq!(data["origin"]["source_format"], "pcbcraft");
    assert_eq!(
        data["origin"]["facets"]["land"]["source_sha256"],
        single["sha256"]
    );
}

fn easyeda_component() -> Value {
    json!({
        "dataStr":{"head":{"docType":2,"x":50,"y":60,"c_para":{"pre":"R?","name":"贴片 10kΩ"}},
            "shape":[
                "R~40~50~~~20~20~#000~1~0~none",
                "P~show~1~1~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~A^^1~35~55~0~1^^0^^0",
                "P~show~1~2~70~65~0~p2^^70~65^^M60,65h10~#000^^1~56~65~0~B^^1~65~65~0~2^^0^^0"
            ]},
        "packageDetail":{"dataStr":{"head":{"docType":4,"x":4000,"y":3000,"c_para":{"package":"R0603"}},
            "shape":["PAD~RECT~3997~3000~2~3~1~~1~0~~0~p1~0~~Y~0",
                     "PAD~RECT~4003~3000~2~3~1~~2~0~~0~p2~0~~Y~0"]}}
    })
}

#[test]
fn shared_category_round_trip_and_search() {
    let temp = tempfile::tempdir().unwrap();
    let source = temp.path().join("part.json");
    let single = temp.path().join("C123.PcbPart");
    let lib = temp.path().join("Shared.IntLib");
    fs::write(&source, easyeda_component().to_string()).unwrap();
    let mut s = DesignSession::with_library_home(temp.path().join("sandbox"));
    let folder = "无源元件/电阻/Chip Resistors";
    let fields = json!({"library_id":"Shared","revision":"1","manufacturer":"测试厂 ACME",
        "mpn":"ZX-47","category":folder,"lcsc":"C25804",
        "assembly":{"mount":"smt","center_mm":[0.1,0.2],"rotation_offset_deg":-90,"polarity_pad":"1"}});
    let mut spec =
        json!({"part_id":"C123","format":"easyeda","symbol_path":source,"origin":fields});
    let mut preview = spec.clone();
    preview["preview"] = json!(true);
    let fresh = s.request("parts.import", preview).unwrap();
    spec["expected_model_key"] = fresh["model_key"].clone();
    s.request(
        "parts.build",
        json!({"path":single,"library_id":"Shared","items":[spec]}),
    )
    .unwrap();
    let mut sibling = spec.clone();
    sibling["part_id"] = json!("C124");
    sibling["origin"]["category"] = json!("无源元件/电阻阵列");
    sibling
        .as_object_mut()
        .unwrap()
        .remove("expected_model_key");
    let built = s
        .request(
            "parts.build",
            json!({"path":lib,"library_id":"Shared","items":[
                {"part_id":"C123","format":"pcbcraft","path":single},sibling,
                {"part_id":"Legacy","template_id":"R_0603"}
            ]}),
        )
        .unwrap();
    fs::remove_file(&source).unwrap();
    fs::remove_file(&single).unwrap();
    let reread = s
        .request(
            "parts.import",
            json!({"part_id":"C123","format":"pcbcraft","path":lib,"preview":true}),
        )
        .unwrap();
    s.request("parts.install",json!({"path":lib,"preview":false,"expected_current":"none","expected_sha256":built["sha256"]})).unwrap();
    let inspected = s
        .request("parts.inspect", json!({"part_id":"C123"}))
        .unwrap();
    let found = s
        .request(
            "parts.list",
            json!({"category":"无源元件/电阻","query":" 电阻　0603  10K acme zx-47 贴片 c25804 "}),
        )
        .unwrap();
    assert_eq!(found["total"], 1);
    let row = &found["items"][0];
    for view in [row, &fresh, &reread, &inspected, &inspected["origin"]] {
        assert_eq!(view["part_id"], "C123");
        assert_eq!(view["assembly"], fields["assembly"]);
        for key in CATALOG_FIELDS {
            assert_eq!(view[key], fields[key], "{key} in {view}");
        }
    }
    verify_assembly_binding(&mut s, &fields);
    for (params, count) in [
        (json!({}), 3),
        (json!({"category":"无源元件"}), 2),
        (json!({"category":folder}), 1),
        (json!({"category":"无源元件/电阻/chip resistors"}), 1),
        (json!({"category":"无源元件/电"}), 0),
        (json!({"category":"无源元件/电阻","query":"C124"}), 0),
        (json!({"query":"c123 10kΩ missing"}), 0),
        (json!({"query":"Legacy 0603"}), 1),
    ] {
        assert_eq!(
            s.request("parts.list", params.clone()).unwrap()["total"],
            count,
            "{params}"
        );
    }
}

#[test]
fn lcsc_placement_requires_the_published_source_and_an_intact_board_instance() {
    let home = tempfile::tempdir().unwrap();
    let source = home.path().join("C123.json");
    let single = home.path().join("C123.PcbPart");
    let lib = home.path().join("Shared.IntLib");
    let raw = easyeda_component();
    fs::write(&source, raw.to_string()).unwrap();
    let spec = |id, supplier| {
        json!({"part_id":id,"format":"easyeda","symbol_path":source,
            "origin":{"library_id":supplier,"revision":"r2","lcsc":"C123"}})
    };
    let mut imported = builder::candidate(&spec("P1", "LCSC")).unwrap();
    // Preserve the original importer receipt through a reviewed revision.
    imported["manifest"]["facets"]["land"]["source"]["provenance"] =
        json!("EasyEDA Standard JSON + drawing revision");
    native::export(&json!({"path":single,"part_id":"P1"}), &imported).unwrap();
    let built = builder::build(&json!({
        "library_id":"Shared","path":lib,
        "items":[{"part_id":"P1","format":"pcbcraft","path":single},
                 spec("P2", "Independent")]
    }))
    .unwrap();
    let mut s = DesignSession::with_library_home(home.path().join("sandbox"));
    s.request(
        "parts.install",
        json!({"path":lib,"preview":false,
        "expected_current":"none","expected_sha256":built["sha256"]}),
    )
    .unwrap();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    s.request("parts.place", json!({"part_id":"P1"})).unwrap();
    s.request("parts.place", json!({"part_id":"P2"})).unwrap();
    s.request("sheet.to_pcb", json!({})).unwrap();
    let data = &s.docs[1].file.data;
    assert!(require(&s, "pcb", data).unwrap().is_empty());

    // A test receipt for the same sealed bytes. Both have an LCSC code,
    // but only the first part has a matching LCSC import record.
    let mut published = library(&s, false).unwrap();
    published["managed_by"] = json!("github");
    published["repository"] = json!(github::REPOSITORY);
    published["commit"] = json!("a".repeat(40));
    let sources = |data| {
        let audit = origin::audit("pcb", 0, data, &published).unwrap();
        provenance::lcsc_sources(data, &audit)
    };
    let fp = &data["objects"][0];
    let id = fp["id"].as_str().unwrap();
    let key = fp["model_key"].as_str().unwrap();
    let verified = sources(data);
    assert_eq!(verified.len(), 1);
    assert_eq!(verified[id]["lcsc"], "C123");
    assert_eq!(verified[id]["source_revision"], "r2");
    assert_eq!(verified[id]["source_sha256"], digest(&raw));
    assert_eq!(verified[id]["library_sha256"], built["sha256"]);
    assert_eq!(verified[id]["commit"], published["commit"]);
    assert_eq!(verified[id]["model_key"], key);

    let mut edited = data.clone();
    edited["objects"][1]["w"] = json!(1);
    assert!(sources(&edited).is_empty());
    let mut edited = data.clone();
    edited["objects"][0]["value"] = json!("changed");
    assert!(sources(&edited).is_empty());
    let mut edited = data.clone();
    edited["models"][key]["manifest"]["part"]["origin"]["lcsc"] = json!("C321");
    assert!(sources(&edited).is_empty());
}

#[test]
fn shared_category_requires_relative_folder_segments() {
    for category in [
        json!(null),
        json!(32),
        json!(""),
        json!("/器件"),
        json!("器件/"),
        json!("器件//电阻"),
        json!("器件/../电阻"),
        json!("器件/./电阻"),
        json!("器件/ 电阻"),
        json!("C:/Parts"),
        json!("器件\\电阻"),
        json!("器件\n电阻"),
        json!("a".repeat(1025)),
    ] {
        let params = json!({"origin":{"library_id":"Test","revision":"1","category":category}});
        assert!(origin::declaration(&params).is_err(), "{category}");
        assert!(
            list(&json!({"bundles":[]}), &json!({"category":category})).is_err(),
            "{category}"
        );
    }
}

#[test]
fn assembly_authority_cannot_be_supplied_by_an_invalid_source() {
    for declaration in [
        json!({"lcsc": "25804"}),
        json!({"lcsc":"C1 C2"}),
        json!({"lcsc":"C"}),
        json!({"assembly":{"center_mm":[0]}}),
        json!({"assembly":{"rotation_offset_deg":1.0001}}),
        json!({"assembly":{"mount":"override"}}),
    ] {
        let mut fields = json!({"library_id":"Parts","revision":"1"});
        fields
            .as_object_mut()
            .unwrap()
            .extend(declaration.as_object().unwrap().clone());
        assert!(origin::declaration(&json!({"origin":fields})).is_err());
    }
    let land = json!({"pads":[{"id":"anode","mount":"smd"},{"id":"blind","mount":"np_thru_hole"}]});
    let verify = |id| origin::check_polarity(&json!({"assembly":{"polarity_pad":id}}), &land);
    assert!(verify("anode").is_ok());
    assert!(verify("absent").is_err());
    assert!(verify("blind").is_err());
}

fn verify_assembly_binding(s: &mut DesignSession, fields: &Value) {
    s.request("document.new", json!({"kind":"sch","name":"Shared"}))
        .unwrap();
    s.request("parts.place", json!({"part_id":"C123","reference":"R1"}))
        .unwrap();
    s.request("sheet.to_pcb", json!({})).unwrap();
    let origin = &s.request("parts.audit", json!({})).unwrap()["items"][0]["origin"];
    assert_eq!(origin["baseline"], true);
    assert_eq!(origin["lcsc"], fields["lcsc"]);
    assert_eq!(origin["assembly"], fields["assembly"]);
    s.request("object.add",json!({"object":{"type":"outline","id":"outline","x":0,"y":0,"w":20_000_000,"h":20_000_000}})).unwrap();
    let preview = |s: &mut DesignSession| {
        s.request("board.export",json!({"format":"release","preview":true,"block_warnings":false,"manufacturing":{"profile":"jlcpcb","assembly":{"require_lcsc":true}}})).unwrap()
    };
    let result = preview(s);
    assert_eq!(
        result["ready"], true,
        "{}",
        result["manifest"]["inspection"]
    );
    let entry = &result["manifest"]["manufacturing"]["assembly"]["placements"][0];
    assert_eq!(entry["lcsc"], fields["lcsc"]);
    assert_eq!(entry["mpn"], fields["mpn"]);
    assert_eq!(entry["center_source"], "library");
    assert_eq!(entry["x_mm"], json!(0.1));
    assert_eq!(entry["y_mm"], json!(0.2));
    assert_eq!(entry["rotation"], json!(270.));
    let key = entry["model_key"].as_str().unwrap();
    s.docs[1].file.data["models"][key]["manifest"]["part"]["origin"]["lcsc"] = json!("C10101");
    let changed = preview(s);
    assert_eq!(changed["ready"], false);
    assert!(changed["parts_error"].is_string());
    assert!(changed["preview_sha256"].is_null());
}
