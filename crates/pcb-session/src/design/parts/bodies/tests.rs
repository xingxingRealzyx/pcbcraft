use super::*;
use crate::design::parts::{fixture, library};
use crate::library::bundle_geometry;

const ID: &str = "R_0603";
// Reuse the native STEP test resource. This is a synthetic registration to
// exercise validation, not a library entry or production geometry.
const SOLID: &str =
    include_str!("../../../../../../docs/ui-ux/NE555-器件模型/resources/SOIC-8.step");

fn pack(lib: &Value) -> Value {
    let raw = raw_part(lib, ID).unwrap();
    let land = bundle_geometry(raw, "land").unwrap();
    let anchors = land["pads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            json!({
                "pad_id":p["id"],"xyz_mm":[p["xy_mm"][0],p["xy_mm"][1],0]
            })
        })
        .collect::<Vec<_>>();
    json!({"format":FORMAT,"library_sha256":lib["sha256"],"items":[{"part_id":ID,
        "body":{"status":"ready",
            "source":{"format":"ISO 10303-21 STEP","path":STEP,"sha256":sha(SOLID.as_bytes()),"provenance":"Test fixture"},
            "footprint_id":land["footprint_id"],"coordinate_unit":"mm","rotation_unit":"deg",
            "frame":"footprint origin","translation_xyz":[0,0,0],"rotation_xyz":[0,0,0],
            "rotation_order":"XYZ","mount_side":"top","pin1_orientation":"left",
            "contact_anchors":anchors,"registration_tolerance_mm":0.01,"quality":"synthetic test only"
        },"step":SOLID}]})
}

#[test]
fn preview_place_audit_and_remove_without_changing_release() {
    let (home, mut s) = fixture();
    let lib = library(&s, false).unwrap();
    let path = home.path().join("3d.json");
    fs::write(&path, pack(&lib).to_string()).unwrap();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    let part = json!({"part_id":ID});
    let first = s.request("parts.inspect", part.clone()).unwrap();
    s.request("parts.place", part.clone()).unwrap();
    let preview = s.request("parts.bodies", json!({"path":path})).unwrap();
    assert_eq!(preview["total"], 1);
    assert_eq!(preview["current_sha256"], "none");
    assert!(!home.path().join("bodies").exists());
    let install = json!({"path":path,"preview":false,"expected_current":"none","expected_sha256":preview["sha256"]});
    let mut wrong = install.clone();
    wrong["expected_sha256"] = json!("bad");
    assert!(s.request("parts.bodies", wrong).is_err());
    s.request("parts.bodies", install.clone()).unwrap();
    assert!(s.request("parts.bodies", install).is_err());
    assert_eq!(crate::design::parts::base_library(&s, false).unwrap(), lib);
    let list = s.request("parts.list", json!({})).unwrap();
    assert_eq!(list["local_bodies"]["total"], 1);
    assert!(!list.to_string().contains("ISO-10303-21;"));
    let ready = s.request("parts.inspect", part.clone()).unwrap();
    assert_eq!(ready["origin"]["facets"]["body"]["status"], "ready");
    assert_eq!(ready["origin"]["local_body_sha256"], sha(SOLID.as_bytes()));
    assert_ne!(first["model_key"], ready["model_key"]);
    assert!(
        s.request(
            "parts.place",
            json!({"part_id":ID,"expected_model_key":first["model_key"]})
        )
        .is_err()
    );
    s.request("parts.place", part.clone()).unwrap();
    let board = s.request("sheet.to_pcb", json!({})).unwrap();
    let bundle = &board["documents"][1]["data"]["models"][ready["model_key"].as_str().unwrap()];
    assert_eq!(bundle["resources"][STEP], SOLID);
    let audit = s.request("parts.audit", json!({})).unwrap();
    assert_eq!(audit["counts"]["baseline"], 2);
    assert!(audit["part_lock"].is_object());
    let mut forged = bundle.clone();
    forged["manifest"]["part"]["value"] = json!("forged");
    let mut altered = library(&s, false).unwrap();
    altered["local_bodies"]["items"][ID]["model_key"] = json!(digest(&forged));
    assert!(!matches(
        &altered,
        raw_part(&lib, ID).unwrap(),
        &forged,
        &digest(&forged)
    ));
    let mut other = lib.clone();
    other["sha256"] = json!(sha(b"new release"));
    load(home.path(), &mut other).unwrap();
    assert_eq!(summary(&other)["total"], 0);
    let step = root(home.path(), &lib)
        .unwrap()
        .join(format!("{}.step", sha(SOLID.as_bytes())));
    fs::write(step, b"edited").unwrap();
    assert!(s.request("parts.inspect", part.clone()).is_err());
    assert_eq!(
        s.request("parts.audit", json!({})).unwrap()["counts"]["baseline"],
        2
    );
    s.request(
        "parts.bodies",
        json!({"remove":true,"preview":false,
        "expected_current":preview["sha256"],"expected_sha256":preview["sha256"]}),
    )
    .unwrap();
    let old = s.request("parts.inspect", part).unwrap();
    assert_eq!(old["model_key"], first["model_key"]);
    assert_eq!(
        s.request("parts.audit", json!({})).unwrap()["counts"]["baseline"],
        1
    );
}

