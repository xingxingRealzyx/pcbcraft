use super::{FORMAT, builder, digest, export, load, sha, single};
use crate::design::{read_design, write_new_document};
use crate::library::{FACETS, bundle_geometry, bundle_report, request};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn item(id: &str, path: &Path) -> Value {
    json!({"format":"pcbcraft","part_id":id,"path":path})
}

fn example(root: &Path) -> PathBuf {
    let assets = request(
        "library.example",
        &json!({"path":root}),
        "",
        &Value::Null,
        None,
    )
    .unwrap()
    .value;
    let project = Path::new(assets["project_path"].as_str().unwrap());
    let input = read_design(project).unwrap();
    let path = root.join("TimingParts.IntLib");
    let result = request(
        "library.compile",
        &json!({"path":path}),
        "libpkg",
        &input.data,
        Some(project),
    )
    .unwrap()
    .value;
    assert_eq!(result["can_compile"], true, "{result}");
    path
}

#[test]
fn single_part_round_trip_is_self_contained_including_step_and_curves() {
    let source = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = example(source.path());
    let id = "timingparts.ne555";
    let original = &read_design(&path).unwrap().data["bundles"][0];
    let from_library = load(&item(id, &path)).unwrap();
    assert_eq!(from_library["resources"], original["resources"]);
    assert_eq!(
        from_library["manifest"]["facets"],
        original["manifest"]["facets"]
    );
    assert_eq!(
        from_library["manifest"]["part"]["origin"]["inputs"]["body"]["source_sha256"],
        sha(&fs::read(&path).unwrap())
    );
    let file = temp.path().join("Timer.PcbPart");
    let params = item(id, &file);
    let receipt = export(&params, original).unwrap();
    let bytes = fs::read(&file).unwrap();
    assert_eq!(receipt["bytes"], bytes.len());
    assert_eq!(receipt["sha256"], sha(&bytes));
    assert_eq!(receipt["bundle_sha256"], digest(original));
    assert_eq!(&single(&bytes).unwrap(), original);
    source.close().unwrap();

    let library = temp.path().join("Candidate.IntLib");
    let receipt2 =
        builder::build(&json!({"library_id":"Timer","path":library,"items":[params]})).unwrap();
    assert_eq!(receipt2["installed"], false);
    fs::remove_file(&file).unwrap();
    let rebuilt = &read_design(&library).unwrap().data["bundles"][0];
    assert_eq!(bundle_report(rebuilt)["complete"], true);
    assert_eq!(rebuilt["resources"], original["resources"]);
    assert_eq!(
        rebuilt["manifest"]["facets"],
        original["manifest"]["facets"]
    );
    assert!(rebuilt["manifest"].get("integrated_source").is_none());
    let origin = &rebuilt["manifest"]["part"]["origin"];
    assert_eq!(origin["kind"], "native");
    for key in FACETS {
        assert_eq!(origin["inputs"][key]["source_file"], "Timer.PcbPart");
        assert_eq!(origin["inputs"][key]["source_sha256"], receipt["sha256"]);
    }
    let mut broken = original.clone();
    let step_path = original["manifest"]["facets"]["body"]["source"]["path"]
        .as_str()
        .unwrap();
    broken["resources"][step_path] = json!("not STEP");
    broken["manifest"]["facets"]["body"]["source"]["sha256"] = json!(sha(b"not STEP"));
    reject(&file, &broken);
}

#[test]
fn all_templates_round_trip_with_aliases_and_original_attribution() {
    let temp = tempfile::tempdir().unwrap();
    for template in super::super::catalog::all() {
        let id = format!("lab-{}", template.id);
        let input = builder::candidate(&json!({"template_id":template.id,"part_id":id})).unwrap();
        let path = temp.path().join(format!("{id}.PcbPart"));
        let params = item(&id, &path);
        export(&params, &input).unwrap();
        let loaded = builder::candidate(&params).unwrap();
        assert_eq!(loaded["resources"], input["resources"]);
        assert_eq!(loaded["manifest"]["facets"], input["manifest"]["facets"]);
        let second = item(&id, &temp.path().join(format!("again-{id}.PcbPart")));
        export(&second, &loaded).unwrap();
        let again = load(&second).unwrap();
        let origin = &again["manifest"]["part"]["origin"];
        assert_eq!(origin["kind"], "native");
        assert_eq!(origin["previous"], input["manifest"]["part"]["origin"]);
        assert_eq!(origin["previous"]["kind"], "builtin");
        assert_ne!(
            origin["inputs"]["land"]["source_sha256"],
            loaded["manifest"]["part"]["origin"]["inputs"]["land"]["source_sha256"]
        );
    }
}

