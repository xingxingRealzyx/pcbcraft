//! Fixtures for routing and analysis of pre-library PCBs. Load legacy
//! footprints only through the native file reader. Keep exercising the public
//! editing path for fixtures containing just copper and other primitives.
use pcb_session::design::{DesignSession, write_new_document};
use serde_json::{Value, json};

pub fn populate(s: &mut DesignSession, objects: Value) {
    let Value::Array(mut items) = objects else {
        panic!("expected a fixture object list");
    };
    if !items.iter().any(|obj| obj["type"] == "footprint") {
        s.request("object.add_many", json!({"objects":items}))
            .unwrap();
        return;
    }
    let mut data = s.request("document.get", json!({})).unwrap()["data"].take();
    for obj in &mut items {
        if obj.get("id").is_none() {
            obj["id"] = json!(uuid::Uuid::now_v7().to_string());
        }
    }
    data["objects"].as_array_mut().unwrap().extend(items);
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("Legacy.PcbDoc");
    write_new_document(&path, "pcb", "Legacy", &data).unwrap();
    s.request("document.close", json!({"discard":true}))
        .unwrap();
    s.request("document.open", json!({"path":path})).unwrap();
}
