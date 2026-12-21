use super::{install_into, load_from, request, sha};
use crate::design::{read_design, write_new_document};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

// Exercise a real compiled IntLib with all five facets, without reading from
// the application library home or changing process-global environment.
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
    let path = root.join("Timer.IntLib");
    let compiled = request(
        "library.compile",
        &json!({"path":path}),
        "libpkg",
        &input.data,
        Some(project),
    )
    .unwrap()
    .value;
    assert_eq!(compiled["can_compile"], true, "{compiled}");
    path
}

fn preview(home: &Path, path: &Path) -> Value {
    install_into(home, &json!({"path":path,"preview":true})).unwrap()
}

fn commit(path: &Path, result: &Value) -> Value {
    json!({"path":path,"preview":false,"expected_sha256":result["sha256"],
        "expected_current":result["current_sha256"]})
}

#[test]
fn snapshot_survives_source_deletion_with_original_model_data() {
    let source = tempfile::tempdir().unwrap();
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(source.path());
    let contents = read_design(&path).unwrap().data;
    let check = preview(&home, &path);
    assert_eq!(check["library_id"], "TimingParts");
    assert_eq!(check["installed"], false);
    assert_eq!(check["total"], 1);
    assert!(check["diagnostics"].is_array());
    assert_eq!(check["current_sha256"], "none");
    assert_eq!(check["sha256"], sha(&fs::read(&path).unwrap()));
    assert!(load_from(&home).unwrap().is_none());
    assert!(!home.exists());
    for required in ["expected_sha256", "expected_current", "preview"] {
        let mut p = commit(&path, &check);
        p.as_object_mut().unwrap().remove(required);
        assert!(install_into(&home, &p).is_err());
    }
    let installed = install_into(&home, &commit(&path, &check)).unwrap();
    assert_eq!(installed["installed"], true);
    source.close().unwrap();
    let library = load_from(&home).unwrap().unwrap();
    assert_eq!(library["sha256"], check["sha256"]);
    assert_eq!(
        library["revision"],
        &check["sha256"].as_str().unwrap()[..12]
    );
    assert_eq!(
        library["data_sha256"],
        sha(&serde_json::to_vec(&contents).unwrap())
    );
    assert_eq!(library["bundles"], contents["bundles"]);
}

#[test]
fn preview_is_bound_to_bytes_and_current_installation() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(temp.path());
    let check = preview(&home, &path);
    let old = fs::read(&path).unwrap();
    fs::write(&path, [old.as_slice(), b"\n"].concat()).unwrap();
    assert!(install_into(&home, &commit(&path, &check)).is_err());
    assert!(load_from(&home).unwrap().is_none());
    let updated = preview(&home, &path);
    let fresh = commit(&path, &updated);
    install_into(&home, &fresh).unwrap();
    assert!(install_into(&home, &fresh).is_err());
    fs::write(&path, old).unwrap();
    let switch = preview(&home, &path);
    assert_eq!(switch["current_sha256"], updated["sha256"]);
    install_into(&home, &commit(&path, &switch)).unwrap();
    assert_eq!(
        load_from(&home).unwrap().unwrap()["sha256"],
        check["sha256"]
    );
}

#[test]
fn invalid_resource_ambiguous_mapping_and_duplicate_ids_never_publish() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(temp.path());
    let data = read_design(&path).unwrap().data;
    let mut corrupt = data.clone();
    corrupt["bundles"][0]["resources"]["resources/NE555.symbol.json"] = json!("corrupt");
    let mut duplicate = data.clone();
    duplicate["bundles"]
        .as_array_mut()
        .unwrap()
        .push(data["bundles"][0].clone());
    let mut ambiguous = data.clone();
    let map = ambiguous["bundles"][0]["manifest"]["facets"]["land"]["pin_pad_map"]
        .as_array_mut()
        .unwrap();
    let mut pair = map[0].clone();
    pair["symbol_pin"] = map[1]["symbol_pin"].clone();
    map.push(pair);
    let mut empty = data.clone();
    empty["bundles"] = json!([]);
    // Generic IntLib inspection permits pending mechanical review as a
    // warning, but managed snapshots must reject it even on the fast path.
    let mut pending = data.clone();
    pending["bundles"][0]["manifest"]["facets"]["body"]["status"] = json!("needs_review");
    let mut extra = data.clone();
    extra["bundles"][0]["resources"]["resources/orphan.step"] = json!("unreferenced");
    for (idx, value) in [corrupt, duplicate, ambiguous, empty, pending, extra]
        .into_iter()
        .enumerate()
    {
        let input = temp.path().join(format!("{idx}.IntLib"));
        write_new_document(&input, "intlib", "Invalid", &value).unwrap();
        assert!(install_into(&home, &json!({"path":input,"preview":true})).is_err());
    }
    let wrong = temp.path().join("Wrong.IntLib");
    write_new_document(&wrong, "sch", "Invalid", &json!({"objects":[]})).unwrap();
    assert!(install_into(&home, &json!({"path":wrong,"preview":true})).is_err());
    assert!(!home.exists());
}

