#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::fs;

fn call(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}
fn board(objects: &Value) -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":12_000_000}),
    );
    if !objects.as_array().unwrap().is_empty() {
        call(&mut s, "object.add_many", json!({"objects":objects}));
    }
    s
}

fn data(s: &mut DesignSession) -> Value {
    call(s, "document.get", json!({}))["data"].take()
}

fn zones(data: &Value) -> Vec<&Value> {
    data["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "zone")
        .collect()
}

fn covered(z: &Value, x: i64, y: i64) -> bool {
    z["filled_polygons"].as_array().unwrap().iter().any(|tri| {
        let path = tri
            .as_array()
            .unwrap()
            .iter()
            .map(|q| clipper2_rust::Point64::new(q[0].as_i64().unwrap(), q[1].as_i64().unwrap()))
            .collect::<Vec<_>>();
        clipper2_rust::point_in_polygon(clipper2_rust::Point64::new(x, y), &path)
            != clipper2_rust::PointInPolygonResult::IsOutside
    })
}

fn pad(id: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"id":id,"type":"pad","layer":"F.Cu","net":net,"x":x,"y":y,"w":1_000_000,"h":1_000_000,"shape":"circle"})
}

#[test]
fn overlapping_priorities_use_net_clearance_and_survive_refill_in_either_order() {
    let small = json!({"net":"P","layer":"F.Cu","points":[[-2_000_000,-2_000_000],[2_000_000,-2_000_000],[2_000_000,2_000_000],[-2_000_000,2_000_000]],"priority":4});
    let large = json!({"net":"G","layer":"F.Cu","clearance":300_000,"priority":2});
    let mut compare = vec![];
    for input in [[&large, &small], [&small, &large]] {
        let mut s = board(&json!([]));
        call(
            &mut s,
            "document.rules",
            json!({"rules":{"clearance_matrix":[{"a":"zone","b":"zone","clearance":400_000}]}}),
        );
        let a = call(&mut s, "board.pour", input[0].clone());
        let old = data(&mut s);
        let mut conflict = input[1].clone();
        conflict["priority"] = a["priority"].clone();
        assert!(s.request("board.pour", conflict).is_err());
        assert_eq!(data(&mut s), old);
        let b = call(&mut s, "board.pour", input[1].clone());
        let filled = data(&mut s);
        let zs = zones(&filled);
        let power = zs.iter().find(|o| o["net"] == "P").unwrap();
        let ground = zs.iter().find(|o| o["net"] == "G").unwrap();
        assert!(covered(power, 0, 0));
        assert!(!covered(ground, 0, 0));
        assert!(!covered(ground, 2_390_000, 0));
        assert!(covered(ground, 2_450_000, 0));
        compare.push((power["area_mm2"].clone(), ground["area_mm2"].clone()));
        assert_eq!(call(&mut s, "board.drc", json!({}))["valid"], true);
        assert!(
            s.request(
                "board.pour",
                json!({"zone_id":b["id"],"priority":a["priority"]})
            )
            .is_err()
        );
        assert_eq!(call(&mut s, "board.pour", json!({}))["committed"], false);
        assert_eq!(data(&mut s), filled);
    }
    assert_eq!(compare[0], compare[1]);
}