fn resistor() -> Value {
    builder::candidate(&json!({"part_id":"R","template_id":"R_0603"})).unwrap()
}

// Recalculate the outer checksum to ensure the inner checks remain effective.
fn reject(path: &Path, b: &Value) {
    let doc = json!({"format":FORMAT,"bundle":b,"bundle_sha256":digest(b)});
    fs::write(path, doc.to_string()).unwrap();
    assert!(load(&item(b["manifest"]["id"].as_str().unwrap(), path)).is_err());
}

#[test]
fn existing_outputs_wrong_ids_and_ambiguous_libraries_are_rejected() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("R.PcbPart");
    let b = resistor();
    let params = item("R", &file);
    export(&params, &b).unwrap();
    let original = fs::read(&file).unwrap();
    assert!(export(&params, &b).is_err());
    assert_eq!(original, fs::read(&file).unwrap());
    assert!(load(&item("other", &file)).is_err());
    assert!(export(&item("other", &temp.path().join("other.PcbPart")), &b).is_err());
    assert!(export(&item("R", &temp.path().join("other.IntLib")), &b).is_err());
    let mut invalid = params.clone();
    invalid["origin"] = json!({"kind":"integrated"});
    assert!(builder::candidate(&invalid).is_err());
    let mut doc: Value = serde_json::from_slice(&original).unwrap();
    doc["bundle"]["manifest"]["name"] = json!("edited");
    fs::write(&file, doc.to_string()).unwrap();
    assert!(load(&params).is_err());
    let lib = temp.path().join("combined.IntLib");
    let c = builder::candidate(&json!({"part_id":"C","template_id":"C_0603"})).unwrap();
    let mut data =
        json!({"objects":[],"format":"pcbcraft.integrated-library/1","index":{},"bundles":[c,b]});
    write_new_document(&lib, "intlib", "Combined", &data).unwrap();
    assert_eq!(load(&item("R", &lib)).unwrap()["resources"], b["resources"]);
    assert!(load(&item("other", &lib)).is_err());
    data["bundles"][0] = b;
    let duplicate = temp.path().join("duplicate.IntLib");
    write_new_document(&duplicate, "intlib", "Ambiguous", &data).unwrap();
    assert!(load(&item("R", &duplicate)).is_err());
}

#[test]
fn rejects_forged_bindings_review_claims_and_builtin_identity() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("bad.PcbPart");
    for pointer in [
        "/manifest/part/origin/kind",
        "/manifest/part/origin/status",
        "/manifest/part/value",
    ] {
        let mut b = resistor();
        *b.pointer_mut(pointer).unwrap() = json!("integrated");
        reject(&path, &b);
    }
    let mut b = resistor();
    b["manifest"]["integrated_source"] = json!({"library_id":"pretend"});
    reject(&path, &b);
    let mut b = resistor();
    b["manifest"]["part"]["origin"] = json!({"kind":"generated","baseline":true});
    reject(&path, &b);
    b["manifest"]["part"]["origin"] =
        json!({"kind":"native","format":"pcbcraft","previous":{"kind":"integrated"}});
    reject(&path, &b);
    b["manifest"]["part"]["origin"] = json!({"kind":"imported","library_id":"pcbcraft-native"});
    reject(&path, &b);
}

#[test]
fn rejects_corrupt_or_unreferenced_resources_and_impossible_geometry() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("bad.PcbPart");
    let mut raw = resistor();
    raw["manifest"]["part"]
        .as_object_mut()
        .unwrap()
        .remove("origin");
    let mut b = raw.clone();
    b["resources"]["resources/unused"] = json!("unreferenced");
    reject(&path, &b);
    let mut b = raw.clone();
    b["resources"]["resources/symbol.json"] = json!("corrupt");
    reject(&path, &b);
    let mut b = raw.clone();
    b["manifest"]["facets"]["land"]["pin_pad_map"]
        .as_array_mut()
        .unwrap()
        .push(json!({"symbol_pin":"1","land_pad":"2"}));
    reject(&path, &b);
    for (key, pointer, value) in [
        ("land", "/pads/0/size_mm/0", json!(0.0)),
        ("land", "/pads/1/size_mm/1", json!(0.000_000_1)),
        ("land", "/pads/0/shape", json!("unsupported")),
        ("land", "/pads/0/mount", json!("thru_hole")),
        ("symbol", "/pins/0/body_xy/1", json!(1e9)),
    ] {
        let mut b = raw.clone();
        let mut geometry = bundle_geometry(&b, key).unwrap();
        *geometry.pointer_mut(pointer).unwrap() = value;
        let content = geometry.to_string();
        b["manifest"]["facets"][key]["source"]["sha256"] = json!(sha(content.as_bytes()));
        let resource = b["manifest"]["facets"][key]["source"]["path"]
            .as_str()
            .unwrap()
            .to_owned();
        b["resources"][resource] = json!(content);
        assert_eq!(bundle_geometry(&b, key).unwrap(), geometry);
        reject(&path, &b);
    }
}