#[test]
fn reject_untrusted_input() {
    let (_home, s) = fixture();
    let lib = library(&s, false).unwrap();
    let valid = pack(&lib);
    for (key, value) in [
        ("/library_sha256", json!("wrong")),
        ("/items/0/part_id", json!("unknown")),
        ("/items/0/step", json!("tampered")),
        ("/items/0/body/source/path", json!("../other.step")),
        ("/items/0/body/source/sha256", json!(sha(b"edited"))),
        ("/items/0/body/contact_anchors/0/xyz_mm/0", json!(40)),
    ] {
        let mut v = valid.clone();
        *v.pointer_mut(key).unwrap() = value;
        assert!(
            validate(&lib, &serde_json::from_value(v).unwrap()).is_err(),
            "{key}"
        );
    }
    let mut v = valid.clone();
    v["items"][0]["manifest"] = json!({});
    assert!(serde_json::from_value::<Pack>(v).is_err());
    let mut v = valid.clone();
    v["items"][0]["body"]["land"] = json!({});
    assert!(validate(&lib, &serde_json::from_value(v).unwrap()).is_err());
    let mut v = valid.clone();
    v["items"]
        .as_array_mut()
        .unwrap()
        .push(valid["items"][0].clone());
    assert!(validate(&lib, &serde_json::from_value(v).unwrap()).is_err());
}

#[test]
fn rebind_existing_instance_checks_revision_and_retains_pin_geometry() {
    let (home, mut s) = fixture();
    let lib = library(&s, false).unwrap();
    let path = home.path().join("models.json");
    fs::write(&path, pack(&lib).to_string()).unwrap();
    let preview = s.request("parts.bodies", json!({"path":path})).unwrap();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    s.request("parts.place", json!({"part_id":ID,"value":"4k7"}))
        .unwrap();
    let sheet = s.request("document.get", json!({})).unwrap();
    let before = &sheet["data"]["objects"][0];
    s.request(
        "parts.bodies",
        json!({"path":path,"preview":false,
        "expected_current":"none","expected_sha256":preview["sha256"]}),
    )
    .unwrap();
    let mut args = json!({"id":before["id"],"part_id":ID,"value":before["value"],"preview":true});
    let proposed = s.request("parts.bind", args.clone()).unwrap();
    assert_ne!(proposed["component"]["model_key"], before["model_key"]);
    args["preview"] = json!(false);
    args["expected_model_key"] = proposed["component"]["model_key"].clone();
    assert!(s.request("parts.bind", args.clone()).is_err());
    args["expected_revision"] = proposed["revision"].clone();
    s.request("parts.bind", args).unwrap();
    let sheet = s.request("document.get", json!({})).unwrap();
    let updated = &sheet["data"]["objects"][0];
    let mut expected = before.clone();
    expected["model_key"] = proposed["component"]["model_key"].clone();
    assert_eq!(updated, &expected);
    let status = s.request("parts.audit", json!({})).unwrap();
    assert_eq!(status["counts"]["baseline"], 1);
    assert_eq!(
        status["items"][0]["origin"]["facets"]["body"]["status"],
        "ready"
    );
}

#[cfg(unix)]
#[test]
fn refuse_symlinked_pack_or_cache() {
    use std::os::unix::fs::symlink;
    let (home, mut s) = fixture();
    let lib = library(&s, false).unwrap();
    let path = home.path().join("bodies.json");
    fs::write(&path, pack(&lib).to_string()).unwrap();
    let link = home.path().join("link.json");
    symlink(&path, &link).unwrap();
    assert!(s.request("parts.bodies", json!({"path":link})).is_err());
    let external = tempfile::tempdir().unwrap();
    symlink(external.path(), home.path().join("bodies")).unwrap();
    assert!(
        s.request("parts.bodies", json!({"path":path,"preview":false}))
            .is_err()
    );
    assert_eq!(fs::read_dir(external.path()).unwrap().count(), 0);
}
