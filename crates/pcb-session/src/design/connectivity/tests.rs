use super::*;
use crate::design::DesignSession;

fn pad(id: &str, x: i64, y: i64, layer: &str) -> Value {
    json!({"id":id,"type":"pad","net":"SIGNAL","x":x,"y":y,"w":600_000,"h":600_000,"layer":layer})
}
fn board(objects: Vec<Value>) -> Value {
    json!({"objects":Value::Array(objects),"layers":["Top Layer","Bottom Layer"]})
}

#[test]
fn copper_contact_joins_mid_track_and_updates_after_edits_without_mutation() {
    let mut session = DesignSession::default();
    session
        .request("document.new", json!({"kind":"pcb"}))
        .unwrap();
    session.request("object.add_many", json!({"objects":[
        pad("a", 5_000_000, 0, "Top Layer"), pad("b", 20_000_000, 0, "Top Layer"),
        {"id":"track","type":"track","net":"SIGNAL","layer":"Top Layer","x":0,"y":0,"x2":10_000_000,"y2":0,"width":200_000}
    ]})).unwrap();
    let before = session.request("document.get", json!({})).unwrap();
    let report = session
        .request(
            "board.connectivity",
            json!({"expected_revision":before["revision"]}),
        )
        .unwrap();
    assert_eq!(report["unconnected_count"], 1);
    assert_eq!(report["nets"][0]["component_count"], 2);
    assert_eq!(report["document_id"], before["id"]);
    assert_eq!(report["revision"], before["revision"]);
    assert_eq!(session.request("document.get", json!({})).unwrap(), before);
    let wire = &report["airwires"][0];
    assert_eq!(
        wire["locations_nm"],
        json!([[10_000_000, 0], [20_000_000, 0]])
    );
    assert_eq!(wire["layers"], json!(["Top Layer"]));
    session.request("object.add", json!({"object":{"id":"join","type":"track","net":"SIGNAL","layer":"Top Layer","x":10_000_000,"y":0,"x2":20_000_000,"y2":0,"width":200_000}})).unwrap();
    let joined = session.request("board.connectivity", json!({})).unwrap();
    assert_eq!(joined["unconnected_count"], 0);
    assert_eq!(joined["fully_connected"], true);
    assert!(
        session
            .request(
                "board.connectivity",
                json!({"expected_revision":before["revision"]})
            )
            .is_err()
    );
    session.request("document.undo", json!({})).unwrap();
    let undone = session.request("board.connectivity", json!({})).unwrap();
    assert_eq!(undone["airwires"], report["airwires"]);
}

#[test]
fn separate_layers_require_a_plated_bridge_and_blind_vias_obey_their_span() {
    let mut data = board(vec![
        pad("top", 0, 0, "Top Layer"),
        pad("bottom", 0, 0, "Bottom Layer"),
    ]);
    assert_eq!(inspect(&data)["unconnected_count"], 1);
    data["objects"].as_array_mut().unwrap().push(json!({"id":"via","type":"via","net":"SIGNAL","x":0,"y":0,"diameter":600_000,"drill":300_000,"layers":["Top Layer","Bottom Layer"]}));
    assert_eq!(inspect(&data)["unconnected_count"], 0);
    data["layers"] = json!(["F.Cu", "In1.Cu", "B.Cu"]);
    data["objects"][0]["layer"] = json!("F.Cu");
    data["objects"][1]["layer"] = json!("B.Cu");
    data["objects"][2]["layers"] = json!(["F.Cu", "In1.Cu"]);
    assert_eq!(inspect(&data)["unconnected_count"], 1);
}

#[test]
fn overlapping_multilayer_smd_does_not_short_layers_but_through_hole_pad_connects() {
    let mut bridge = pad("bridge", 0, 0, "Top Layer");
    bridge["layers"] = json!(["Top Layer", "Bottom Layer"]);
    bridge["plated"] = json!(false);
    let mut data = board(vec![
        bridge,
        pad("top", 0, 0, "Top Layer"),
        pad("bottom", 0, 0, "Bottom Layer"),
    ]);
    assert_eq!(inspect(&data)["unconnected_count"], 1);
    data["objects"][0]["plated"] = json!(true);
    assert_eq!(inspect(&data)["unconnected_count"], 0);
}

