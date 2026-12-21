//! A separate local `IntLib` for each test, shared only by that test's CLI processes.
use serde_json::{Value, json};
use std::{path::Path, process::Command};

pub fn pcb(root: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_pcb"));
    command.env("PCBCRAFT_LIBRARY_HOME", root.join("parts-home"));
    command
}

fn parts(root: &Path, method: &str, params: &Value) -> Value {
    let output = pcb(root)
        .args(["parts", method, "--params", &params.to_string()])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "parts.{method}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

pub fn install(root: &Path, path: &Path) {
    let preview = parts(root, "install", &json!({"path":path,"preview":true}));
    assert_eq!(preview["installed"], false);
    assert_eq!(preview["current_sha256"], "none");
    let result = parts(
        root,
        "install",
        &json!({"path":path,"preview":false,
            "expected_sha256":preview["sha256"],"expected_current":preview["current_sha256"]}),
    );
    assert_eq!(result["installed"], true);
    assert_eq!(result["sha256"], preview["sha256"]);
}

// The workbench test installs the IntLib it compiled itself.
#[allow(dead_code)]
pub fn template(root: &Path, id: &str) {
    let path = root.join("Fixture.IntLib");
    let built = parts(
        root,
        "build",
        &json!({"path":path,"library_id":"Fixture",
            "items":[{"part_id":id,"template_id":id}]}),
    );
    assert_eq!(built["total"], 1);
    install(root, &path);
}