#[test]
fn mask_and_paste_margins_must_keep_positive_manufacturable_openings() {
    let mut pad = super::super::catalog::smd(1, 0.0, 0.0, 0.2, 0.45);
    for key in ["solder_mask_margin", "solder_paste_margin"] {
        for valid in [50_800, -99_999, 0] {
            pad[key] = json!(valid);
            super::check_pad(&pad).unwrap();
        }
        for invalid in [
            json!(-100_000),
            json!(i64::MIN),
            json!(i64::MAX),
            json!(0.5),
            json!("0"),
        ] {
            pad[key] = invalid;
            assert!(super::check_pad(&pad).is_err(), "{key}");
        }
        pad.as_object_mut().unwrap().remove(key);
    }
}

#[test]
fn native_import_preserves_source_evidence_without_inheriting_review() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("sample.kicad_mod");
    fs::write(
        &path,
        r#"(footprint "test"
        (pad "1" smd rect (at 0 0) (size 1 1) (layers "F.Cu"))
        (pad "2" smd rect (at 2 0) (size 1 1) (layers "F.Cu")))"#,
    )
    .unwrap();
    for kind in ["generated", "imported"] {
        let mut spec = json!({"part_id":"Test","footprint_path":path});
        if kind == "generated" {
            spec["origin"] = json!({"kind":kind,"library_id":"lab","revision":"2","evidence":"Unofficial library test"});
        }
        let original = builder::candidate(&spec).unwrap();
        let params = item("Test", &temp.path().join(format!("{kind}.PcbPart")));
        let result = export(&params, &original).unwrap();
        let loaded = load(&params).unwrap();
        let origin = &loaded["manifest"]["part"]["origin"];
        assert_eq!(origin["kind"], "native");
        assert_eq!(origin["previous"], original["manifest"]["part"]["origin"]);
        assert_eq!(origin["previous"]["kind"], kind);
        assert_eq!(origin["evidence"], origin["previous"]["evidence"]);
        assert_eq!(origin["inputs"]["land"]["source_sha256"], result["sha256"]);
        assert_eq!(
            origin["previous"]["inputs"]["land"]["source_sha256"],
            sha(&fs::read(&path).unwrap())
        );
        assert!(origin.get("baseline").is_none());
        let mut forged = loaded;
        forged["manifest"]["part"]["origin"]["inputs"]["symbol"]["source_sha256"] =
            json!("0".repeat(64));
        reject(&temp.path().join("forged.PcbPart"), &forged);
    }
}

#[test]
fn archive_evidence_requires_an_unambiguous_pair_and_member_hashes() {
    let shared = json!({"source_file":"parts.elibz","source_sha256":"b".repeat(64),
        "member_sha256":"a".repeat(64),"device_id":"abc"});
    let mut initial = json!({"format":"easyeda-pro","inputs":{"symbol":shared,"land":shared}});
    initial["inputs"]["symbol"]["member_path"] = json!("SYMBOL/part.esym");
    initial["inputs"]["land"]["member_path"] = json!("FOOTPRINT/part.efoo");
    super::check_archive(&initial).unwrap();
    for (k, v) in [
        ("member_sha256", json!("bad")),
        ("member_path", json!("../wrong.efoo")),
        ("member_path", json!("wrong.esym")),
        ("device_id", json!("other")),
        ("source_sha256", json!("1".repeat(64))),
        ("source_file", json!("other.elibz")),
    ] {
        let mut changed = initial.clone();
        changed["inputs"]["land"][k] = v;
        assert!(super::check_archive(&changed).is_err(), "{k}");
    }
}
