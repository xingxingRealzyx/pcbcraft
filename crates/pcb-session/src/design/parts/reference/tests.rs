use super::super::{Value, builder, digest, json, native};
use std::{fs, path::Path};

fn fixture(dir: &Path) -> (Value, Value) {
    let path = dir.join("Demo.kicad_mod");
    fs::write(&path, r#"(footprint "J"
        (pad "A" thru_hole oval (at 1 3) (size 1.0 2.1) (drill oval 0.6 1.7) (layers "*.Cu" "*.Mask"))
        (pad "B" smd rect (at 0 0) (size 0.8 1) (layers "F.Cu" "F.Mask" "F.Paste")))"#).unwrap();
    let input = json!({"part_id":"J-test","footprint_path":path,"format":"kicad",
        "origin":{"library_id":"demo","revision":"1","manufacturer":"Vendor","mpn":"JP"}});
    let reference = json!({"format":"pcbcraft.land-reference/1","part_id":"J-test","manufacturer":"Vendor",
        "mpn":"JP","source":"Drawing 12 p1","revision":"A","tolerance_mm":0.05,
        "pads":[{"id":"A","size_mm":[1.,2.1],"drill_mm":[0.6,1.7]}]});
    (input, reference)
}

fn preview(input: &Value) -> Value {
    let mut item = input.clone();
    item["preview"] = json!(true);
    builder::preview(&item).unwrap()
}

#[test]
fn drawing_is_pinned_and_rechecked_through_native_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let (mut item, mut reference) = fixture(dir.path());
    let plain = preview(&item);
    assert_eq!(plain["land_review"]["status"], "unverified");
    let sibling = dir.path().join("Demo.land.json");
    fs::write(&sibling, reference.to_string()).unwrap();
    let checked = preview(&item);
    assert_eq!(checked["land_review"]["status"], "partial");
    assert_ne!(checked["model_key"], plain["model_key"]);
    item["expected_model_key"] = checked["model_key"].clone();
    let path = dir.path().join("Saved.PcbPart");
    let request = json!({"items":[item],"path":path,"library_id":"Test"});
    fs::remove_file(&sibling).unwrap();
    assert!(builder::build(&request).is_err());
    reference["revision"] = json!("B");
    fs::write(&sibling, reference.to_string()).unwrap();
    assert!(builder::build(&request).is_err());
    assert!(!path.exists());
    reference["revision"] = json!("A");
    fs::write(&sibling, reference.to_string()).unwrap();
    let output = builder::build(&request).unwrap();
    assert_eq!(output["land_reviews"]["J-test"], checked["land_review"]);
    fs::remove_file(&sibling).unwrap();
    let from_native = json!({"part_id":"J-test","format":"pcbcraft","path":path});
    assert_eq!(preview(&from_native)["land_review"], checked["land_review"]);
    let mut file: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    file["bundle"]["manifest"]["part"]["land_reference"]["pads"][0]["size_mm"][0] = json!(1.2);
    file["bundle_sha256"] = json!(digest(&file["bundle"]));
    fs::write(&path, file.to_string()).unwrap();
    assert!(native::load(&from_native).unwrap_err().contains("待复核"));
}

#[test]
fn explicit_reference_cannot_hide_a_sibling_or_bypass_build() {
    let dir = tempfile::tempdir().unwrap();
    let (mut item, mut reference) = fixture(dir.path());
    let file = dir.path().join("dimensions.json");
    let sibling = dir.path().join("Demo.land.json");
    item["land_reference_path"] = json!(file);
    let path = dir.path().join("Denied.IntLib");
    let request = json!({"items":[item],"path":path,"library_id":"Test"});
    assert!(builder::build(&request).is_err());
    fs::write(&file, reference.to_string()).unwrap();
    assert_eq!(preview(&item)["land_review"]["status"], "partial");
    reference["pads"][0]["drill_mm"][0] = json!(0.51);
    fs::write(&sibling, reference.to_string()).unwrap();
    assert!(builder::build(&request).unwrap_err().contains("冲突"));
    fs::remove_file(&sibling).unwrap();
    fs::write(&file, reference.to_string()).unwrap();
    let check = preview(&item);
    assert_eq!(check["land_review"]["status"], "review");
    assert_eq!(check["land_review"]["findings"][0]["delta_nm"], 90_000);
    assert!(builder::build(&request).unwrap_err().contains("待复核"));
    assert!(!path.exists());
    for invalid in ["{", "null", "[]"] {
        fs::write(&file, invalid).unwrap();
        assert!(builder::build(&request).is_err());
    }
}

#[test]
fn installed_reference_is_checked_offline_and_does_not_follow_an_edited_pad() {
    use crate::design::DesignSession;
    let dir = tempfile::tempdir().unwrap();
    let (item, mut reference) = fixture(dir.path());
    reference["pads"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"B","size_mm":[0.8,1.]}));
    let sibling = dir.path().join("Demo.land.json");
    fs::write(&sibling, reference.to_string()).unwrap();
    let path = dir.path().join("Demo.IntLib");
    let result = builder::build(&json!({"items":[item],"path":path,"library_id":"Test"})).unwrap();
    fs::remove_file(sibling).unwrap();
    let mut session = DesignSession::with_library_home(dir.path().join("isolated"));
    session.request("parts.install", json!({"path":path,"preview":false,"expected_current":"none","expected_sha256":result["sha256"]})).unwrap();
    let inspected = session
        .request("parts.inspect", json!({"part_id":"J-test"}))
        .unwrap();
    assert_eq!(inspected["land_review"]["status"], "match");
    session
        .request("document.new", json!({"kind":"sch","name":"Example"}))
        .unwrap();
    session
        .request("parts.place", json!({"part_id":"J-test","reference":"X1"}))
        .unwrap();
    session.request("sheet.to_pcb", json!({})).unwrap();
    let audit = session.request("parts.audit", json!({})).unwrap();
    assert_eq!(audit["items"][0]["land_review"], inspected["land_review"]);
    session.docs[1].file.data["objects"][1]["w"] = json!(98_000);
    let audit = session.request("parts.audit", json!({})).unwrap();
    assert_eq!(audit["items"][0]["land_review"]["status"], "unverified");
    assert!(audit["part_lock"].is_null());
}

#[test]
fn advisory_dimensions_survive_compile_install_and_offline_inspection() {
    use crate::design::DesignSession;
    let dir = tempfile::tempdir().unwrap();
    let (mut item, mut reference) = fixture(dir.path());
    reference["tolerance_mm"] = json!(0);
    reference["pads"] = json!([{"id":"B","mount":"smd","size_mm":[0.9,1.]}]);
    let sibling = dir.path().join("Demo.land.json");
    fs::write(&sibling, reference.to_string()).unwrap();
    let check = preview(&item);
    let report = &check["land_review"];
    assert_eq!(report["status"], "review");
    assert_eq!(report["blocking"], false);
    assert_eq!(report["findings"][0]["delta_nm"], -100_000);
    item["expected_model_key"] = check["model_key"].clone();
    let path = dir.path().join("Test.IntLib");
    let result = builder::build(&json!({"items":[item],"path":path,"library_id":"Test"})).unwrap();
    assert_eq!(&result["land_reviews"]["J-test"], report);
    fs::remove_file(sibling).unwrap();
    let mut session = DesignSession::with_library_home(dir.path().join("isolated"));
    session.request("parts.install", json!({"path":path,"preview":false,"expected_current":"none","expected_sha256":result["sha256"]})).unwrap();
    let inspected = session
        .request("parts.inspect", json!({"part_id":"J-test"}))
        .unwrap();
    assert_eq!(&inspected["land_review"], report);
}