#[test]
fn minimum_spanning_airwires_are_stable_and_do_not_connect_distinct_nets() {
    let mut data = board(vec![
        pad("a", 0, 0, "Top Layer"),
        pad("b", 10_000_000, 0, "Top Layer"),
        pad("c", 11_000_000, 0, "Top Layer"),
    ]);
    let result = inspect(&data);
    assert_eq!(result["unconnected_count"], 2);
    assert_eq!(
        result["airwires"][0]["locations_nm"],
        json!([[0, 0], [10_000_000, 0]])
    );
    assert_eq!(
        result["airwires"][1]["locations_nm"],
        json!([[10_000_000, 0], [11_000_000, 0]])
    );
    data["objects"].as_array_mut().unwrap().reverse();
    assert_eq!(inspect(&data), result);
    data["objects"][0]["net"] = json!("OTHER");
    assert_eq!(inspect(&data)["unconnected_count"], 1);
}

#[test]
fn filled_zone_joins_copper_but_linked_holes_and_unfilled_boundaries_do_not() {
    let mut data = board(vec![
        pad("a", 1_000_000, 5_000_000, "Top Layer"),
        pad("b", 9_000_000, 5_000_000, "Top Layer"),
        pad("hole", 5_000_000, 5_000_000, "Top Layer"),
    ]);
    data["drawing"] = json!([{"type":"polygon","role":"zone","fill":true,"layer":"Top Layer","net":"SIGNAL","pts":[
        [0,0],[10_000_000,0],[10_000_000,10_000_000],[0,10_000_000],[0,0],
        [3_000_000,3_000_000],[3_000_000,7_000_000],[7_000_000,7_000_000],[7_000_000,3_000_000],[3_000_000,3_000_000],[0,0]
    ]}]);
    let filled = inspect(&data);
    assert_eq!(filled["nets"][0]["component_count"], 2);
    assert_eq!(filled["unconnected_count"], 1);
    data["drawing"][0]["fill"] = json!(false);
    data["unfilled_zone_count"] = json!(1);
    let empty = inspect(&data);
    assert_eq!(empty["unconnected_count"], 2);
    assert_eq!(empty["complete"], false);
    assert_eq!(empty["fully_connected"], false);
    assert!(!empty["limitations"].as_array().unwrap().is_empty());
}

#[test]
fn kicad_projection_preserves_plating_and_unfilled_zone_information() {
    use std::path::Path;
    let source = r#"(kicad_pcb (version 20240108)
        (layers (0 "F.Cu" signal) (31 "B.Cu" signal)) (net 1 "GND")
        (footprint "F" (layer "F.Cu") (at 0 0)
          (pad "1" thru_hole circle (at 0 0) (size 1.2 1.2) (drill 0.6) (layers "*.Cu") (net 1 "GND"))
          (pad "2" smd rect (at 0 0) (size 1 1) (layers "F.Cu") (net 1 "GND"))
          (pad "3" smd rect (at 0 0) (size 1 1) (layers "B.Cu") (net 1 "GND")))
        (zone (net 1) (net_name "GND") (layer "F.Cu")
          (polygon (pts (xy -3 -3) (xy 3 -3) (xy 3 3) (xy -3 3)))))"#;
    let projected = crate::kicad_design::read(Path::new("plated.kicad_pcb"), source).unwrap();
    let data = &projected["data"];
    let pads: Vec<_> = data["objects"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["type"] == "pad")
        .collect();
    assert_eq!(pads[0]["plated"], true);
    assert_eq!(pads[1]["plated"], false);
    assert_eq!(data["unfilled_zone_count"], 1);
    let report = inspect(data);
    assert_eq!(report["unconnected_count"], 0);
    assert_eq!(report["fully_connected"], false);
}

