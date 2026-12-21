#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn pad(name: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"id":format!("p{name}"),"type":"pad","name":name,"net":net,"x":x*1_000_000,"y":y*1_000_000,
        "w":400_000,"h":400_000,"shape":"rect","layer":"Top Layer"})
}
fn track(name: &str, net: &str, y: i64, x2: i64) -> Value {
    json!({"id":name,"type":"track","net":net,"x":0,"x2":x2*1_000_000,"y":y*1_000_000,"y2":y*1_000_000,
        "layer":"Top Layer","width":200_000})
}
fn setup() -> DesignSession {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    s.request(
        "object.add_many",
        json!({"objects":[
            pad("feed","A",0,0),pad("reg-in","A",5,0),pad("ext","A",10,0),track("trunk","A",0,10),
            pad("reg-out","B",0,2),pad("IC","B",5,2),track("local","B",2,5),
            pad("usb","C",0,4),pad("diode","C",5,4),track("spare","C",4,5),
            pad("alt","B",10,2),json!({"id":"return","net":"B","type":"track","x":5_000_000,
            "x2":10_000_000,"y":2_000_000,"y2":2_000_000,"width":200_000,"layer":"Top Layer"})
        ]}),
    )
    .unwrap();
    s
}
fn request() -> Value {
    json!({"mode":"rails","rail_cases":[{"net":"A","source":"feed"},{"net":"B","source":"reg-out",
        "loads":[{"pad":"IC","current_a":0.2}]},{"net":"C","source":"usb"},
        {"net":"B","source":"alt","loads":[{"pad":"IC","current_a":0.2}]}],
        "rail_links":[{"input":"reg-in","output":"reg-out","ratio":1.5,"quiescent_a":0.01},{"input":"diode","output":"alt"}],
        "rail_loads":[{"pad":"ext","current_a":0.1}],"max_drop_mv":50.})
}
fn reports(s: &mut DesignSession, p: Value) -> Value {
    s.request("board.simulate", p).unwrap()["rails"].take()
}
#[test]
fn load_accumulation_alternative_feeds_and_readonly() {
    let mut s = setup();
    let before = s.request("document.get", json!({})).unwrap();
    let r = reports(&mut s, request());
    assert_eq!(r["complete"], true);
    assert_eq!(r["passed"], true);
    assert_eq!(r["runs"].as_array().unwrap().len(), 2);
    let arrays = r["scenarios"].as_array().unwrap();
    for (i, expected) in [0.41, 0.1].into_iter().enumerate() {
        let current = r["runs"][i]["scenario_indices"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| &arrays[k.as_u64().unwrap() as usize])
            .find(|v| v["net"] == "A")
            .unwrap()["total_current_a"]
            .as_f64()
            .unwrap();
        assert!((current - expected).abs() < 1e-10);
    }
    let trunk = r["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["object_id"] == "trunk")
        .unwrap();
    assert!((trunk["current_a"].as_f64().unwrap() - 0.41).abs() < 1e-10);
    assert!(
        r["paths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v["source"] == "usb" && v["pad"] == "IC" && v["source_traced"] == true)
    );
    assert_eq!(r["thermal_indices"], r["runs"][0]["scenario_indices"]);
    assert_eq!(before, s.request("document.get", json!({})).unwrap());
}
#[test]
fn unknown_external_load_is_not_certified_and_drop_sizes_copper() {
    let mut s = setup();
    let mut p = request();
    p["rail_loads"] = json!([]);
    p["max_drop_mv"] = json!(1.);
    let r = reports(&mut s, p);
    assert_eq!(r["passed"], false);
    assert_eq!(r["unknown_pads"], json!(["ext"]));
    assert_eq!(r["complete"], false);
    let demand = r["suggestions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["object_id"] == "local")
        .unwrap();
    // 0.2 A, 5 mm, 35 μm, 1 mV; rounded up to whole nm.
    assert!((demand["drop_width_nm"].as_f64().unwrap() - 492_600.).abs() <= 1.);
}
#[test]
fn thick_copper_reduces_estimate_and_floor_applies() {
    let mut s = setup();
    let mut p = json!({"mode":"rails","net":"B","source":"reg-out","loads":[{"pad":"IC","current_a":1.}],"max_drop_mv":1000.});
    let a = reports(&mut s, p.clone());
    let width = a["suggestions"][0]["thermal_width_nm"].as_f64().unwrap();
    assert!((290_000.0..310_000.0).contains(&width));
    p["copper_um"] = json!(70.);
    p["rail_min_width_nm"] = json!(350_000);
    let b = reports(&mut s, p);
    assert!((b["suggestions"][0]["thermal_width_nm"].as_f64().unwrap() - width / 2.).abs() <= 1.);
    assert_eq!(b["suggestions"][0]["required_width_nm"], 350_000);
}
#[test]
fn invalid_graph_loops_and_duplicate_budgets_are_rejected() {
    let mut s = setup();
    let mut p = request();
    p["rail_links"][1] = json!({"input":"IC","output":"feed"});
    assert!(s.request("board.simulate", p).unwrap_err().contains("回环"));
    let mut p = request();
    p["rail_loads"] = json!([{"pad":"reg-in","current_a":0.05}]);
    assert!(
        s.request("board.simulate", p)
            .unwrap_err()
            .contains("重复计流")
    );
    let mut p = request();
    p["rail_loads"][0]["current_a"] = json!(-1.);
    assert!(s.request("board.simulate", p).is_err());
}