#[test]
fn relief_geometry_is_connected_respects_pad_selection_and_can_be_changed() {
    let mut th = pad("th", "G", 0, 0);
    th["drill"] = json!(350_000);
    let via = json!({"type":"via","id":"via","net":"G","x":4_000_000,"y":0,"layer":"F.Cu","diameter":700_000,"drill":300_000,"layers":["F.Cu","B.Cu"]});
    let mut s = board(&json!([
        th,
        pad("ep", "G", -4_000_000, 0),
        via,
        pad("smd", "G", 0, 3_000_000)
    ]));
    let req = json!({"net":"G","layer":"F.Cu","remove_islands":true,"thermal":{"pads":"thermal","vias":"solid","width":200_000,"gap":250_000,"solid_ids":["ep"]}});
    let initial = call(&mut s, "board.pour", req);
    assert_eq!(initial["thermal_targets"], 2);
    assert_eq!(initial["thermal_spokes"], 8, "{initial}");
    let before = data(&mut s);
    let z = zones(&before)[0];
    assert!(covered(z, 600_000, 0) && covered(z, 0, 600_000));
    assert!(!covered(z, 440_000, 440_000));
    assert!(covered(z, -3_560_000, 440_000));
    assert!(covered(z, 4_300_000, 300_000));
    let mut request = json!({"zone_id":initial["id"],"thermal":{"pads":"through","vias":"thermal","spokes":2,"angle":45},"preview":true,"include_geometry":true});
    let changed = call(&mut s, "board.pour", request.clone());
    assert_eq!(changed["thermal_targets"], 2);
    assert_eq!(
        changed["thermal_spokes"], 4,
        "{}",
        changed["thermal_deficits"]
    );
    assert!(covered(&changed["object"], 440_000, 440_000));
    assert!(!covered(&changed["object"], 440_000, -440_000));
    assert!(covered(&changed["object"], 440_000, 3_440_000));
    assert_eq!(before, data(&mut s));
    request["preview"] = json!(false);
    call(&mut s, "board.pour", request);
    let drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
    assert_eq!(drc["unconnected_count"], 0);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(before, data(&mut s));
}

#[test]
fn blocked_spoke_is_reported_without_putting_copper_in_the_keepout() {
    let mut s = board(
        &json!([pad("a","G",0,0),{"type":"keepout","layer":"F.Cu","x":1_000_000,"y":0,"w":450_000,"h":450_000}]),
    );
    let r = call(
        &mut s,
        "board.pour",
        json!({"net":"G","thermal":{"width":200_000}}),
    );
    assert_eq!(r["thermal_spokes"], 3, "{r}");
    assert_eq!(r["thermal_deficits"][0]["object_id"], "a");
    assert!(!covered(zones(&data(&mut s))[0], 800_000, 0));
    let drc = call(&mut s, "board.drc", json!({}));
    assert!(
        drc["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "THERMAL_SPOKES"
                && d["object_id"] == "a"
                && d["severity"] == "warning")
    );
}

fn routed() -> DesignSession {
    board(&json!([pad("a","S",0,0),pad("b","S",6_000_000,0),
        {"id":"t","type":"track","x":0,"y":0,"x2":6_000_000,"y2":0,"net":"S","layer":"F.Cu","width":200_000}]))
}

#[test]
fn projection_warning_holds_manufacturing_before_invoking_an_external_exporter() {
    let mut s = routed();
    call(&mut s, "board.teardrops", json!({"length":800_000}));
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("fab");
    let err = s
        .request(
            "board.export",
            json!({
                "format":"gerber","engine":"kicad-cli","path":dest
            }),
        )
        .unwrap_err();
    assert!(err.contains("TEARDROP_COMPATIBILITY"), "{err}");
    assert!(!dest.exists());
}

