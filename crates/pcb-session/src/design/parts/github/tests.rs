use super::*;

fn release(version: u64, bytes: &[u8]) -> Receipt {
    Receipt {
        commit: "a".repeat(40),
        catalog_sha256: None,
        manifest: Manifest {
            format: "pcbcraft.library-release/1".into(),
            revision: version,
            catalog_sha256: None,
            file: OPEN_RELEASE.to_owned(),
            sha256: managed::sha(bytes),
        },
    }
}
fn owner(root: &Path) -> Receipt {
    let (index, _, part) = indexed::tests::fixture();
    let bytes = serde_json::to_vec(&index).unwrap();
    let hash = managed::sha(&bytes);
    let manifest = Manifest {
        format: OWNER_FORMAT.into(),
        revision: 4,
        file: "catalog.json".into(),
        sha256: index["library_sha256"].as_str().unwrap().to_owned(),
        catalog_sha256: Some(hash.clone()),
    };
    fs::create_dir_all(root.join("parts")).unwrap();
    fs::write(
        root.join("manifest.json"),
        serde_json::to_vec(&manifest).unwrap(),
    )
    .unwrap();
    fs::write(root.join("catalog.json"), bytes).unwrap();
    fs::write(root.join("catalog.sha256"), format!("{hash}\n")).unwrap();
    fs::write(
        root.join(format!("parts/{}.json", managed::sha(&part))),
        part,
    )
    .unwrap();
    Receipt {
        commit: "b".repeat(40),
        manifest,
        catalog_sha256: None,
    }
}

#[test]
fn legacy_owner_receipts_only_establish_the_migration_floor() {
    let home = tempfile::tempdir().unwrap();
    let root = Channel::Owner.cache(home.path());
    fs::create_dir_all(&root).unwrap();
    let mut prior = release(3, OPEN_FILE);
    prior.catalog_sha256 = Some("a".repeat(64));
    fs::write(
        root.join("release.json"),
        serde_json::to_vec(&prior).unwrap(),
    )
    .unwrap();
    // Even a fully valid earlier snapshot must never be used in this channel.
    stage_open(&root, &prior, || Ok(OPEN_FILE.to_vec())).unwrap();
    assert!(
        select(home.path(), false, None)
            .unwrap_err()
            .contains("pcb parts sync")
    );
    let old = cached(&root).unwrap().unwrap();
    let mut new = owner(home.path());
    new.check_update(Some(&old)).unwrap();
    new.manifest.revision = 3;
    assert!(new.check_update(Some(&old)).is_err());
    new.manifest.revision = 2;
    assert!(new.check_update(Some(&old)).is_err());
    prior.manifest.revision = 5;
    assert!(prior.check_update(Some(&new)).is_err());
    new.catalog_sha256 = prior.catalog_sha256;
    assert!(new.validate().is_err());
}

#[test]
fn first_read_uses_the_embedded_release_without_git_or_disk_installation() {
    let home = tempfile::tempdir().unwrap();
    let library = select(home.path(), false, None).unwrap();
    assert_eq!(library["repository"], Channel::Open.url());
    assert!(library["commit"].is_null());
    assert_eq!(library["library_id"], "OpenBasics");
    assert_eq!(library["sha256"], managed::sha(OPEN_FILE));
    assert_eq!(library["release_revision"], 1);
    assert_eq!(library["bundles"].as_array().unwrap().len(), 124);
    assert_eq!(fs::read_dir(home.path()).unwrap().count(), 0);
    let mut damaged = OPEN_FILE.to_vec();
    damaged.push(b' ');
    assert!(managed::embedded(&damaged, &managed::sha(OPEN_FILE)).is_err());
    assert!(managed::embedded(b"{}", &managed::sha(b"{}")).is_err());
}

#[test]
fn owner_and_open_snapshots_are_separate_and_never_mask_corruption() {
    let home = tempfile::tempdir().unwrap();
    let public = Channel::Open.cache(home.path());
    let root = Channel::Owner.cache(home.path());
    fs::create_dir_all(&public).unwrap();
    let open = release(1, OPEN_FILE);
    stage_open(&public, &open, || Ok(OPEN_FILE.to_vec())).unwrap();
    publish(Channel::Open, &public, &open).unwrap();
    let view = || select(home.path(), false, None);
    let lib = view().unwrap();
    assert_eq!(lib["repository"], Channel::Open.url());
    assert_eq!(lib["commit"], open.commit);
    assert!(select(home.path(), false, Some("invalid pin")).is_err());
    let new = owner(home.path());
    let dir = root.join("registry");
    let _guard = managed::writer_lock(&dir).unwrap();
    let hash = new.manifest.owner_hash().unwrap();
    let index = dir.join(format!("{hash}.json"));
    fs::copy(home.path().join("catalog.json"), &index).unwrap();
    publish(Channel::Owner, &root, &new).unwrap();
    let before = fs::read(root.join("release.json")).unwrap();
    let lib = view().unwrap();
    assert_eq!(lib["repository"], REPOSITORY);
    assert_eq!(lib["library_id"], "PCBCraft");
    assert_eq!(lib["catalog"]["parts"][0]["summary"]["part_id"], "RES");
    assert_eq!(lib["release_revision"], 4);
    assert_eq!(fs::read(root.join("release.json")).unwrap(), before);
    fs::write(&index, b"broken").unwrap();
    assert!(view().is_err());
    fs::remove_file(index).unwrap();
    assert!(view().is_err());
    fs::write(root.join("release.json"), b"broken").unwrap();
    assert!(view().is_err());
    assert_eq!(cached(&public).unwrap().unwrap().manifest, open.manifest);
}

