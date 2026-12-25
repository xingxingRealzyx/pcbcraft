#![cfg(not(target_arch = "wasm32"))]

#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn part(id: &str, side: &str, x: i64, y: i64, angle: i64) -> Value {
    json!({"id":id,"type":"footprint","name":id,"x":x,"y":y,"layer":side,"rotation":angle,"w":4_000_000,"h":1_000_000})
}
fn check(objects: &Value) -> Value {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    s.request("board.outline", json!({"w":30_000_000,"h":15_000_000}))
        .unwrap();
    legacy::populate(&mut s, objects.clone());
    let report = s.request("board.drc", json!({})).unwrap();
    assert_eq!(s.request("document.validate", json!({})).unwrap(), report);
    report
}
fn violations(report: &Value) -> Vec<&Value> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|i| i["code"] == "FOOTPRINT_OVERLAP")
        .collect()
}

#[test]
fn same_face_aliases_and_rotations_produce_a_locatable_estimate() {
    let report = check(&json!([
        part("U1", "Top Layer", 0, 0, 0),
        part("C1", "F.Cu", 2_300_000, 0, 90)
    ]));
    let all = violations(&report);
    assert_eq!(all.len(), 1, "{report}");
    let issue = all[0];
    assert_eq!(issue["severity"], "warning");
    assert_eq!(issue["estimated"], true);
    assert_eq!(issue["layer"], "F.Cu");
    assert_eq!(issue["object_ids"], json!(["U1", "C1"]));
    assert_eq!(issue["locations_nm"], json!([[0, 0], [2_300_000, 0]]));
    assert_eq!(issue["references"], json!(["U1", "C1"]));
    assert!((issue["penetration_nm"].as_f64().unwrap() - 200_000.).abs() < 1e-6);
    assert_eq!(report["valid"], true);
}

#[test]
fn no_false_positive_for_intersecting_axis_aligned_bounds_or_tangency() {
    let diagonal = part("U1", "F.Cu", 0, 0, 45);
    let separate = part("U2", "F.Cu", -800_000, 800_000, 225);
    assert!(violations(&check(&json!([diagonal, separate]))).is_empty());
    let overlapping = part("U3", "F.Cu", -600_000, 600_000, -135);
    assert_eq!(violations(&check(&json!([diagonal, overlapping]))).len(), 1);
    let horizontal = part("U4", "F.Cu", 0, 0, 0);
    let tangent = part("U5", "F.Cu", 2_500_000, 0, -90);
    assert!(violations(&check(&json!([horizontal, tangent]))).is_empty());
    let one_nm_inside = part("U6", "F.Cu", 2_499_999, 0, 270);
    assert_eq!(
        violations(&check(&json!([horizontal, one_nm_inside]))).len(),
        1
    );
}

#[test]
fn declared_body_wins_over_estimate_and_offsets_rotate_and_mirror() {
    let mut a = part("U1", "Top", 0, 0, 90);
    let mut b = part("U2", "top_copper", 0, 3_200_000, 0);
    a["body_size_nm"] = json!([1_000_000, 1_000_000]);
    a["body_offset_nm"] = json!([2_500_000, 0]);
    b["body_size_nm"] = json!([1_000_000, 1_000_000]);
    let report = check(&json!([a, b]));
    let all = violations(&report);
    assert_eq!(all.len(), 1, "{report}");
    assert_eq!(all[0]["severity"], "error");
    assert_eq!(all[0]["estimated"], false);
    assert_eq!(report["valid"], false);
    a["layer"] = json!("Bottom Layer");
    assert!(violations(&check(&json!([a, b]))).is_empty());
    b["layer"] = json!("B.Cu");
    assert!(violations(&check(&json!([a, b]))).is_empty());
    b["y"] = json!(-3_200_000);
    assert_eq!(violations(&check(&json!([a, b]))).len(), 1);
    b["y"] = json!(0);
    assert!(violations(&check(&json!([a, b]))).is_empty());
}

#[test]
fn skip_absent_bodies_dnp_and_opposite_faces_without_guessing_from_pads() {
    let a = part("U1", "F.Cu", 0, 0, 0);
    let b = part("U2", "bottom_copper", 0, 0, 0);
    let mut c = part("U3", "F.Cu", 0, 0, 0);
    c["dnp"] = json!(true);
    let d = json!({"id":"f","type":"footprint","name":"R1","x":0,"y":0,"layer":"F.Cu"});
    let pad = json!({"id":"p","type":"pad","parent":"f","layer":"F.Cu","x":0,"y":0,"w":1_000_000,"h":1_000_000,"net":"N"});
    assert!(violations(&check(&json!([a, b, c, d, pad]))).is_empty());
}

#[test]
fn package_preview_holds_estimated_and_declared_overlaps_without_changing_severity() {
    let mut a = part("U2", "F.Cu", 0, 0, 0);
    let mut b = part("C22", "F.Cu", 3_000_000, 0, 0);
    for declared in [false, true] {
        if declared {
            a["body_size_nm"] = json!([4_000_000, 1_000_000]);
            b["body_size_nm"] = json!([4_000_000, 1_000_000]);
        }
        let mut s = DesignSession::default();
        s.request("document.new", json!({"kind":"pcb"})).unwrap();
        s.request("board.outline", json!({"w":30_000_000,"h":15_000_000}))
            .unwrap();
        legacy::populate(
            &mut s,
            json!([a,b,
                {"id":"p","type":"pad","name":"U2-1","parent":"U2","number":"1","x":0,"y":0,"layer":"F.Cu","net":"A","w":800_000,"h":800_000},
                {"id":"q","type":"pad","name":"C22-1","parent":"C22","number":"1","x":3_000_000,"y":0,"layer":"F.Cu","net":"B","w":800_000,"h":800_000}
            ]),
        );
        for strict in [false, true] {
            let preview = s
                .request(
                    "board.export",
                    json!({"format":"release","preview":true,"block_warnings":strict}),
                )
                .unwrap();
            let inspection = &preview["manifest"]["inspection"];
            assert_eq!(violations(inspection).len(), 1, "{inspection}");
            assert_eq!(
                violations(inspection)[0]["severity"],
                if declared { "error" } else { "warning" }
            );
            assert_eq!(
                preview["ready"], false,
                "legacy parts need binding even in warning mode"
            );
            assert!(preview["parts_error"].is_string());
            assert_eq!(preview["manifest"]["block_warnings"], true);
            assert_eq!(preview["manifest"]["requested_block_warnings"], strict);
        }
    }
}

#[test]
fn reject_invalid_explicit_dimensions_before_commit() {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    let obj = part("U1", "F.Cu", 0, 0, 0);
    legacy::populate(&mut s, json!([obj]));
    let initial = s.request("document.get", json!({})).unwrap();
    for dims in [
        json!([1]),
        json!([0, 10]),
        json!([-10, 10]),
        json!([1.5, 10]),
        json!([10, 2_000_000_001]),
    ] {
        let error = s
            .request(
                "object.update",
                json!({"id":"U1","changes":{"body_size_nm":dims}}),
            )
            .unwrap_err();
        assert!(error.contains("body_size_nm"), "{error}");
    }
    let state = s.request("document.get", json!({})).unwrap();
    assert_eq!(state, initial);
}
