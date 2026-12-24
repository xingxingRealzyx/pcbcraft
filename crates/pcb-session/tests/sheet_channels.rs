#![cfg(not(target_arch = "wasm32"))]

#[path = "support/parts.rs"]
mod parts;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::path::Path;

fn run(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|err| panic!("{m}: {err}"))
}
fn fresh(s: &mut DesignSession, name: &str) -> String {
    run(s, "document.new", json!({"kind":"sch","name":name}))["active"]
        .as_str()
        .unwrap()
        .to_owned()
}

fn get(s: &mut DesignSession, id: &str) -> Value {
    run(s, "document.get", json!({"document_id":id}))
}

fn apply(s: &mut DesignSession, method: &str, mut p: Value) -> Value {
    let before = s.workspace();
    let report = run(s, method, p.clone());
    assert_eq!(report["preview"], true);
    assert_eq!(s.workspace()["documents"], before["documents"]);
    p["preview"] = json!(false);
    p["expected_revision"] = report["revision"].clone();
    p["expected_fingerprint"] = report["fingerprint"].clone();
    run(s, method, p)
}

fn setup(home: &Path) -> (DesignSession, String, String, Value) {
    let mut session = DesignSession::with_library_home(home.to_owned());
    let child = fresh(&mut session, "Amp");
    run(
        &mut session,
        "parts.place",
        json!({"part_id":"R_0603","reference":"R1","x":0,"y":0}),
    );
    let data = get(&mut session, &child);
    let pins = &data["data"]["objects"][0]["pins"];
    run(
        &mut session,
        "object.add_many",
        json!({"objects":[
            {"type":"port","name":"OUT","x":pins[0]["x"],"y":pins[0]["y"]},
            {"type":"power","name":"GND","x":pins[1]["x"],"y":pins[1]["y"]},
            {"type":"net_label","name":"LOCAL","x":6_000_000,"y":10_000_000}
        ]}),
    );
    let parent = fresh(&mut session, "Parent");
    let p = json!({"document_id":parent,"source_id":child,"group":"MIC","count":2,"dx":32_000_000,"x":10_000_000,"y":20_000_000,"ports":{"OUT":"ADC_{n}"}});
    (session, child, parent, p)
}