#[test]
fn teardrops_are_real_derived_copper_and_do_not_replace_a_plane() {
    let mut s = routed();
    let old = data(&mut s);
    let preview = call(
        &mut s,
        "board.teardrops",
        json!({"preview":true,"include_geometry":true,"length":800_000}),
    );
    assert_eq!(preview["count"], 2, "{}", preview["skipped"]);
    assert_eq!(old, data(&mut s));
    let generated = call(&mut s, "board.teardrops", json!({"length":800_000}));
    assert_eq!(generated["committed"], true);
    assert_eq!(generated["count"], 2);
    assert!(s.request("board.pour", json!({})).is_err());
    let before = data(&mut s);
    let a = zones(&before)[0];
    assert_eq!(*a, preview["objects"][0]);
    assert!(covered(a, 600_000, 200_000));
    assert!(!covered(a, 1_350_000, 110_000));
    assert!(
        s.request(
            "object.update",
            json!({"id":a["id"],"changes":{"locked":false}})
        )
        .is_err()
    );
    assert_eq!(
        call(&mut s, "board.teardrops", json!({}))["committed"],
        false
    );
    let export = tempfile::tempdir().unwrap();
    let path = export.path().join("fab");
    call(
        &mut s,
        "board.export",
        json!({"strict":true,"format":"gerber","path":path}),
    );
    let gerber = fs::read_dir(path)
        .unwrap()
        .filter_map(|e| fs::read_to_string(e.ok()?.path()).ok())
        .find(|raw| raw.contains("Copper,L1,Top"))
        .unwrap();
    assert_eq!(
        gerber.matches("G36*").count(),
        zones(&before)
            .iter()
            .map(|o| o["filled_polygons"].as_array().unwrap().len())
            .sum::<usize>()
    );
    call(
        &mut s,
        "object.update",
        json!({"id":"t","changes":{"width":300_000}}),
    );
    let changed = data(&mut s);
    let b = zones(&changed)[0];
    assert_eq!(a["id"], b["id"]);
    assert_ne!(a["points"], b["points"]);
    call(&mut s, "object.remove", json!({"id":"t"}));
    assert!(zones(&data(&mut s)).is_empty());
    call(&mut s, "document.undo", json!({}));
    assert_eq!(data(&mut s), changed);
    call(&mut s, "board.teardrops", json!({"enabled":false}));
    assert!(zones(&data(&mut s)).is_empty());
    assert!(data(&mut s).get("teardrops").is_none());
}

#[test]
fn teardrop_conflicts_skip_only_unsafe_ends_and_foreign_pours_clear_the_rest() {
    let mut s = routed();
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"track","net":"D","id":"d","x":680_000,"y":420_000,"x2":2_000_000,"y2":420_000,"width":200_000,"layer":"F.Cu"}}),
    );
    let report = call(&mut s, "board.teardrops", json!({}));
    assert_eq!(report["count"], 1, "{report}");
    assert_eq!(report["skipped"][0]["land_id"], "a");
    assert_eq!(report["skipped"][0]["related_id"], "d");
    call(&mut s, "board.pour", json!({"net":"G","layer":"F.Cu"}));
    let after = data(&mut s);
    assert!(!covered(zones(&after)[0], 5_300_000, 325_000));
    let drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(drc["valid"], true, "{drc}");
}

#[test]
fn teardrops_filter_by_net_via_and_layer() {
    let mut s = board(
        &json!([pad("a","S",0,0),{"type":"via","id":"v","net":"S","x":3_000_000,"y":3_000_000,"diameter":600_000,"drill":300_000,"layers":["F.Cu","B.Cu"],"layer":"F.Cu"},
        {"id":"t","type":"track","x":0,"y":0,"x2":3_000_000,"y2":3_000_000,"net":"S","layer":"F.Cu","width":150_000},
        {"id":"b","type":"track","x":3_000_000,"y":3_000_000,"x2":6_000_000,"y2":3_000_000,"net":"S","layer":"B.Cu","width":150_000}]),
    );
    let r = call(
        &mut s,
        "board.teardrops",
        json!({"targets":"vias","nets":["S"]}),
    );
    assert_eq!(r["count"], 2, "{r}");
    let before = data(&mut s);
    let d = zones(&before);
    assert_eq!(d[0]["layer"], "F.Cu");
    assert_eq!(d[1]["layer"], "B.Cu");
    assert!(d.iter().all(|o| o["land_id"] == "v"));
    assert_eq!(
        call(&mut s, "board.teardrops", json!({"targets":"pads"}))["count"],
        1
    );
}

#[test]
fn invalid_copper_settings_cannot_commit() {
    let mut s = routed();
    let before = data(&mut s);
    for params in [
        json!({"width":0}),
        json!({"width":12_000}),
        json!({"width":8_000_000}),
        json!({"gap":-1}),
        json!({"spokes":3}),
        json!({"angle":22}),
        json!({"pads":"misspelled"}),
        json!({"unknown":1}),
    ] {
        assert!(
            s.request("board.pour", json!({"net":"S","thermal":params}))
                .is_err(),
            "{params}"
        );
    }
    for params in [
        json!({"enabled":1}),
        json!({"targets":"track"}),
        json!({"length":0}),
        json!({"width_ratio":1.1}),
        json!({"nets":["DOES_NOT_EXIST"]}),
    ] {
        assert!(s.request("board.teardrops", params).is_err());
    }
    assert_eq!(before, data(&mut s));
}

