use super::{Value, engineering, json, rebuild_pours};

fn board() -> Value {
    let outline = json!([
        [0, 0],
        [12_000_000, 0],
        [12_000_000, 9_000_000],
        [0, 9_000_000]
    ]);
    let mut data = json!({
        "objects":[
            {"id":"board","type":"outline","x":6_000_000,"y":4_500_000,"points":outline},
            {"id":"bottom","type":"zone","net":"GND","x":6_000_000,"y":4_500_000,
                "layer":"B.Cu","points":outline,"remove_islands":false,"locked":true},
            {"id":"top","type":"zone","net":"GND","x":6_000_000,"y":4_500_000,
                "layer":"F.Cu","points":outline,"remove_islands":false},
            {"id":"reserve","type":"zone","net":"VCC","x":6_000_000,"y":4_500_000,
                "layer":"F.Cu","priority":1,"remove_islands":false,
                "points":[[3_000_000,3_000_000],[9_000_000,3_000_000],[9_000_000,6_000_000],[3_000_000,6_000_000]]}
        ]
    });
    engineering::refill(&mut data).unwrap();
    data
}

fn omit(zone: &mut Value) {
    assert!(
        zone.as_object_mut()
            .unwrap()
            .remove("filled_polygons")
            .is_some()
    );
}

#[test]
fn omitted_copper_round_trips_with_priorities_and_locked_planes() {
    let original = board();
    let mut data = original.clone();
    for zone in &mut data["objects"].as_array_mut().unwrap()[1..] {
        omit(zone);
    }
    rebuild_pours(&mut data).unwrap();
    assert_eq!(data, original);
    rebuild_pours(&mut data).unwrap();
    assert_eq!(data, original);
}

#[test]
fn restore_does_not_replace_unfilled_or_retained_zones() {
    let mut original = board();
    omit(&mut original["objects"][1]);
    original["objects"][1]["filled"] = json!(false);
    original["objects"][2]["filled_polygons"] = json!([]);
    let mut data = original.clone();
    omit(&mut data["objects"][3]);
    rebuild_pours(&mut data).unwrap();
    assert_eq!(data, original);
}

#[test]
fn failed_restoration_is_atomic() {
    let mut data = board();
    omit(&mut data["objects"][1]);
    omit(&mut data["objects"][2]);
    data["objects"][3]["priority"] = json!(0);
    let original = data.clone();
    assert!(rebuild_pours(&mut data).is_err());
    assert_eq!(data, original);
}

#[test]
fn imported_geometry_cannot_be_regenerated() {
    let mut data = board();
    data["imported_kicad"] = json!(true);
    omit(&mut data["objects"][1]);
    let original = data.clone();
    assert!(rebuild_pours(&mut data).is_err());
    assert_eq!(data, original);
}

#[test]
fn non_reproducible_geometry_is_preserved_verbatim() {
    use crate::design::{DesignFile, read_design, write_project_document};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Manual.PcbDoc");
    let mut data = board();
    // A hand-authored region can be valid without matching the current fill engine.
    data["objects"][1]["filled_polygons"] = json!([[[10, 10], [20, 10], [10, 20]]]);
    let doc = DesignFile::new("pcb", "Manual.PcbDoc".to_owned(), data);
    write_project_document(&path, &doc, dir.path()).unwrap();
    let raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        raw["data"]["objects"][1]["filled_polygons"],
        doc.data["objects"][1]["filled_polygons"]
    );
    assert_eq!(read_design(&path).unwrap().data, doc.data);
}

#[test]
fn project_resave_preserves_revision_and_rejects_stale_geometry() {
    use crate::design::{DesignFile, read_design, storage, write_project_document};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Fill.PcbDoc");
    let mut doc = DesignFile::new("pcb", "Fill.PcbDoc".to_owned(), board());
    write_project_document(&path, &doc, dir.path()).unwrap();
    let old = std::fs::read(&path).unwrap();
    doc.revision += 1;
    let saved = storage::persist(&path, &doc, Some(&old)).unwrap();
    let raw: Value = serde_json::from_slice(&saved).unwrap();
    assert_eq!(raw["version"], 2);
    let hydrated = read_design(&path).unwrap();
    assert_eq!(hydrated.revision, 1);
    assert_eq!(hydrated.data, doc.data);
    assert!(storage::persist(&path, &doc, Some(&old)).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), saved);
    for key in ["input", "mesh", "orphan"] {
        let mut corrupt = raw.clone();
        match key {
            "input" => corrupt["data"]["objects"][1]["clearance"] = json!(125_000),
            "mesh" => corrupt["storage"]["pours"]["mesh"] = json!("1".repeat(64)),
            _ => corrupt["storage"]["pours"] = Value::Null,
        }
        std::fs::write(&path, serde_json::to_vec(&corrupt).unwrap()).unwrap();
        assert!(read_design(&path).is_err());
    }
}

#[test]
fn collection_uses_one_snapshot_and_never_follows_an_arbitrary_path() {
    use crate::design::{DesignFile, read_design, write_project_document};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let data = json!({"objects":[], "models":{"m":{"resources":{"symbol.json":"snapshot"}}}});
    let doc = DesignFile::new("sch", "Sheet.SchDoc".to_owned(), data);
    for id in ["one", "two"] {
        let folder = root.join(id);
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Sheet.SchDoc");
        write_project_document(&path, &doc, root).unwrap();
        assert_eq!(read_design(&path).unwrap().data, doc.data);
    }
    assert_eq!(std::fs::read_dir(root.join("models")).unwrap().count(), 1);
    let path = root.join("two/Sheet.SchDoc");
    let mut raw: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["storage"]["models"]["m"] = json!("../../one/Sheet.SchDoc");
    std::fs::write(&path, serde_json::to_vec(&raw).unwrap()).unwrap();
    assert!(read_design(&path).is_err());
    assert!(read_design(&root.join("one/Sheet.SchDoc")).is_ok());
}