#[test]
fn disconnected_custom_pad_primitives_are_separate_until_copper_actually_touches() {
    let mut custom = pad("custom", 0, 0, "Top Layer");
    custom["contours"] = json!([
        [[-100, -100], [100, -100], [100, 100], [-100, 100]],
        [[1000, -100], [1200, -100], [1200, 100], [1000, 100]]
    ]);
    let mut data = board(vec![custom]);
    let report = inspect(&data);
    assert_eq!(report["unconnected_count"], 1);
    assert_eq!(report["airwires"][0]["object_ids"], json!(["custom"]));
    data["objects"][0]["contours"][1] = json!([[50, -100], [1200, -100], [1200, 100], [50, 100]]);
    assert_eq!(inspect(&data)["unconnected_count"], 0);
}

#[test]
fn unknown_copper_layers_and_empty_geometry_cannot_report_fully_connected() {
    for mut item in [
        pad("missing", 0, 0, "Missing.Cu"),
        pad("empty", 0, 0, "Top Layer"),
    ] {
        if item["id"] == "empty" {
            item["contours"] = json!([]);
        }
        let result = inspect(&board(vec![item]));
        assert_eq!(result["complete"], false);
        assert_eq!(result["fully_connected"], false);
        assert!(!result["limitations"].as_array().unwrap().is_empty());
    }
    let mut bare_hole = pad("npth", 0, 0, "Drills");
    bare_hole["layers"] = json!([]);
    bare_hole["plated"] = json!(false);
    assert_eq!(inspect(&board(vec![bare_hole]))["complete"], true);
}

#[test]
fn prunes_disconnected_meshes_but_keeps_full_connected_triangles() {
    let mesh = vec![
        json!([[0, 0], [12, 0], [0, 12]]),
        json!([[12, 0], [12, 12], [0, 12]]),
        // A T-junction with no shared vertex still connects by edge contact.
        json!([[12, 2], [12, 8], [20, 5]]),
        json!([[30, 0], [42, 0], [30, 12]]),
        json!([[42, 0], [42, 12], [30, 12]]),
    ];
    let mut anchor = pad("pad", 1, 1, "F.Cu");
    anchor["w"] = 1.into();
    anchor["h"] = 1.into();
    let mut wrong_side = anchor.clone();
    wrong_side["layer"] = "B.Cu".into();
    wrong_side["x"] = 32.into();
    let mut other = wrong_side.clone();
    other["layer"] = "F.Cu".into();
    other["net"] = "OTHER".into();
    let layers = ["F.Cu".into(), "B.Cu".into()];
    let mut kept = mesh.clone();
    let count = prune_islands(
        &mut kept,
        &[anchor, wrong_side, other],
        &layers,
        "F.Cu",
        "SIGNAL",
    )
    .unwrap();
    assert_eq!(count, 1);
    assert_eq!(kept, mesh[0..3]);
    let contacts = [
        json!({"net":"SIGNAL","type":"track","x":-5,"y":4,"x2":-1,"y2":4,"width":2,"layer":"F.Cu"}),
        json!({"net":"SIGNAL","type":"via","x":32,"y":4,"diameter":2,"layers":["F.Cu","B.Cu"]}),
    ];
    let mut kept = mesh.clone();
    assert_eq!(
        prune_islands(&mut kept, &contacts, &layers, "F.Cu", "SIGNAL").unwrap(),
        0
    );
    assert_eq!(kept, mesh);
}

