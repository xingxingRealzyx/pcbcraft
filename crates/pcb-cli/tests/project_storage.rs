//! Native project members share models. Standalone exports must remain portable.
mod support;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, process::Stdio};
use tempfile::tempdir;

fn batch(root: &Path, rows: &[Value]) -> Vec<Value> {
    let mut child = support::pcb(root)
        // Each test home starts with a separate, empty copper cache.
        .env("HOME", root)
        .env("LOCALAPPDATA", root)
        .env("XDG_CACHE_HOME", root)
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
    let replies: Vec<_> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), rows.len());
    replies
}

fn read(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn fixture(root: &Path) -> Value {
    support::template(root, "R_0603");
    let rows = batch(
        root,
        &[
            json!({"method":"document.new","params":{"kind":"sch","name":"Lab"}}),
            json!({"method":"parts.place","params":{"part_id":"R_0603","reference":"R1","x":0,"y":0}}),
            json!({"method":"object.add_many","params":{"objects":[
                {"type":"net_label","name":"TEST","x":-5_080_000,"y":0},
                {"type":"net_label","name":"GND","x":5_080_000,"y":0}
            ]}}),
            json!({"method":"sheet.to_pcb","params":{"layer_count":4}}),
            json!({"method":"board.outline","params":{"w":20_000_000,"h":16_000_000}}),
            json!({"method":"board.pour","params":{"net":"GND","layer":"F.Cu","remove_islands":true}}),
            json!({"method":"project.save","params":{"path":root.join("project"),"all":true}}),
            json!({"method":"workspace.get"}),
        ],
    );
    for row in &rows {
        assert!(row.get("error").is_none(), "{row}");
    }
    rows.last().unwrap()["result"]["documents"].clone()
}

#[test]
fn one_snapshot_for_sheet_and_board_reopens_offline_and_exports_portably() {
    let src = tempdir().unwrap();
    let initial = fixture(src.path());
    let root = src.path().join("project");
    let models = initial[0]["data"]["models"].as_object().unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!(initial[1]["data"]["models"], initial[0]["data"]["models"]);
    let shared = root.join("models");
    let mut snapshots = fs::read_dir(&shared).unwrap();
    let snapshot = snapshots.next().unwrap().unwrap().path();
    assert!(snapshots.next().is_none());
    drop(snapshots);
    let bytes = fs::read(&snapshot).unwrap();
    let digest = format!("{:x}", Sha256::digest(&bytes));
    assert_eq!(snapshot, shared.join(format!("{digest}.json")));
    let (key, model) = models.iter().next().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&bytes).unwrap(), *model);
    for file in ["Lab.SchDoc", "Lab.PcbDoc"] {
        let stored = read(&root.join(file));
        assert_eq!(stored["format"], "pcbcraft.design");
        assert_eq!(stored["version"], 2);
        assert_eq!(stored["storage"]["models"][key], digest);
        assert!(stored["data"].get("models").is_none());
    }
    let zone = |data: &Value| {
        data["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["type"] == "zone")
            .unwrap()
            .clone()
    };
    assert!(
        !zone(&initial[1]["data"])["filled_polygons"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert!(
        zone(&read(&root.join("Lab.PcbDoc"))["data"])
            .get("filled_polygons")
            .is_none()
    );

    let offline = tempdir().unwrap();
    let standalone = offline.path().join("Lab.PcbDoc");
    let moved = src.path().join("moved");
    fs::rename(&root, &moved).unwrap();
    let rows = batch(
        offline.path(),
        &[
            json!({"method":"project.open","params":{"path":moved}}),
            json!({"method":"document.save_as","params":{"path":standalone}}),
        ],
    );
    let ws = &rows[0]["result"];
    assert_eq!(ws["documents"][1]["id"], ws["active"]);
    for i in 0..2 {
        assert_eq!(ws["documents"][i]["data"], initial[i]["data"]);
        assert_eq!(ws["documents"][i]["revision"], initial[i]["revision"]);
    }
    assert!(rows[1].get("error").is_none(), "{}", rows[1]);
    drop(src);
    let saved = read(&standalone);
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["data"], initial[1]["data"]);
    let opened = batch(
        offline.path(),
        &[json!({"method":"document.open","params":{"path":standalone}})],
    );
    assert_eq!(
        opened[0]["result"]["documents"][0]["data"],
        initial[1]["data"]
    );
}

#[test]
fn missing_or_changed_snapshot_never_opens_a_partial_project() {
    let dir = tempdir().unwrap();
    fixture(dir.path());
    let root = dir.path().join("project");
    let path = fs::read_dir(root.join("models"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut changed = read(&path);
    changed["manifest"]["name"] = json!("Changed");
    fs::write(&path, changed.to_string()).unwrap();
    let reject = || {
        let rows = batch(
            dir.path(),
            &[
                json!({"method":"project.open","params":{"path":root}}),
                json!({"method":"workspace.get"}),
            ],
        );
        assert!(rows[0]["error"].is_string(), "{}", rows[0]);
        assert_eq!(rows[1]["result"]["documents"], json!([]));
    };
    reject();
    fs::remove_file(path).unwrap();
    reject();
}

#[test]
fn missing_pour_proof_cannot_open_an_empty_plane_as_filled() {
    let dir = tempdir().unwrap();
    fixture(dir.path());
    let root = dir.path().join("project");
    let pcb = root.join("Lab.PcbDoc");
    let mut saved = read(&pcb);
    let storage = saved["storage"].as_object_mut().unwrap();
    assert!(storage["models"].is_object());
    assert!(storage.remove("pours").is_some());
    fs::write(pcb, saved.to_string()).unwrap();
    let rows = batch(
        dir.path(),
        &[
            json!({"method":"project.open","params":{"path":root}}),
            json!({"method":"workspace.get"}),
        ],
    );
    assert!(rows[0]["error"].is_string(), "{}", rows[0]);
    assert_eq!(rows[1]["result"]["documents"], json!([]));
}

#[test]
fn save_as_can_explicitly_replace_an_unreadable_destination() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("damaged.PcbDoc");
    fs::write(&path, b"damaged").unwrap();
    let rows = batch(
        dir.path(),
        &[
            json!({"method":"document.new","params":{"kind":"pcb","name":"Board"}}),
            json!({"method":"document.save_as","params":{"path":path}}),
            json!({"method":"document.save_as","params":{"path":path,"overwrite":true}}),
        ],
    );
    assert!(rows[1]["error"].is_string());
    assert!(rows[2].get("error").is_none(), "{}", rows[2]);
    let saved = read(&path);
    assert_eq!(saved["version"], 1);
    assert_eq!(saved["data"], rows[0]["result"]["documents"][0]["data"]);
}

#[test]
fn editing_a_project_member_keeps_shared_models_and_rebuildable_copper() {
    let dir = tempdir().unwrap();
    let mut original = fixture(dir.path());
    let root = dir.path().join("project");
    let pcb = root.join("Lab.PcbDoc");
    let before = read(&pcb);
    let rows = batch(
        dir.path(),
        &[
            json!({"method":"project.open","params":{"path":root}}),
            json!({"method":"document.configure","params":{"changes":{"title":"Edited"}}}),
            json!({"method":"document.save"}),
        ],
    );
    for row in &rows {
        assert!(row.get("error").is_none(), "{row}");
    }
    let saved = read(&pcb);
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["storage"]["models"], before["storage"]["models"]);
    assert!(saved["storage"]["pours"].is_object());
    assert!(saved["data"].get("models").is_none());
    let cold = tempdir().unwrap();
    let opened = batch(
        cold.path(),
        &[json!({"method":"project.open","params":{"path":root}})],
    );
    let docs = &opened[0]["result"]["documents"];
    original[1]["data"]["title"] = json!("Edited");
    assert_eq!(docs[0]["data"], original[0]["data"]);
    assert_eq!(docs[1]["data"], original[1]["data"]);
    assert_eq!(docs[1]["revision"], saved["revision"]);
}