#[test]
fn cached_snapshot_is_isolated_and_rechecks_bytes_and_pointer() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(temp.path());
    let check = preview(&home, &path);
    install_into(&home, &commit(&path, &check)).unwrap();
    let mut first = load_from(&home).unwrap().unwrap();
    first["bundles"] = json!([]);
    first["local_bodies"] = json!({"items":{}});
    let second = load_from(&home).unwrap().unwrap();
    assert_eq!(second["bundles"].as_array().unwrap().len(), 1);
    assert!(second.get("local_bodies").is_none());
    let dir = home.join("managed");
    let pointer = dir.join("current.json");
    let original = fs::read(&pointer).unwrap();
    let mut meta: Value = serde_json::from_slice(&original).unwrap();
    meta["revision"] = json!("wrong");
    fs::write(&pointer, meta.to_string()).unwrap();
    assert!(load_from(&home).is_err());
    fs::write(pointer, original).unwrap();
    assert_eq!(load_from(&home).unwrap().unwrap(), second);
    let file = dir.join(format!("{}.IntLib", check["sha256"].as_str().unwrap()));
    let mode = file.metadata().unwrap().permissions();
    let mut bytes = fs::read(&file).unwrap();
    fs::rename(&file, dir.join("original")).unwrap();
    // Change only one whitespace byte; the JSON value and file size are identical.
    let offset = bytes.iter().position(|&b| b == b'\n').unwrap();
    bytes[offset] = b' ';
    fs::write(&file, bytes).unwrap();
    fs::set_permissions(&file, mode).unwrap();
    assert!(load_from(&home).is_err());
}

#[test]
fn concurrent_installations_cannot_both_publish_from_the_same_preview() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(temp.path());
    let mut data = read_design(&path).unwrap().data;
    data["project"] = Value::Null;
    let other = temp.path().join("Other.IntLib");
    write_new_document(&other, "intlib", "Untitled", &data).unwrap();
    let first = commit(&path, &preview(&home, &path));
    let second = commit(&other, &preview(&home, &other));
    let barrier = std::sync::Barrier::new(2);
    let install = |p: &Value| {
        barrier.wait();
        install_into(&home, p)
    };
    let winner = std::thread::scope(|scope| {
        let a = scope.spawn(|| install(&first));
        let b = install(&second);
        let a = a.join().unwrap();
        assert_ne!(a.is_ok(), b.is_ok());
        a.or(b).unwrap()
    });
    let current = load_from(&home).unwrap().unwrap();
    assert_eq!(current["sha256"], winner["sha256"]);
    assert_eq!(current["library_id"], winner["library_id"]);
    assert_eq!(preview(&home, &other)["library_id"], "Other");
}

#[test]
fn missing_modified_or_redirected_snapshot_cannot_fall_back() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("private");
    let path = example(temp.path());
    let check = preview(&home, &path);
    install_into(&home, &commit(&path, &check)).unwrap();
    let dir = home.join("managed");
    let file = dir.join(format!("{}.IntLib", check["sha256"].as_str().unwrap()));
    let mode = file.metadata().unwrap().permissions();
    assert!(mode.readonly());
    fs::rename(&file, dir.join("saved")).unwrap();
    assert!(load_from(&home).is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(dir.join("saved"), &file).unwrap();
        assert!(load_from(&home).is_err());
        fs::remove_file(&file).unwrap();
    }
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&file, bytes).unwrap();
    fs::set_permissions(&file, mode).unwrap();
    assert!(load_from(&home).is_err());
    fs::write(dir.join("current.json"), br#"{"sha256":"../wrong"}"#).unwrap();
    assert!(load_from(&home).is_err());
}