#[test]
fn native_pour_can_toggle_island_filter_and_refill_after_edits() {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    s.request("board.outline", json!({"w":20_000_000,"h":10_000_000}))
        .unwrap();
    s.request("object.add_many",json!({"objects":[
        pad("left",-5_000_000,0,"Top Layer"),
        {"id":"split","type":"track","x":0,"y":-6_000_000,"x2":0,"y2":6_000_000,"layer":"Top Layer","net":"OTHER","width":500_000}
    ]})).unwrap();
    let initial = s
        .request("board.pour", json!({"net":"SIGNAL","layer":"Top Layer"}))
        .unwrap();
    assert_eq!(initial["remove_islands"], false);
    assert_eq!(initial["removed_islands"], 0);
    let before = s.request("document.get", json!({})).unwrap();
    assert!(
        s.request("board.pour", json!({"remove_islands":"invalid"}))
            .is_err()
    );
    let preview = s
        .request("board.pour", json!({"remove_islands":true,"preview":true}))
        .unwrap();
    assert_eq!(preview["removed_islands"], 1);
    assert_eq!(s.request("document.get", json!({})).unwrap(), before);
    s.request("board.pour", json!({"remove_islands":true}))
        .unwrap();
    let filtered = s.request("document.get", json!({})).unwrap();
    let zone = &filtered["data"]["objects"][3];
    assert_eq!(zone["removed_islands"], 1);
    assert!(zone["area_mm2"].as_f64().unwrap() < initial["area_mm2"].as_f64().unwrap() * 0.51);
    assert!(zone["area_mm2"].as_f64().unwrap() > initial["area_mm2"].as_f64().unwrap() * 0.49);
    s.request(
        "object.add",
        json!({"object":pad("right",5_000_000,0,"Top Layer")}),
    )
    .unwrap();
    let after = s.request("document.get", json!({})).unwrap();
    assert_eq!(after["data"]["objects"][3]["removed_islands"], 0);
    s.request("document.undo", json!({})).unwrap();
    assert_eq!(
        s.request("document.get", json!({})).unwrap()["data"],
        filtered["data"]
    );
    s.request("board.pour", json!({"remove_islands":false}))
        .unwrap();
    assert_eq!(
        s.request("document.get", json!({})).unwrap()["data"],
        before["data"]
    );
    let empty = s
        .request(
            "board.pour",
            json!({"net":"FLOAT","layer":"Bottom Layer","remove_islands":true}),
        )
        .unwrap();
    assert_eq!(empty["triangles"], 0);
    assert_eq!(empty["removed_islands"], 1);
}

#[test]
fn spatial_nearest_matches_exact_brute_force_for_extreme_points_and_ties() {
    use num_bigint::BigInt;
    let mut sample = nodes(
        &board((0..8).map(|i| pad(&i.to_string(), 0, 0, "F.Cu")).collect()),
        &mut BTreeSet::new(),
    );
    for (i, n) in (0_i64..).zip(sample.iter_mut()) {
        n.anchors = (0..9)
            .map(|j| [(j * 13 + i * 3) % 17, (j * 7 + i * 4) % 19])
            .collect();
    }
    sample[0].anchors = vec![[i64::MIN, i64::MIN]];
    sample[1].anchors = vec![[i64::MAX, i64::MAX], [i64::MAX, i64::MAX - 1]];
    for (left, right) in [
        (vec![0], vec![1]),
        (vec![2, 3, 4], vec![5, 6, 7]),
        (vec![0, 1, 2, 3], vec![4, 5]),
        (vec![5, 6], vec![0, 1, 2, 3]),
    ] {
        let edge = Index::new(&sample, &left).nearest(&Index::new(&sample, &right));
        let mut expected = Vec::new();
        for &from in &left {
            for &to in &right {
                for &a in &sample[from].anchors {
                    for &b in &sample[to].anchors {
                        let dx = BigInt::from(a[0].abs_diff(b[0]));
                        let dy = BigInt::from(a[1].abs_diff(b[1]));
                        expected.push((&dx * &dx + &dy * &dy, from, to, a, b));
                    }
                }
            }
        }
        let (_, from, to, a, b) = expected.into_iter().min().unwrap();
        assert_eq!((edge.from, edge.to, edge.a, edge.b), (from, to, a, b));
    }
}

