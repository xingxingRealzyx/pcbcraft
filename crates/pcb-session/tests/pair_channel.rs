#![cfg(not(target_arch = "wasm32"))]

#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, p: Value) -> Value {
    s.request(method, p)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn board(objects: Vec<Value>, rules: Value) -> DesignSession {
    let mut s = DesignSession::default();
    call(
        &mut s,
        "document.new",
        json!({"kind":"pcb","layer_count":4}),
    );
    call(
        &mut s,
        "board.outline",
        json!({"w":25_000_000,"h":25_000_000}),
    );
    let mut config = json!({});
    config["rules"] = rules;
    call(&mut s, "document.rules", config);
    legacy::populate(&mut s, Value::Array(objects));
    s
}

fn crossings(s: &mut DesignSession) -> Vec<Value> {
    call(s, "board.drc", json!({}))["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| {
            matches!(
                d["code"].as_str(),
                Some("PAIR_CHANNEL_CROSSING" | "PAIR_COMPONENT_CROSSING")
            )
        })
        .cloned()
        .collect()
}

fn rail(id: &str, net: &str, y: i64) -> Value {
    json!({"type":"track","id":id,"net":net,"x":-4_000_000,"y":y,
           "x2":4_000_000,"y2":y,"width":200_000,"layer":"F.Cu"})
}

fn pair() -> Value {
    json!({"name":"bus","positive":"A","negative":"B"})
}

#[test]
fn channel_requires_the_same_layer_and_a_real_parallel_overlap() {
    let mut a = rail("a", "A", 0);
    a["layer"] = json!("Top Layer");
    let mut reverse = rail("b", "B", 1_000_000);
    reverse["x"] = json!(3_000_000);
    reverse["x2"] = json!(-2_000_000);
    let mut other = rail("other", "BOTTOM", 500_000);
    other["layer"] = json!("Bottom Layer");
    let mut s = board(
        vec![
            a,
            reverse,
            rail("foreign", "DATA", 500_000),
            other,
            rail("outside", "CLK", 1_450_000),
            json!({"type":"via","id":"far","net":"GND","diameter":400_000,"drill":200_000,"x":3_500_000,"y":500_000}),
        ],
        json!({"differential_pairs":[pair()]}),
    );
    let reports = crossings(&mut s);
    assert_eq!(reports.len(), 1, "{reports:?}");
    let d = &reports[0];
    assert_eq!(d["code"], "PAIR_CHANNEL_CROSSING");
    assert_eq!(d["severity"], "error");
    assert_eq!(d["object_ids"], json!(["foreign"]));
    assert_eq!(d["pair"], "bus");
    assert_eq!(d["positive"], "A");
    assert_eq!(d["negative"], "B");
    assert_eq!(d["net"], "DATA");
    assert_eq!(d["layer"], "F.Cu");
    assert_eq!(
        d["span_nm"],
        json!([[-2_000_000, 500_000], [3_000_000, 500_000]])
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"differential_pairs":[pair()],"pair_channel_protection":false}}),
    );
    assert!(crossings(&mut s).is_empty());
}

#[test]
fn board_inference_requires_geometry_and_preserves_explicit_task_pairs() {
    let objects = vec![
        rail("a", "CAM_P", 0),
        rail("b", "CAM_N", 1_000_000),
        rail("x", "OTHER", 500_000),
    ];
    let mut s = board(objects.clone(), json!({"clearance":100_000}));
    let hit = crossings(&mut s);
    assert_eq!(hit.len(), 1);
    assert_eq!(hit[0]["pair"], "auto:CAM_P");
    let doc = call(&mut s, "document.get", json!({}));
    let review = call(
        &mut s,
        "task.create",
        json!({"expected_revision":doc["revision"],"objective":"检查差分通道","policy":{"differential_pairs":[
        {"name":"camera","positive":"CAM_P","negative":"CAM_N"}]}}),
    );
    let errors: Vec<_> = review["baseline"]["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "PAIR_CHANNEL_CROSSING")
        .collect();
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0]["pair"], "camera");
    assert_eq!(crossings(&mut s), hit);
    for (key, value) in [
        ("layer", json!("B.Cu")),
        ("y2", json!(1_500_000)),
        ("net", json!("OTHER_N")),
        ("width", json!(250_000)),
    ] {
        let mut invalid = objects.clone();
        invalid[1][key] = value;
        assert!(crossings(&mut board(invalid, json!({}))).is_empty());
    }
}

#[test]
fn diagonal_window_is_not_its_bounding_box_and_respects_blind_vias() {
    let line = |id: &str, offset: i64| {
        json!({"id":id,"type":"track","net":id,"layer":"F.Cu","width":200_000,
      "x":-4_000_000,"x2":4_000_000,"y":-4_000_000+offset,"y2":4_000_000+offset})
    };
    let via = |id: &str, x: i64, y: i64, side: &str| {
        json!({"type":"via","id":id,"net":"CTRL","diameter":350_000,
        "drill":150_000,"layer":side,"end_layer":"B.Cu","x":x,"y":y})
    };
    let mut s = board(
        vec![
            line("A", 0),
            line("B", 1_200_000),
            via("inside", 0, 600_000, "F.Cu"),
            via("blind", 1_000_000, 1_600_000, "In1.Cu"),
            via("outside", -2_000_000, 2_000_000, "F.Cu"),
        ],
        json!({"differential_pairs":[pair()]}),
    );
    let reports = crossings(&mut s);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert_eq!(reports[0]["object_id"], "inside");
    assert_eq!(reports[0]["span_nm"], json!([[0, 600_000], [0, 600_000]]));
}

