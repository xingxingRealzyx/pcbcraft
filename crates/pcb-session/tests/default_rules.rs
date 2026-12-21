#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

#[test]
fn new_boards_and_project_templates_use_the_packaged_default() {
    let preset: Value = serde_json::from_str(include_str!("../../../rules/default.json")).unwrap();
    assert_eq!(preset["format"], "pcbcraft-rules");
    assert_eq!(preset["version"], 1);
    assert_eq!(preset["rules"]["avoid_right_angles"], true);
    assert_eq!(preset["rules"]["pair_channel_protection"], true);
    assert_eq!(preset["rules"]["pair_channel_clearance"], 300_000);
    let mut session = DesignSession::default();
    session
        .request("document.new", json!({"kind":"pcb"}))
        .unwrap();
    let board = session.request("document.get", json!({})).unwrap();
    assert_eq!(board["data"]["rules"], preset["rules"]);
    let project = session
        .request(
            "project.create",
            json!({"name":"Default","template":"two_layer"}),
        )
        .unwrap();
    let docs = project["documents"].as_array().unwrap();
    let board = docs.iter().find(|doc| doc["kind"] == "pcb").unwrap();
    let board = session
        .request("document.get", json!({"id":board["id"]}))
        .unwrap();
    assert_eq!(board["data"]["rules"], preset["rules"]);
}