#[test]
fn intentional_open_pads_and_npth_do_not_mask_other_floating_copper() {
    let marked = json!({"id":"marked","type":"pad","net":"","intentional_nc":true,"x":0,"y":0,"w":500_000,"h":500_000});
    let hole = json!({"id":"npth","type":"pad","mount":"np_thru_hole","drill":600_000,"x":0,"y":0});
    assert_eq!(
        inspect(&board(vec![marked.clone(), hole.clone()]))["complete"],
        true
    );
    for extra in [
        json!({"id":"pad","type":"pad","net":"","x":0,"y":0}),
        json!({"id":"via","type":"via","intentional_nc":true,"x":0,"y":0}),
        json!({"id":"track","type":"track","layers":[],"x":0,"y":0}),
        json!({"id":"plated","type":"pad","mount":"np_thru_hole","drill":600_000,"plated":true,"x":0,"y":0}),
    ] {
        let report = inspect(&board(vec![marked.clone(), hole.clone(), extra]));
        assert_eq!(report["complete"], false);
        assert_eq!(report["limitations"].as_array().unwrap().len(), 1);
    }
    // An NC flag must not bypass physical contact rules.
    let mut errors = Vec::new();
    geometry::check_copper(
        &[marked, pad("active", 0, 0, "Top Layer")],
        &json!({}),
        &mut errors,
    );
    assert!(errors.iter().any(|e| e["code"] == "COPPER_SHORT"));
}

