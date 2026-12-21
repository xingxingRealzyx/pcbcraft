#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn call(s: &mut DesignSession, method: &str, params: Value) -> Value {
    s.request(method, params)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}

fn board() -> DesignSession {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "board.outline",
        json!({"w":30_000_000,"h":24_000_000}),
    );
    s
}

fn pad(id: &str, net: &str, [x, y]: [i64; 2], size: i64) -> Value {
    json!({"type":"pad","id":id,"net":net,"layer":"F.Cu","x":x,"y":y,"w":size,"h":size})
}

fn check(s: &mut DesignSession, result: &Value) {
    assert_eq!(result["committed"], true, "{}", result["diagnostics"]);
    for key in ["segments", "moved_objects"] {
        for o in result[key].as_array().unwrap() {
            let dx = o["x"].as_i64().unwrap().abs_diff(o["x2"].as_i64().unwrap());
            let dy = o["y"].as_i64().unwrap().abs_diff(o["y2"].as_i64().unwrap());
            assert_eq!(o["width"], 200_000);
            assert!(dx == 0 || dy == 0 || dx == dy);
        }
    }
    let report = call(s, "document.validate", json!({}));
    assert_eq!(report["valid"], true, "{}", report["diagnostics"]);
    assert_eq!(report["unconnected_count"], 0);
}

#[test]
fn a_shoved_crossing_clears_the_terminal_without_square_corners() {
    let mut s = board();
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            pad("a","signal",[0,0],600_000), pad("b","signal",[10_000_000,0],600_000),
            pad("c","neighbor",[5_000_000,-3_000_000],600_000), pad("d","neighbor",[5_000_000,3_000_000],600_000),
            {"id":"obstacle","type":"track","net":"neighbor","layer":"F.Cu","width":200_000,
             "x":5_000_000,"y":-3_000_000,"x2":5_000_000,"y2":3_000_000}
        ]}),
    );
    let result = call(
        &mut s,
        "board.route",
        json!({
            "mode":"shove","start":"a","end":"b","layer":"F.Cu","width":200_000
        }),
    );
    assert!(result["moved_objects"].as_array().unwrap().len() >= 3);
    check(&mut s, &result);
}

#[test]
fn repeated_normal_drags_keep_the_anchors_and_retract_the_bevels() {
    for vertical in [false, true] {
        let mut s = board();
        let at = |along: i64, normal: i64| {
            if vertical {
                [normal, along]
            } else {
                [along, normal]
            }
        };
        let mut objects = vec![];
        for (net, half, offset) in [("A", 3_000_000, 0), ("B", 5_000_000, 1_000_000)] {
            let a = at(-half, offset);
            let b = at(half, offset);
            objects.push(pad(&format!("{net}-a"), net, a, 400_000));
            objects.push(pad(&format!("{net}-b"), net, b, 400_000));
            objects.push(
                json!({"type":"track","net":net,"id":net,"width":200_000,"layer":"F.Cu",
                "x":a[0],"y":a[1],"x2":b[0],"y2":b[1]}),
            );
        }
        call(&mut s, "object.add_many", json!({"objects":objects}));
        let mut offset = 0;
        for amount in [1_000_000, 350_000, -350_000, -1_000_000] {
            let [dx, dy] = at(0, amount);
            let mut request = json!({"ids":["A"],"dx":dx,"dy":dy,"preview":true});
            let preview = call(&mut s, "board.drag_tracks", request.clone());
            request["preview"] = json!(false);
            let result = call(&mut s, "board.drag_tracks", request);
            check(&mut s, &result);
            assert_eq!(preview["segments"], result["segments"]);
            assert_eq!(preview["moved_objects"], result["moved_objects"]);
            offset += amount;
            let body = &result["segments"][0];
            assert_eq!(body["id"], "A");
            assert_eq!(body[if vertical { "x" } else { "y" }], offset);
            if offset == 0 {
                assert_eq!(result["removed_ids"].as_array().unwrap().len(), 2);
                assert_eq!(body[if vertical { "y" } else { "x" }], -3_000_000);
                assert_eq!(body[if vertical { "y2" } else { "x2" }], 3_000_000);
            } else {
                assert_eq!(result["segments"].as_array().unwrap().len(), 3);
            }
        }
    }
}