#[test]
fn relief_takes_precedence_over_reinforcement_and_exports_with_priority() {
    let mut s = routed();
    call(&mut s, "board.teardrops", json!({"nets":["S"]}));
    let zone = call(
        &mut s,
        "board.pour",
        json!({"net":"S","layer":"F.Cu","priority":17,
        "thermal":{"gap":300_000,"width":180_000,"solid_ids":["b"]}}),
    );
    let r = call(&mut s, "board.teardrops", json!({"nets":null}));
    assert_eq!(r["count"], 1);
    assert_eq!(
        r["skipped"],
        json!([{"track_id":"t","land_id":"a","reason":"thermal_relief"}])
    );
    let path = tempfile::tempdir().unwrap();
    let output = path.path().join("thermal.kicad_pcb");
    let resp = call(
        &mut s,
        "board.export",
        json!({"format":"kicad","path":output}),
    );
    for code in ["THERMAL_COMPATIBILITY", "TEARDROP_COMPATIBILITY"] {
        assert!(
            resp["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|d| d["code"] == code),
            "{resp}"
        );
    }
    let source = fs::read_to_string(output).unwrap();
    for token in [
        "(priority 17)",
        "(thermal_bridge_width 0.18)",
        "(thermal_gap 0.3)",
        "(connect_pads\n",
    ] {
        assert!(source.contains(token), "{token} not found: {source}");
    }
    call(
        &mut s,
        "board.pour",
        json!({"zone_id":zone["id"],"thermal":{"pads":"solid"},"min_thickness":170_000}),
    );
    let restored = data(&mut s);
    assert_eq!(zones(&restored)[0]["min_thickness"], 170_000);
    assert_eq!(zones(&restored).len(), 3);
}

#[test]
fn a_high_priority_cut_cannot_split_connected_copper() {
    let mut s = board(&json!([
        pad("a", "G", -4_000_000, 0),
        pad("b", "G", 4_000_000, 0)
    ]));
    call(
        &mut s,
        "board.pour",
        json!({"net":"G","remove_islands":true}),
    );
    let before = data(&mut s);
    let error=s.request("board.pour",json!({"net":"P","priority":8,"points":[[-1_000_000,-6_000_000],[1_000_000,-6_000_000],[1_000_000,6_000_000],[-1_000_000,6_000_000]]})).unwrap_err();
    assert!(error.contains("断开"), "{error}");
    assert_eq!(before, data(&mut s));
}

#[test]
fn track_matrix_and_pair_minimum_gaps_protect_teardrops() {
    let mut s = routed();
    call(
        &mut s,
        "object.add",
        json!({"object":{"type":"track","net":"D","id":"d","x":670_000,"y":650_000,"x2":2_000_000,"y2":650_000,"width":200_000,"layer":"F.Cu"}}),
    );
    assert_eq!(call(&mut s, "board.teardrops", json!({}))["count"], 2);
    for rules in [
        json!({"clearance_matrix":[{"a":"track","b":"track","clearance":400_000}]}),
        json!({"differential_pairs":[{"name":"DP","positive":"S","negative":"D","min_gap":400_000,"max_gap":550_000}]}),
    ] {
        call(&mut s, "document.rules", json!({"rules":rules}));
        let r = call(&mut s, "board.teardrops", json!({}));
        assert_eq!(r["count"], 1, "{r}");
        assert_eq!(r["skipped"][0]["reason"], "COPPER_CLEARANCE");
    }
}

#[test]
fn minimum_width_spokes_survive_integer_offsets() {
    let mut s = board(&json!([pad("p", "G", 0, 0)]));
    for angle in [0, 45] {
        let preview = call(
            &mut s,
            "board.pour",
            json!({"net":"G","preview":true,"min_thickness":150_000,"thermal":{"width":150_000,"angle":angle}}),
        );
        assert_eq!(preview["thermal_spokes"], 4, "{preview}");
    }
}
