use super::*;

fn set_dnp(s: &mut DesignSession, sheet: &Value, mark: &Value) -> Result<Value, String> {
    s.request(
        "object.update",
        json!({"document_id":sheet["id"],"id":sheet["data"]["objects"][0]["id"],
               "changes":{"dnp":mark}}),
    )
}

fn preview_apply(s: &mut DesignSession, target: &Value, changes: &Value) -> Value {
    let preview = s.request("sheet.eco", target.clone()).unwrap();
    assert_eq!(&preview["changes"], changes);
    let mut apply = target.clone();
    apply["board_revision"] = preview["board_revision"].clone();
    apply["expected_revision"] = preview["sheet_revision"].clone();
    let result = s.request("sheet.apply_eco", apply).unwrap();
    assert_eq!(
        s.request("sheet.eco", target.clone()).unwrap()["changes"],
        json!([])
    );
    result["documents"][1]["data"].clone()
}

#[test]
fn dnp_transfer_and_eco_only_change_instance_assembly_intent() {
    let (_home, mut s) = crate::design::parts::fixture();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    for (reference, x) in [("R2", 0), ("R1", 30_000_000)] {
        s.request(
            "parts.place",
            json!({"part_id":"R_0603","reference":reference,"x":x,"y":0}),
        )
        .unwrap();
    }
    let sheet = s.request("document.get", json!({})).unwrap();
    let netlist = s.request("sheet.netlist", json!({})).unwrap();
    set_dnp(&mut s, &sheet, &json!(true)).unwrap();
    assert_eq!(s.request("sheet.netlist", json!({})).unwrap(), netlist);
    let pcb = s.request("sheet.to_pcb", json!({})).unwrap();
    let board = &pcb["documents"][1];
    let first = &board["data"]["objects"][0];
    assert_eq!(first["name"], "R2");
    assert_eq!(first["dnp"], true);
    assert!(
        rows(&board["data"], "objects")
            .skip(1)
            .all(|o| o.get("dnp").is_none())
    );
    let target = json!({"document_id":sheet["id"],"board_id":board["id"]});
    assert_eq!(
        s.request("sheet.eco", target.clone()).unwrap()["changes"],
        json!([])
    );
    for mark in [false, true] {
        set_dnp(&mut s, &sheet, &json!(mark)).unwrap();
        let data = preview_apply(
            &mut s,
            &target,
            &json!([{"action":"update","reference":"R2","dnp":mark}]),
        );
        let mut expected = board["data"].clone();
        expected["objects"][0]["dnp"] = json!(mark);
        assert_eq!(data, expected);
    }
}

#[test]
fn eco_preserves_board_only_dnp_until_the_sheet_explicitly_sets_it() {
    let (_home, mut s) = crate::design::parts::fixture();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    s.request(
        "parts.place",
        json!({"part_id":"R_0603","reference":"R1","x":0,"y":0}),
    )
    .unwrap();
    let sheet = s.request("document.get", json!({})).unwrap();
    let pcb = s.request("sheet.to_pcb", json!({})).unwrap();
    let board = &pcb["documents"][1];
    let target = json!({"document_id":sheet["id"],"board_id":board["id"]});
    set_dnp(&mut s, board, &json!(true)).unwrap();
    assert_eq!(
        s.request("sheet.eco", target.clone()).unwrap()["changes"],
        json!([])
    );
    set_dnp(&mut s, &sheet, &json!(false)).unwrap();
    let data = preview_apply(
        &mut s,
        &target,
        &json!([{"action":"update","reference":"R1","dnp":false}]),
    );
    assert_eq!(data["objects"][0]["dnp"], false);
}

#[test]
fn dnp_groups_are_separate_in_bom_and_eco_additions() {
    let (dir, mut s) = crate::design::parts::fixture();
    let ws = s
        .request(
            "project.create",
            json!({"name":"Assembly","template":"two_layer"}),
        )
        .unwrap();
    let sch = &ws["documents"][0]["id"];
    for (reference, x) in [("R2", 0), ("R1", 30_000_000), ("R3", 60_000_000)] {
        s.request(
            "parts.place",
            json!({"document_id":sch,"part_id":"R_0603","reference":reference,"x":x,"y":0}),
        )
        .unwrap();
    }
    let sheet = s
        .request("document.get", json!({"document_id":sch}))
        .unwrap();
    for mark in [json!("true"), json!(1), json!(null)] {
        assert!(set_dnp(&mut s, &sheet, &mark).unwrap_err().contains("dnp"));
    }
    set_dnp(&mut s, &sheet, &json!(true)).unwrap();
    let path = dir.path().join("assembly.json");
    let bom = s
        .request("sheet.bom", json!({"document_id":sch,"path":path}))
        .unwrap();
    assert_eq!(
        bom,
        serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap()
    );
    assert_eq!(bom["items"][0]["references"], json!(["R1", "R3"]));
    assert_eq!(bom["items"][0]["quantity"], 2);
    assert_eq!(bom["dnp"], json!(["R2"]));
    assert_eq!(bom["dnp_items"][0]["references"], json!(["R2"]));
    assert_eq!(bom["dnp_items"][0]["quantity"], 1);
    let schematic = dir.path().join("variant.kicad_sch");
    s.request(
        "sheet.export",
        json!({"document_id":sch,"format":"kicad","path":schematic}),
    )
    .unwrap();
    let exported = std::fs::read_to_string(schematic).unwrap();
    assert_eq!(exported.matches("(on_board yes) (dnp yes)").count(), 1);
    assert_eq!(exported.matches("(on_board yes) (dnp no)").count(), 2);
    let target = json!({"document_id":sch,"board_id":ws["documents"][1]["id"]});
    let data = preview_apply(
        &mut s,
        &target,
        &json!([
            {"action":"add","reference":"R2","dnp":true},
            {"action":"add","reference":"R1"},
            {"action":"add","reference":"R3"}
        ]),
    );
    let omitted: Vec<_> = rows(&data, "objects")
        .filter(|o| o["dnp"] == true)
        .map(|o| &o["name"])
        .collect();
    assert_eq!(omitted, vec![&json!("R2")]);
}