#[test]
fn two_sheets_reuse_instances_and_retain_their_connectivity_after_reopen() {
    let home = parts::library("R_0603");
    let (mut s, child, parent, mut p) = setup(home.path());
    let report = apply(&mut s, "sheet.channels", p.clone());
    assert_eq!(report["instances"][1]["references"]["R1"], "R2");
    let nets = run(&mut s, "sheet.netlist", json!({}));
    let pins = |name: &str| {
        nets["nets"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["name"] == name)
            .unwrap()["pins"]
            .as_array()
            .unwrap()
    };
    assert_eq!(pins("ADC_1")[0]["reference"], "R1");
    assert_eq!(pins("ADC_2")[0]["reference"], "R2");
    assert_eq!(pins("GND").len(), 2);
    assert!(pins("MIC1.LOCAL").is_empty());
    assert!(pins("MIC2.LOCAL").is_empty());
    assert_eq!(
        get(&mut s, &child)["data"]["objects"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    let expected = get(&mut s, &parent)["data"].clone();
    run(&mut s, "document.undo", json!({}));
    assert_eq!(get(&mut s, &parent)["data"]["objects"], json!([]));
    run(&mut s, "document.redo", json!({}));
    assert_eq!(get(&mut s, &parent)["data"], expected);
    for id in [&child, &parent] {
        run(
            &mut s,
            "document.save",
            json!({"document_id":id,"path":home.path().join(format!("{id}.SchDoc"))}),
        );
    }
    let mut s = DesignSession::with_library_home(home.path().to_owned());
    for (id, field) in [(&child, "source_id"), (&parent, "document_id")] {
        p[field] = run(
            &mut s,
            "document.open",
            json!({"path":home.path().join(format!("{id}.SchDoc"))}),
        )["active"]
            .clone();
    }
    p["count"] = json!(3);
    p["x"] = json!(11_000_000);
    apply(&mut s, "sheet.channels", p.clone());
    let after = run(&mut s, "document.get", json!({}));
    let rows = &after["data"]["objects"];
    assert_eq!(rows.as_array().unwrap().len(), 12);
    assert_eq!(rows[0]["id"], expected["objects"][0]["id"]);
    assert_eq!(rows[0]["x"], 11_000_000);
    assert_eq!(rows[8]["name"], "R3");
    apply(&mut s, "sheet.channels", json!({"group":"MIC","count":0}));
    assert_eq!(
        run(&mut s, "document.get", json!({}))["data"]["objects"],
        json!([])
    );
}

#[test]
fn invalid_mapping_overlap_stale_source_and_cycles_fail_without_edits() {
    let home = parts::library("R_0603");
    let (mut s, child, parent, p) = setup(home.path());
    let preview = run(&mut s, "sheet.channels", p.clone());
    let mut stale = p.clone();
    stale["preview"] = json!(false);
    stale["expected_revision"] = preview["revision"].clone();
    stale["expected_fingerprint"] = preview["fingerprint"].clone();
    run(
        &mut s,
        "object.add",
        json!({"document_id":child,"object":{"type":"text","x":0,"y":3_000,"text":"new"}}),
    );
    assert!(s.request("sheet.channels", stale).is_err());
    for (field, bad) in [
        ("ports", json!({"UNKNOWN":"NET"})),
        ("ports", json!({"OUT":"GND"})),
        ("ports", json!({"OUT":"{oops}"})),
        ("dx", json!(0)),
        ("count", json!(99)),
        ("source_id", json!(parent)),
        ("preview", json!(false)),
    ] {
        let mut candidate = p.clone();
        candidate[field] = bad;
        assert!(s.request("sheet.channels", candidate).is_err(), "{field}");
    }
    assert_eq!(get(&mut s, &parent)["revision"], 0);
    apply(&mut s, "sheet.channels", p.clone());
    let nested = json!({"source_id":parent,"document_id":child,"group":"Nested","count":1});
    assert!(
        s.request("sheet.channels", nested)
            .unwrap_err()
            .contains("循环")
    );
    let existing = get(&mut s, &parent);
    run(
        &mut s,
        "object.update",
        json!({"id":existing["data"]["objects"][0]["id"],"changes":{"x":3}}),
    );
    let edited = get(&mut s, &parent);
    assert!(
        s.request("sheet.channels", p)
            .unwrap_err()
            .contains("单独修改")
    );
    assert_eq!(edited, get(&mut s, &parent));
}

#[test]
fn variants_follow_identity_through_refresh_bom_and_pcb_eco() {
    let home = parts::library("R_0603");
    let (mut s, _, parent, mut p) = setup(home.path());
    apply(&mut s, "sheet.channels", p.clone());
    let save = json!({"action":"save","name":"Lite","dnp":["R2"]});
    apply(&mut s, "sheet.variants", save);
    assert_eq!(
        run(&mut s, "sheet.bom", json!({}))["items"][0]["quantity"],
        2
    );
    assert!(
        s.request(
            "sheet.variants",
            json!({"action":"apply","name":"Lite","dnp":["R1","R1"]})
        )
        .is_err()
    );
    assert!(
        s.request(
            "sheet.variants",
            json!({"action":"apply","name":"Lite","dnp":["R3"]})
        )
        .is_err()
    );
    apply(
        &mut s,
        "sheet.variants",
        json!({"action":"apply","name":"Lite"}),
    );
    p["count"] = json!(3);
    apply(&mut s, "sheet.channels", p);
    assert_eq!(run(&mut s, "sheet.bom", json!({}))["dnp"], json!(["R2"]));
    let sheet = get(&mut s, &parent);
    run(
        &mut s,
        "object.update",
        json!({"id":sheet["data"]["objects"][4]["id"],"changes":{"name":"R9"}}),
    );
    assert_eq!(
        run(&mut s, "sheet.variants", json!({}))["sets"]["Lite"],
        json!(["R9"])
    );
    let board = run(&mut s, "sheet.to_pcb", json!({}))["active"].clone();
    let inspect = |s: &mut DesignSession| {
        let doc = get(s, board.as_str().unwrap());
        let rows = doc["data"]["objects"].as_array().unwrap();
        assert_eq!(rows.iter().filter(|o| o["type"] == "pad").count(), 6);
        rows.iter().find(|o| o["name"] == "R9").unwrap()["dnp"].clone()
    };
    assert_eq!(inspect(&mut s), true);
    apply(
        &mut s,
        "sheet.variants",
        json!({"document_id":parent,"action":"delete","name":"Lite"}),
    );
    let mut eco = json!({"document_id":parent,"board_id":board});
    let report = run(&mut s, "sheet.eco", eco.clone());
    assert_eq!(
        report["changes"],
        json!([{"action":"update","reference":"R9","dnp":false}])
    );
    eco["expected_revision"] = report["sheet_revision"].clone();
    eco["board_revision"] = report["board_revision"].clone();
    run(&mut s, "sheet.apply_eco", eco);
    assert_eq!(inspect(&mut s), false);
    let state = run(&mut s, "sheet.variants", json!({"document_id":parent}));
    assert_eq!(state["sets"], json!({}));
    assert_eq!(state["active"], "");
}

#[test]
fn nested_ports_stay_local_and_locked_devices_never_change_population() {
    let home = parts::library("R_0603");
    let (mut s, child, parent, p) = setup(home.path());
    apply(&mut s, "sheet.channels", p);
    let top = fresh(&mut s, "Top");
    let outer = json!({"group":"BANK","count":2,"dy":80_000_000,"source_id":parent});
    apply(&mut s, "sheet.channels", outer);
    let netlist = run(&mut s, "sheet.netlist", json!({}));
    for name in ["BANK1.ADC_1", "BANK1.ADC_2", "BANK2.ADC_1", "BANK2.ADC_2"] {
        assert!(
            netlist["nets"]
                .as_array()
                .unwrap()
                .iter()
                .any(|n| n["name"] == name)
        );
    }
    let nested = get(&mut s, &top);
    assert_eq!(nested["data"]["objects"][0]["channel_path"], "BANK1/MIC1");
    let recursive = json!({"source_id":top,"document_id":child,"group":"LOOP","count":1});
    assert!(
        s.request("sheet.channels", recursive)
            .unwrap_err()
            .contains("循环")
    );
    run(
        &mut s,
        "object.update",
        json!({"id":nested["data"]["objects"][0]["id"],"changes":{"locked":true}}),
    );
    let before = get(&mut s, &top);
    assert!(
        s.request(
            "sheet.variants",
            json!({"action":"apply","name":"Lite","dnp":["R1"]})
        )
        .unwrap_err()
        .contains("锁定")
    );
    assert_eq!(before, get(&mut s, &top));
}