#[test]
fn sheet_to_pcb_and_eco_sync_explicit_and_electrical_nc_intent() {
    let (_home, mut s) = crate::design::parts::fixture();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    s.request("parts.place", json!({"part_id":"JST_SH_02","x":0,"y":0}))
        .unwrap();
    s.request(
        "parts.place",
        json!({"part_id":"AP2112K-3.3","x":40_000_000,"y":0}),
    )
    .unwrap();
    let sheet = s.request("document.get", json!({})).unwrap();
    let pin = sheet["data"]["objects"][0]["pins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["number"] == "MP")
        .unwrap();
    s.request(
        "object.add",
        json!({"object":{"id":"mark","type":"no_connect","x":pin["x"],"y":pin["y"]}}),
    )
    .unwrap();
    let pcb = s.request("sheet.to_pcb", json!({})).unwrap();
    let board = &pcb["documents"][1];
    let intentional = |data: &Value| {
        data["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["intentional_nc"] == true)
            .map(|o| {
                assert_eq!(o["net"], "");
                o["name"].as_str().unwrap().to_owned()
            })
            .collect::<Vec<_>>()
    };
    let initial = intentional(&board["data"]);
    assert_eq!(initial, ["J1-MP", "J1-MP@2", "U1-4"]);
    assert_eq!(inspect(&board["data"])["complete"], true);
    let params = json!({"document_id":sheet["id"],"board_id":board["id"]});
    assert_eq!(
        s.request("sheet.eco", params.clone()).unwrap()["changes"],
        json!([])
    );
    for remove in [true, false] {
        if remove {
            s.request(
                "object.remove",
                json!({"document_id":sheet["id"],"id":"mark"}),
            )
            .unwrap();
        } else {
            s.request("document.undo", json!({"document_id":sheet["id"]}))
                .unwrap();
        }
        let preview = s.request("sheet.eco", params.clone()).unwrap();
        assert_eq!(
            preview["changes"],
            json!([{"action":"update","reference":"J1"}])
        );
        let mut apply = params.clone();
        apply["board_revision"] = preview["board_revision"].clone();
        apply["expected_revision"] = preview["sheet_revision"].clone();
        let changed = s.request("sheet.apply_eco", apply).unwrap();
        let data = &changed["documents"][1]["data"];
        if remove {
            assert_eq!(intentional(data), ["U1-4"]);
            for mp in data["objects"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|o| o["number"] == "MP")
            {
                assert!(mp.get("intentional_nc").is_none());
                assert!(!mp["net"].as_str().unwrap().is_empty());
            }
        } else {
            assert_eq!(intentional(data), initial);
            assert_eq!(data, &board["data"]);
        }
        assert_eq!(inspect(data)["complete"], true);
        assert_eq!(
            s.request("sheet.eco", params.clone()).unwrap()["changes"],
            json!([])
        );
    }
}

#[test]
fn equal_airwire_count_cannot_hide_swapping_the_connected_pad() {
    let before = board(vec![
        pad("left", -500_000, 0, "Top Layer"),
        pad("right", 4_500_000, 0, "Top Layer"),
        json!({"id":"via","net":"SIGNAL","type":"via","diameter":600_000,"drill":300_000,"x":0,"y":0,"layers":["Top Layer","Bottom Layer"]}),
    ]);
    let mut after = before.clone();
    after["objects"][2]["x"] = 4_000_000.into();
    assert_eq!(
        inspect(&before)["unconnected_count"],
        inspect(&after)["unconnected_count"]
    );
    assert!(
        preserves_connections(&before, &after)
            .unwrap_err()
            .contains("SIGNAL")
    );
    after["objects"].as_array_mut().unwrap().push(json!({
        "id":"link","net":"SIGNAL","type":"track","x":-500_000,"y":0,"x2":4_000_000,"y2":0,"width":200_000,"layer":"F.Cu"
    }));
    preserves_connections(&before, &after).unwrap();
}

#[test]
fn collapsing_link_must_preserve_surviving_contacts_across_layers() {
    let before = board(vec![
        pad("top", 0, 0, "Top Layer"),
        pad("bottom", 2_000_000, 0, "Bottom Layer"),
        json!({"type":"via","id":"via","net":"SIGNAL","x":0,"y":0,"diameter":600_000,"layers":["Top Layer","Bottom Layer"]}),
        json!({"type":"track","id":"link","net":"SIGNAL","x":0,"y":0,"x2":2_000_000,"y2":0,"width":200_000,"layer":"Bottom Layer"}),
    ]);
    let mut after = before.clone();
    after["objects"].as_array_mut().unwrap().pop();
    assert!(preserves_connections(&before, &after).is_err());
    after["objects"][1]["x"] = 0.into();
    preserves_connections(&before, &after).unwrap();
    after["objects"][2]["layers"] = json!(["Top Layer"]);
    assert!(preserves_connections(&before, &after).is_err());
}

#[test]
fn refilled_mesh_connectivity_is_checked_without_pinning_each_triangle() {
    let before = board(vec![
        pad("left", 0, 0, "Top Layer"),
        pad("right", 5_000_000, 0, "Top Layer"),
        json!({"type":"zone","id":"z","net":"SIGNAL","layer":"F.Cu","filled":true,"filled_polygons":[
            [[0,-1_000_000],[5_000_000,-1_000_000],[0,1_000_000]],
            [[0,1_000_000],[5_000_000,-1_000_000],[5_000_000,1_000_000]]
        ]}),
    ]);
    let mut after = before.clone();
    after["objects"][2]["filled_polygons"]
        .as_array_mut()
        .unwrap()
        .reverse();
    preserves_connections(&before, &after).unwrap();
    after["objects"][2]["filled_polygons"] = json!([]);
    assert!(preserves_connections(&before, &after).is_err());
}

#[test]
fn preserve_observes_custom_contours_and_does_not_require_existing_islands_to_merge() {
    let mut custom = pad("custom", 0, 0, "Top Layer");
    custom["contours"] = json!([
        [[0, 0], [10, 0], [0, 10]],
        [[2_000_000, 0], [2_000_010, 0], [2_000_000, 10]]
    ]);
    let before = board(vec![
        custom,
        pad("left", 0, 0, "Top Layer"),
        pad("right", 2_000_000, 0, "Top Layer"),
    ]);
    let mut after = before.clone();
    after["objects"][1]["x"] = 100_000.into();
    preserves_connections(&before, &after).unwrap();
    after["objects"][2]["x"] = 0.into();
    assert!(preserves_connections(&before, &after).is_err());
}
