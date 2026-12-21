//! Exercise persistence through the real standalone command and batch paths.
mod support;

use serde_json::{Value, json};
use std::{fs, io::Write, path::Path, process::Stdio};
use tempfile::tempdir;

fn batch(root: &Path, rows: &[Value]) -> Vec<Value> {
    let mut child = support::pcb(root)
        .args(["design", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for row in rows {
        writeln!(input, "{row}").unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    let responses: Vec<_> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(responses.len(), rows.len());
    responses
}

fn create(path: &Path) -> Value {
    let out = support::pcb(path.parent().unwrap())
        .args([
            "project",
            "create",
            "--name",
            "Lab",
            "--template",
            "multi_sheet",
            "--path",
        ])
        .arg(path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn project_directory_round_trip_keeps_revisions_links_and_activity() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("initial");
    let copy = temp.path().join("copy");
    let initial = create(&path);
    assert_eq!(initial["documents"].as_array().unwrap().len(), 4);
    let root = &initial["documents"][0];
    assert_eq!(initial["active"], root["id"]);
    assert_eq!(
        initial["documents"][3]["data"]["source_sheet"],
        root["data"]["design_id"]
    );
    let page = path.join("Lab.SchDoc");
    let mut orig = read(&page);
    orig["vendor"] = json!({"metadata":42});
    fs::write(&page, orig.to_string()).unwrap();
    let rows = batch(
        temp.path(),
        &[
            json!({"method":"project.open","params":{"path":path}}),
            json!({"method":"document.configure","params":{"changes":{"title":"edited"}}}),
            json!({"method":"project.save","params":{"path":copy,"expected_revision":0}}),
            json!({"method":"project.save","params":{"path":copy,"expected_revision":1}}),
            json!({"method":"document.get"}),
            json!({"method":"project.save","params":{"path":copy}}),
        ],
    );
    assert!(rows[2]["error"].is_string());
    assert_eq!(rows[3]["result"]["documents"].as_array().unwrap().len(), 4);
    assert_eq!(rows[4]["result"]["dirty"], true);
    assert_eq!(rows[4]["result"]["can_undo"], true);
    assert!(rows[5]["error"].is_string());
    assert_eq!(read(&page), orig);
    assert_eq!(read(&copy.join("Lab.SchDoc"))["vendor"], orig["vendor"]);
    let out = support::pcb(temp.path())
        .args(["project", "open", "--path"])
        .arg(copy)
        .output()
        .unwrap();
    assert!(out.status.success());
    let restored: Value = serde_json::from_slice(&out.stdout).unwrap();
    let docs = &restored["documents"];
    assert_ne!(initial["active"], restored["active"]);
    assert_eq!(docs[0]["id"], restored["active"]);
    assert_eq!(docs[0]["data"]["title"], "edited");
    assert_eq!(docs[0]["revision"], 1);
    assert_eq!(docs[0]["dirty"], false);
    assert_eq!(docs[0]["data"]["design_id"], root["data"]["design_id"]);
    assert_eq!(docs[3]["data"]["source_sheet"], root["data"]["design_id"]);
    assert_eq!(docs[2]["data"]["project"], root["data"]["project"]);
}

#[test]
fn existing_session_and_destination_are_untouched() {
    let temp = tempdir().unwrap();
    let path = temp.path().join("existing");
    let unused = temp.path().join("not_created");
    create(&path);
    let before = read(&path.join("project.json"));
    let rows = batch(
        temp.path(),
        &[
            json!({"method":"document.new","params":{"kind":"pcb","name":"Keep"}}),
            json!({"method":"project.open","params":{"path":path}}),
            json!({"method":"project.create","params":{"path":unused,"name":"Other","template":"sheet"}}),
            json!({"method":"project.save","params":{"path":path}}),
            json!({"method":"workspace.get"}),
        ],
    );
    for r in &rows[1..4] {
        assert!(r["error"].is_string(), "{r}");
    }
    assert_eq!(
        rows[0]["result"]["documents"],
        rows[4]["result"]["documents"]
    );
    assert_eq!(before, read(&path.join("project.json")));
    assert!(!unused.exists());
}

#[test]
fn selected_project_includes_generated_boards_and_all_disambiguates_names() {
    let temp = tempdir().unwrap();
    let one = temp.path().join("one");
    let all = temp.path().join("all");
    support::template(temp.path(), "C_0603");
    let rows = batch(
        temp.path(),
        &[
            json!({"method":"project.create","params":{"name":"Lab","template":"two_layer"}}),
            json!({"method":"project.create","params":{"name":"Lab","template":"sheet"}}),
            json!({"method":"parts.place","params":{"part_id":"C_0603","reference":"C1"}}),
            json!({"method":"sheet.to_pcb"}),
            json!({"method":"project.save","params":{"path":one}}),
            json!({"method":"project.save","params":{"path":all,"all":true}}),
        ],
    );
    for r in &rows {
        assert!(r.get("error").is_none(), "{r}");
    }
    assert_eq!(rows[4]["result"]["documents"].as_array().unwrap().len(), 2);
    assert_eq!(rows[5]["result"]["documents"].as_array().unwrap().len(), 4);
    assert!(all.join("Lab-2.SchDoc").is_file());
    assert!(all.join("Lab-2.PcbDoc").is_file());
    let restored = batch(
        temp.path(),
        &[json!({"method":"project.open","params":{"path":all}})],
    );
    let ws = &restored[0]["result"];
    let docs = &ws["documents"];
    assert_eq!(docs[3]["id"], ws["active"]);
    assert_eq!(
        docs[3]["data"]["source_sheet"],
        docs[2]["data"]["design_id"]
    );
    assert_eq!(
        docs[1]["data"]["source_sheet"],
        docs[0]["data"]["design_id"]
    );
}

#[test]
fn invalid_members_and_broken_links_never_open_half_a_project() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("sample");
    create(&path);
    let index = path.join("project.json");
    let original = read(&index);
    let check = || {
        let rows = batch(
            tmp.path(),
            &[
                json!({"method":"project.open","params":{"path":path}}),
                json!({"method":"workspace.get"}),
            ],
        );
        assert!(rows[0]["error"].is_string(), "{}", rows[0]);
        assert_eq!(rows[1]["result"]["documents"], json!([]));
    };
    for (field, bad) in [
        ("file", "../Outside.PcbDoc"),
        ("file", "Lab.SchDoc"),
        ("file", "missing.PcbDoc"),
        ("design_id", "unexpected"),
        ("kind", "sch"),
    ] {
        let mut invalid = original.clone();
        invalid["documents"][3][field] = json!(bad);
        fs::write(&index, invalid.to_string()).unwrap();
        check();
    }
    fs::write(&index, original.to_string()).unwrap();
    let pcb = path.join("Lab.PcbDoc");
    let saved = read(&pcb);
    for key in ["source_sheet", "design_id"] {
        let mut broken = saved.clone();
        broken["data"][key] = json!("missing");
        fs::write(&pcb, broken.to_string()).unwrap();
        check();
    }
    #[cfg(unix)]
    {
        let outside = tmp.path().join("outside.PcbDoc");
        fs::rename(&pcb, &outside).unwrap();
        fs::write(&outside, saved.to_string()).unwrap();
        std::os::unix::fs::symlink(outside, pcb).unwrap();
        check();
    }
}

#[test]
fn invalid_board_fails_before_publishing_the_new_directory() {
    let tmp = tempdir().unwrap();
    let path = tmp.path().join("sample");
    let output = tmp.path().join("incomplete");
    create(&path);
    let rows = batch(
        tmp.path(),
        &[
            json!({"method":"document.open","params":{"path":path.join("Lab.PcbDoc")}}),
            json!({"method":"project.save","params":{"path":output}}),
        ],
    );
    assert!(rows[1]["error"].is_string());
    assert!(!output.exists());
}

#[test]
fn old_path_links_become_portable_without_rewriting_the_originals() {
    let root = tempdir().unwrap();
    let file = |kind: &str, name: &str| {
        json!({
            "format":"pcbcraft.design","version":1,"kind":kind,"name":name,"revision":4,
            "data":{"objects":[]}
        })
    };
    let sheet = root.path().join("Legacy.SchDoc");
    let board = root.path().join("Legacy.PcbDoc");
    let first = file("sch", "Legacy.SchDoc");
    let mut second = file("pcb", "Legacy.PcbDoc");
    fs::write(&sheet, first.to_string()).unwrap();
    second["data"]["source_sheet"] = json!(sheet.canonicalize().unwrap());
    fs::write(&board, second.to_string()).unwrap();
    let saved = root.path().join("portable");
    let result = support::pcb(root.path())
        .args(["project", "save", "--open"])
        .arg(&sheet)
        .arg("--open")
        .arg(&board)
        .arg("--path")
        .arg(&saved)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let new_sheet = read(&saved.join("Legacy.SchDoc"));
    let new_board = read(&saved.join("Legacy.PcbDoc"));
    assert_eq!(new_sheet["revision"], 4);
    assert_eq!(new_board["revision"], 4);
    assert!(new_sheet["data"]["design_id"].is_string());
    assert_eq!(
        new_board["data"]["source_sheet"],
        new_sheet["data"]["design_id"]
    );
    assert_eq!(read(&sheet), first);
    assert_eq!(read(&board), second);
}