fn series(two_parts: bool) -> Vec<Value> {
    let mut objects = vec![rail("ctrl", "CTRL", 0)];
    for (id, x) in if two_parts {
        vec![("R8", -600_000), ("R9", 600_000)]
    } else {
        vec![("L1", 0)]
    } {
        objects.push(json!({"id":id,"name":id,"type":"footprint","x":x,"y":0,"layer":"Top Layer"}));
    }
    for (net, parent, x, y) in [
        ("A", "R8", -600_000, -800_000),
        ("C", "R8", -600_000, 800_000),
        ("B", "R9", 600_000, -800_000),
        ("D", "R9", 600_000, 800_000),
    ] {
        let owner = if two_parts { parent } else { "L1" };
        objects.push(
            json!({"id":net,"type":"pad","net":net,"parent":owner,"layer":"F.Cu",
            "x":x,"y":y,"w":800_000,"h":1_000_000,"rotation":90,"shape":"rect"}),
        );
    }
    objects
}

#[test]
fn two_passives_and_one_choke_protect_only_the_open_slot() {
    let rules = json!({"differential_pairs":[pair(),{"name":"continuation","positive":"C","negative":"D"}]});
    for two in [true, false] {
        let mut objects = series(two);
        let expected = if two {
            json!(["R8", "R9"])
        } else {
            json!(["L1"])
        };
        let result = crossings(&mut board(objects.clone(), rules.clone()));
        assert_eq!(result.len(), 1, "{result:?}");
        assert_eq!(result[0]["code"], "PAIR_COMPONENT_CROSSING");
        assert_eq!(result[0]["severity"], "warning");
        assert_eq!(result[0]["net"], "CTRL");
        assert_eq!(result[0]["protected_refs"], expected);
        assert_eq!(
            result[0]["span_nm"],
            json!([[-1_100_000, 0], [1_100_000, 0]])
        );
        for net in ["A", "B", "C", "D"] {
            objects[0]["net"] = json!(net);
            assert!(crossings(&mut board(objects.clone(), rules.clone())).is_empty());
        }
        objects[0]["net"] = json!("CTRL");
        objects[0]["layer"] = json!("B.Cu");
        assert!(crossings(&mut board(objects.clone(), rules.clone())).is_empty());
        objects[0]["layer"] = json!("F.Cu");
        objects[1]["name"] = json!("J1");
        assert!(crossings(&mut board(objects, rules.clone())).is_empty());
    }
    let mut shunt = series(true);
    for o in &mut shunt {
        if o["net"] == "C" || o["net"] == "D" {
            o["net"] = json!("GND");
        }
    }
    assert!(crossings(&mut board(shunt, rules)).is_empty());
}

#[test]
fn drawing_the_last_leg_cannot_enclose_an_existing_net() {
    let mut s = board(
        vec![rail("a", "A", 0), rail("x", "OTHER", 500_000)],
        json!({"differential_pairs":[pair()]}),
    );
    let before = call(&mut s, "document.get", json!({}));
    for preview in [true, false] {
        let result = call(
            &mut s,
            "board.route",
            json!({"net":"B","width":200_000,"preview":preview,
            "start":{"x":-4_000_000,"y":1_000_000},"end":{"x":4_000_000,"y":1_000_000}}),
        );
        assert_eq!(result["routed"], false, "{result}");
        assert_eq!(result["diagnostics"][0]["code"], "PAIR_CHANNEL_CROSSING");
        assert_eq!(result["diagnostics"][0]["object_id"], "x");
        assert_eq!(call(&mut s, "document.get", json!({})), before);
    }
    call(
        &mut s,
        "object.add",
        json!({"object":rail("b","B",1_000_000)}),
    );
    let result = call(
        &mut s,
        "board.route",
        json!({"net":"NEW","width":200_000,
       "start":{"x":-4_000_000,"y":3_000_000},"end":{"x":4_000_000,"y":3_000_000}}),
    );
    assert_eq!(result["routed"], true, "{result}");
}

#[test]
fn unrouted_continuations_need_matching_names_polarity_and_verified_inputs() {
    for (positive, negative, expected) in [
        ("TAIL_DP", "TAIL_DM", 1),
        ("TAIL_DM", "TAIL_DP", 0),
        ("TAIL_DP", "OTHER_DM", 0),
        ("VIN+", "VIN-", 0),
    ] {
        let mut objects = series(true);
        for o in &mut objects {
            if o["net"] == "C" {
                o["net"] = json!(positive);
            }
            if o["net"] == "D" {
                o["net"] = json!(negative);
            }
        }
        assert!(crossings(&mut board(objects.clone(), json!({}))).is_empty());
        let mut s = board(objects, json!({"differential_pairs":[pair()]}));
        assert_eq!(crossings(&mut s).len(), expected, "{positive} {negative}");
    }
}
