#![cfg(not(target_arch = "wasm32"))]
#[path = "support/parts.rs"]
mod parts;
use pcb_session::design::{DesignSession, stackup};
use serde_json::{Value, json};
fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn get(s: &mut DesignSession) -> Value {
    call(s, "document.get", json!({}))
}
fn read(s: &mut DesignSession) -> Value {
    call(s, "board.stackup", json!({}))
}
fn board(n: usize) -> DesignSession {
    let mut s = DesignSession::default();
    call(
        &mut s,
        "document.new",
        json!({"kind":"pcb","layer_count":n}),
    );
    s
}

#[test]
fn every_even_count_and_all_odd_counts_have_identical_policy_across_entry_points() {
    let home = parts::library("C_0603");
    for n in 0..=66 {
        let mut s = DesignSession::default();
        let allowed = (2..=64).contains(&n) && n % 2 == 0;
        let new = s.request("document.new", json!({"kind":"pcb","layer_count":n}));
        assert_eq!(new.is_ok(), allowed, "new {n}");
        if allowed {
            let report = read(&mut s);
            let layers = report["layers"].as_array().unwrap();
            assert_eq!(layers.len(), n);
            assert_eq!(layers[0]["name"], "F.Cu");
            assert_eq!(layers[n - 1]["name"], "B.Cu");
            for (i, l) in layers.iter().enumerate().skip(1).take(n - 2) {
                assert_eq!(l["name"], format!("In{i}.Cu"));
            }
            assert!(
                layers
                    .windows(2)
                    .all(|w| w[0]["z_nm"].as_i64() < w[1]["z_nm"].as_i64())
            );
        } else {
            assert_eq!(s.workspace()["documents"], json!([]));
            s = board(2);
        }
        let before = get(&mut s);
        for (method, p) in [
            ("board.set_stackup", json!({"layer_count":n,"preview":true})),
            (
                "board.set_stackup",
                json!({"layers":stackup::canonical(n),"preview":true}),
            ),
            ("document.configure", json!({"changes":{"layer_count":n}})),
            (
                "document.configure",
                json!({"changes":{"layers":stackup::canonical(n)}}),
            ),
        ] {
            assert_eq!(s.request(method, p).is_ok(), allowed, "{method} {n}");
        }
        if !allowed {
            assert_eq!(get(&mut s), before);
        }
        let mut project = DesignSession::default();
        assert_eq!(
            project
                .request(
                    "project.create",
                    json!({"template":"multi_layer","name":"Board","layer_count":n})
                )
                .is_ok(),
            allowed
        );
        if !allowed {
            assert_eq!(project.workspace()["documents"], json!([]));
        }
        let mut sheet = DesignSession::with_library_home(home.path().to_owned());
        call(&mut sheet, "document.new", json!({"kind":"sch"}));
        call(
            &mut sheet,
            "parts.place",
            json!({"part_id":"C_0603","reference":"C1","x":0,"y":0}),
        );
        let result = sheet.request("sheet.to_pcb", json!({"layer_count":n}));
        assert_eq!(result.is_ok(), allowed, "sheet {n}: {:?}", result.err());
        if allowed {
            assert_eq!(read(&mut sheet)["layer_count"], n);
        } else {
            assert_eq!(sheet.workspace()["documents"].as_array().unwrap().len(), 1);
        }
    }
}

#[test]
fn old_board_expansion_and_reduction_are_transactional() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    assert_eq!(read(&mut s)["layer_count"], 2);
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"via","id":"v","x":0,"y":0,"layer":"Top Layer","layers":["Top Layer","Bottom Layer"],"diameter":600_000,"drill":300_000}}),
    );
    let before = get(&mut s);
    let preview = call(
        &mut s,
        "board.set_stackup",
        json!({"layer_count":64,"preview":true}),
    );
    assert_eq!(preview["committed"], false);
    assert_eq!(get(&mut s), before);
    let committed = call(
        &mut s,
        "board.set_stackup",
        json!({"layer_count":64,"expected_revision":before["revision"]}),
    );
    assert_eq!(committed["committed"], true);
    let updated = get(&mut s);
    assert_eq!(updated["data"]["objects"][0]["layers"][62], "In62.Cu");
    assert!(
        s.request(
            "board.set_stackup",
            json!({"layer_count":2,"expected_revision":before["revision"]})
        )
        .is_err()
    );
    call(&mut s, "document.undo", json!({}));
    assert_eq!(get(&mut s)["data"], before["data"]);
    call(&mut s, "document.redo", json!({}));
    assert_eq!(get(&mut s)["data"], updated["data"]);
    call(&mut s, "board.set_stackup", json!({"layer_count":4}));
    assert_eq!(
        get(&mut s)["data"]["objects"][0]["layers"],
        json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"])
    );
}