#[test]
fn open_releases_must_have_content_and_match_the_embedded_revision() {
    for updating in [true, false] {
        let mut bad = release(2, OPEN_FILE);
        bad.manifest.sha256.clear();
        assert!(bad.manifest.check_open(updating).is_err());
        assert!(
            release(1, b"alternate")
                .manifest
                .check_open(updating)
                .is_err()
        );
        assert!(release(1, OPEN_FILE).manifest.check_open(updating).is_ok());
    }
}

#[test]
fn open_cache_atomic_update_rejects_rollback_and_corruption() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let first = release(1, OPEN_FILE);
    stage_open(root, &first, || Ok(OPEN_FILE.to_vec())).unwrap();
    publish(Channel::Open, root, &first).unwrap();
    let state = || fs::read(root.join("release.json")).unwrap();
    let before = state();
    let file = root.join("Part.IntLib");
    super::super::builder::build(
        &json!({"path":file,"library_id":"Demo","items":[{"part_id":"R","template_id":"R_0603"}]}),
    )
    .unwrap();
    let bytes = fs::read(file).unwrap();
    let mut next = release(2, &bytes);
    assert!(stage_open(root, &next, || Ok(b"broken".to_vec())).is_err());
    let mut other = bytes.clone();
    other.push(b' ');
    assert!(stage_open(root, &next, || Ok(other)).is_err());
    assert_eq!(state(), before);
    next.check_update(Some(&first)).unwrap();
    stage_open(root, &next, || Ok(bytes.clone())).unwrap();
    let after = publish(Channel::Open, root, &next).unwrap();
    assert_eq!(after["bundles"][0]["manifest"]["id"], "R");
    assert!(first.check_update(Some(&next)).is_err());
    assert!(release(2, b"other").check_update(Some(&next)).is_err());
    next.commit = "b".repeat(40);
    stage_open(root, &next, || panic!("reuse cached library")).unwrap();
    assert_eq!(
        publish(Channel::Open, root, &next).unwrap()["commit"],
        next.commit
    );
}

#[test]
fn bundled_release_has_one_read_only_copy_and_pins_its_applications() {
    let tmp = tempfile::tempdir().unwrap();
    let products = tmp.path().canonicalize().unwrap().join("products");
    let root = products.join("PCBCraft-Library/release");
    let exe = products.join("PCBCraft/PCBCraft.app/Contents/MacOS/pcb");
    let receipt = owner(&root);
    let pin = serde_json::to_value(&receipt).unwrap();
    let lib = directory::Pin::parse(&pin.to_string())
        .unwrap()
        .library(&exe)
        .unwrap();
    assert_eq!(lib["release_revision"], 4);
    assert_eq!(
        indexed::resolve(&lib, "RES").unwrap().0["manifest"]["id"],
        "RES"
    );
    assert!(
        applications(&lib).unwrap()["items"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let app = json!({"format":crate::design::application::INDEX_FORMAT,
        "library_sha256":lib["sha256"], "items":[]})
    .to_string();
    fs::write(root.join("applications.json"), &app).unwrap();
    assert!(applications(&lib).is_err());
    let mut pin = pin;
    pin["applications_sha256"] = json!(managed::sha(app.as_bytes()));
    let compiled = directory::Pin::parse(&pin.to_string()).unwrap();
    let lib = compiled.library(&exe).unwrap();
    assert_eq!(applications(&lib).unwrap()["library_sha256"], lib["sha256"]);
    fs::write(root.join("applications.json"), format!("{app} ")).unwrap();
    assert!(applications(&lib).is_err());
    let part = fs::read_dir(root.join("parts"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&part, b"broken").unwrap();
    assert!(indexed::resolve(&lib, "RES").is_err());
    fs::remove_file(part).unwrap();
    assert!(indexed::resolve(&lib, "RES").is_err());
    fs::write(root.join("catalog.sha256"), b"broken").unwrap();
    assert!(compiled.library(&exe).is_err());
    fs::remove_file(root.join("catalog.json")).unwrap();
    fs::write(root.join(OPEN_RELEASE), OPEN_FILE).unwrap();
    assert!(compiled.library(&exe).is_err());
}

#[test]
fn owner_requires_v2_and_rejects_rewritten_catalogs() {
    let tmp = tempfile::tempdir().unwrap();
    let first = owner(tmp.path());
    let original = serde_json::to_value(&first).unwrap();
    assert_eq!(original.as_object().unwrap().len(), 2);
    let mut updated = original.clone();
    updated["manifest"]["catalog_sha256"] = json!("a".repeat(64));
    let rewritten: Receipt = serde_json::from_value(updated).unwrap();
    assert!(rewritten.check_update(Some(&first)).is_err());
    assert!(first.manifest.check_open(true).is_err());
    for (field, value) in [
        ("format", json!(OPEN_FORMAT)),
        ("file", json!(OPEN_RELEASE)),
        ("sha256", json!("X".repeat(64))),
        ("catalog_sha256", Value::Null),
        ("catalog_sha256", json!("1".repeat(63))),
        ("unexpected", json!(1)),
    ] {
        let mut modified = original.clone();
        modified["manifest"][field] = value;
        assert!(
            directory::Pin::parse(&modified.to_string()).is_err(),
            "{field}"
        );
    }
}

#[test]
fn only_fixed_release_names_and_complete_fingerprints_are_accepted() {
    let mut r = release(1, b"x");
    for name in ["../file", "Other.IntLib", "https://example.org/file"] {
        r.manifest.file = name.to_owned();
        assert!(r.validate().is_err());
    }
    r.manifest.file = OPEN_RELEASE.into();
    for hash in [String::new(), "a".repeat(63), "X".repeat(64)] {
        r.manifest.sha256 = hash;
        assert!(r.validate().is_err());
    }
    assert!(release(0, OPEN_FILE).validate().is_err());
}
