#![cfg(not(target_arch = "wasm32"))]

#[path = "support/legacy.rs"]
mod legacy;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|e| panic!("{method}: {e}"))
}

fn load(s: &mut DesignSession) {
    run(s, "document.new", json!({"kind":"pcb"}));
    legacy::populate(
        s,
        json!([
            {"type":"footprint","id":"f","x":200,"y":100,"layer":"F.Cu","rotation":90,
            "paste_apertures":[{"layer":"B.Paste","points_nm":[[3,1],[7,3],[5,8]]}]},
            {"type":"pad","id":"one","parent":"f","x":180,"y":130,"layer":"F.Cu",
             "rotation":125,"number":"1","net":"data","w":40,"h":80,"drill":10,"drill_x":10,"drill_y":20},
            {"type":"pad","id":"two","parent":"f","x":170,"y":80,"layer":"B.Cu","number":"2",
             "net":"clock","rotation":15,"w":80,"h":30},
            {"type":"silk","id":"edge","parent":"f","x":180,"y":130,"x2":170,"y2":80,"layer":"F.SilkS"},
            {"type":"pad","id":"free","x":180,"y":130,"w":50,"h":60,"layer":"F.Cu"}
        ]),
    );
}
fn get(s: &mut DesignSession) -> Value {
    run(s, "object.list", json!({}))["objects"].clone()
}
#[test]
fn rotated_instance_mirrors_local_x_and_preserves_connectivity() {
    let mut s = DesignSession::default();
    load(&mut s);
    let original = get(&mut s);
    run(
        &mut s,
        "object.update_many",
        json!({"updates":[{"id":"f","changes":{"x":300,"y":-50,"layer":"B.Cu","rotation":-90}}]}),
    );
    let result = get(&mut s);
    let p = &result[1];
    assert_eq!(p["x"], 320);
    assert_eq!(p["y"], -20);
    assert_eq!(p["rotation"], 235);
    assert_eq!(p["layer"], "B.Cu");
    for key in [
        "id", "parent", "number", "net", "w", "h", "drill", "drill_x", "drill_y",
    ] {
        assert_eq!(p[key], original[1][key]);
    }
    assert_eq!(result[2]["x"], 330);
    assert_eq!(result[2]["y"], -70);
    assert_eq!(result[2]["rotation"], 345);
    assert_eq!(result[2]["layer"], "F.Cu");
    assert_eq!(result[3]["layer"], "B.SilkS");
    assert_eq!(result[3]["x2"], 330);
    assert_eq!(result[3]["y2"], -70);
    assert_eq!(result[4], original[4]);
    assert_eq!(
        result[0]["paste_apertures"],
        json!([{"layer":"F.Paste","points_nm":[[-3,1],[-7,3],[-5,8]]}])
    );
    run(
        &mut s,
        "object.update",
        json!({"id":"f","changes":{"x":200,"y":100,"layer":"F.Cu","rotation":90}}),
    );
    assert_eq!(get(&mut s), original);
}

#[test]
fn locked_child_aborts_flip_without_changing_the_rest() {
    let mut s = DesignSession::default();
    load(&mut s);
    run(
        &mut s,
        "object.update",
        json!({"id":"two","changes":{"locked":true}}),
    );
    let original = get(&mut s);
    assert!(
        s.request(
            "object.update",
            json!({"id":"f","changes":{"layer":"Bottom Layer"}})
        )
        .is_err()
    );
    assert_eq!(get(&mut s), original);
}