#[test]
fn physical_and_reference_errors_never_modify_the_design() {
    let mut s = board(64);
    let before = get(&mut s);
    for p in [
        json!({"layers":["F.Cu","In2.Cu","In1.Cu","B.Cu"]}),
        json!({"layers":["F.Cu","In1.Cu","In1.Cu","B.Cu"]}),
        json!({"layers":["F.Cu","In1.Cu","In63.Cu","B.Cu"]}),
        json!({"layers":["F.Cu","B.Cu"],"layer_count":4}),
        json!({"layers":[{"name":"F.Cu","z_nm":0},"B.Cu"]}),
        json!({"layers":["F.Cu",{"name":"B.Cu","er":0}]}),
        json!({"layers":[{"name":"F.Cu","copper_nm":0},"B.Cu"]}),
        json!({"layer_count":4.5}),
        json!({"layer_count":64,"board_thickness_nm":1_600_000}),
        json!({"layer_count":2,"board_thickness_nm":60_000}),
    ] {
        assert!(s.request("board.set_stackup", p.clone()).is_err(), "{p}");
    }
    assert_eq!(before, get(&mut s));
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"allowed_layers":["In62.Cu","F.Cu"]}}),
    );
    assert!(
        s.request("board.set_stackup", json!({"layer_count":62}))
            .is_err()
    );
    call(&mut s, "document.rules", json!({"rules":{}}));
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"track","layer":"In62.Cu","net":"A","id":"a","x":0,"y":0,"x2":2_000_000,"y2":0,"width":100_000}}),
    );
    let snapshot = get(&mut s);
    assert!(
        s.request("document.configure", json!({"changes":{"layer_count":2}}))
            .is_err()
    );
    assert_eq!(snapshot, get(&mut s));
}

#[test]
fn clearance_uses_the_entire_via_span_and_never_the_exterior() {
    for (layer, short) in [
        ("In1.Cu", false),
        ("In2.Cu", true),
        ("In9.Cu", true),
        ("In62.Cu", true),
        ("B.Cu", false),
    ] {
        let mut s = board(64);
        call(
            &mut s,
            "object.add_many",
            json!({"objects":[
                {"type":"via","id":"v","net":"A","x":0,"y":0,"via_type":"buried","layer":"In62.Cu","end_layer":"In2.Cu","drill":100_000,"diameter":300_000},
                {"type":"track","id":"t","net":"B","layer":layer,"x":0,"y":0,"x2":1_000_000,"y2":0,"width":100_000}
            ]}),
        );
        let r = call(&mut s, "board.drc", json!({}));
        assert_eq!(
            r["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == "COPPER_SHORT"),
            short,
            "{layer} {r}"
        );
    }
}

#[test]
fn physical_analysis_reads_the_selected_foils_in_both_directions() {
    let mut s = board(4);
    let rows = json!([{"name":"F.Cu","z_nm":0},{"name":"In1.Cu","z_nm":200_000,"copper_nm":18_000,"er":3.2},
        {"name":"In2.Cu","z_nm":1_300_000,"role":"ground","er":4.5},{"name":"B.Cu","z_nm":1_600_000,"er":4.1}]);
    call(&mut s, "board.set_stackup", json!({"layers":rows}));
    let res = call(
        &mut s,
        "board.analysis",
        json!({"layer":"In1.Cu","reference_layer":"In2.Cu"}),
    );
    assert_eq!(res["internal"], true);
    assert_eq!(res["height"], 1_100_000.);
    assert_eq!(res["thickness"], 18_000.);
    assert_eq!(res["er"], 4.5);
    let res = call(
        &mut s,
        "board.analysis",
        json!({"layer":"Bottom Layer","reference_layer":"In2.Cu"}),
    );
    assert_eq!(res["height"], 300_000.);
    assert_eq!(res["er"], 4.1);
    assert!(
        s.request(
            "board.analysis",
            json!({"layer":"F.Cu","reference_layer":"Top Layer"})
        )
        .is_err()
    );
    assert!(
        s.request("board.analysis", json!({"layer":"In3.Cu"}))
            .is_err()
    );
}

#[test]
fn tracks_and_zones_cannot_disagree_about_the_foil() {
    let mut s = board(4);
    for kind in ["track", "zone"] {
        for layers in [json!(["F.Cu", "In1.Cu"]), json!(["In2.Cu"])] {
            assert!(s.request("object.add",json!({"object":{"id":"x","type":kind,"net":"SIG","layer":"In1.Cu","layers":layers,"x":0,"y":0,"x2":1_000_000,"y2":0,"width":100_000}})).is_err());
        }
    }
    assert_eq!(get(&mut s)["data"]["objects"], json!([]));
}
