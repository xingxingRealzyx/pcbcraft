//! All requests use the installed command surface without a window or a daemon.
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Output, Stdio},
};
use tempfile::tempdir;

fn run(dir: &Path, args: &[&str], input: &str) -> Output {
    let mut child = support::pcb(dir)
        .current_dir(dir)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn success(dir: &Path, args: &[&str]) -> Value {
    let out = run(dir, args, "");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn rejection(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args, "");
    assert!(!out.status.success(), "{args:?}");
    assert!(out.stdout.is_empty());
    String::from_utf8(out.stderr).unwrap()
}

fn lines(out: &Output) -> Vec<Value> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn named_results_carry_ids_and_revisions_across_eco_and_board_edits() {
    let tmp = tempdir().unwrap();
    support::template(tmp.path(), "R_0603");
    let out = run(
        tmp.path(),
        &["design", "--batch", "--fail-fast"],
        r#"
{"method":"project.create","params":{"name":"Demo","template":"two_layer"},"as":"proj"}
{"method":"parts.place","params":{"part_id":"R_0603","reference":"R1","x":0,"y":0}}
{"method":"sheet.eco","bind":{"board_id":"proj#/documents/1/id"},"as":"eco"}
{"method":"sheet.apply_eco","bind":{"board_id":"eco#/board_id","board_revision":"eco#/board_revision","expected_revision":"eco#/sheet_revision"}}
{"method":"query.probe","params":{"reference":"R1","pin":"1"}}
{"method":"document.summary","as":"board"}
{"method":"board.outline","params":{"w":40000000,"h":24000000},"bind":{"expected_revision":"board#/revision"}}
{"method":"project.save","params":{"path":"project"}}
"#,
    );
    let rows = lines(&out);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rows.len(), 8);
    assert_eq!(rows[2]["result"]["changes"][0]["reference"], "R1");
    assert_eq!(rows[3]["result"]["active"], rows[2]["result"]["board_id"]);
    assert_eq!(rows[4]["result"]["matches"][0]["board_reference"], "R1");
    assert_eq!(rows[5]["result"]["counts"]["pad"], 2);
    assert_eq!(rows[6]["result"]["committed"], true);
    let reopened = success(tmp.path(), &["project", "open", "--path", "project"]);
    assert_eq!(
        reopened["documents"][1]["revision"],
        rows[6]["result"]["revision"]
    );
    assert_eq!(reopened["active"], reopened["documents"][1]["id"]);
}

#[test]
fn bad_bindings_and_duplicate_names_fail_before_changes() {
    let tmp = tempdir().unwrap();
    let input = r#"{"method":"document.new","params":{"kind":"pcb"},"as":"board"}
{"method":"document.new","params":{"kind":"pcb"},"as":"board"}
{"method":"document.close","params":{"discard":true},"bind":{"id":"board#/missing"}}
{"method":"document.close","params":{"discard":true,"id":"explicit"},"bind":{"id":"board#/active"}}
{"method":"workspace.get"}
{"method":"document.get","bind":{"id":"board#/active"}}
"#;
    let out = run(tmp.path(), &["design", "--batch"], input);
    assert!(out.status.success());
    let rows = lines(&out);
    assert_eq!(rows.len(), 6);
    assert!(rows[1..4].iter().all(|r| r["error"].is_string()));
    assert_eq!(rows[4]["result"]["documents"].as_array().unwrap().len(), 1);
    assert_eq!(rows[5]["result"]["id"], rows[0]["result"]["active"]);
    let stopped = run(tmp.path(), &["design", "--batch", "--fail-fast"], input);
    assert!(!stopped.status.success());
    assert_eq!(lines(&stopped).len(), 2);
    assert!(String::from_utf8_lossy(&stopped.stderr).contains("第 2 行"));
}

#[test]
fn save_as_and_result_use_new_files_and_preserve_originals() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let blank = success(
        dir,
        &[
            "document",
            "new",
            "--kind",
            "pcb",
            "--name",
            "001",
            "--save-as",
            "base.PcbDoc",
        ],
    );
    assert_eq!(blank["result"]["documents"][0]["name"], "001.PcbDoc");
    let before = fs::read(dir.join("base.PcbDoc")).unwrap();
    fs::write(dir.join("input.json"), r#"{"w":25000000,"h":34000000}"#).unwrap();
    let args = [
        "board",
        "outline",
        "--open",
        "base.PcbDoc",
        "--params",
        "@input.json",
        "--save-as",
        "new.PcbDoc",
        "--result",
        "result.json",
    ];
    let reply = success(dir, &args);
    assert_eq!(reply["method"], "board.outline");
    let output = fs::read(dir.join("result.json")).unwrap();
    let result: Value = serde_json::from_slice(&output).unwrap();
    assert_eq!(result["result"]["area_mm2"], 850.0);
    assert_eq!(
        success(dir, &["design", "document.summary", "--open", "new.PcbDoc"])["counts"]["outline"],
        1
    );
    rejection(dir, &args);
    rejection(
        dir,
        &[
            "board",
            "outline",
            "--open",
            "base.PcbDoc",
            "--params",
            "@input.json",
            "--preview",
            "--save-as",
            "preview.PcbDoc",
        ],
    );
    rejection(
        dir,
        &[
            "document",
            "new",
            "--kind",
            "pcb",
            "--save-as",
            "base.PcbDoc",
        ],
    );
    rejection(
        dir,
        &[
            "document",
            "new",
            "--kind",
            "pcb",
            "--save-as",
            "same.PcbDoc",
            "--result",
            "same.PcbDoc",
        ],
    );
    rejection(
        dir,
        &[
            "board",
            "outline",
            "--open",
            "base.PcbDoc",
            "--params",
            "@input.json",
            "--w",
            "1",
        ],
    );
    assert!(!dir.join("preview.PcbDoc").exists());
    assert!(!dir.join("same.PcbDoc").exists());
    assert_eq!(fs::read(dir.join("base.PcbDoc")).unwrap(), before);
    assert_eq!(fs::read(dir.join("result.json")).unwrap(), output);
}

#[test]
fn restored_snapshot_is_detached_and_stale_reports_cannot_render() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    success(
        dir,
        &[
            "document",
            "new",
            "--kind",
            "pcb",
            "--save-as",
            "new.PcbDoc",
        ],
    );
    let initial = success(dir, &["document", "get", "--open", "new.PcbDoc"]);
    let create = [
        "snapshot",
        "create",
        "--open",
        "new.PcbDoc",
        "--out",
        "archive.json",
    ];
    let snapshot = success(dir, &create);
    assert_eq!(snapshot["revision"], initial["revision"]);
    rejection(dir, &create);
    let restored = success(dir, &["snapshot", "restore", "--path", "archive.json"]);
    let doc = &restored["documents"][0];
    assert_eq!(doc["data"]["detached"], true);
    assert_ne!(doc["data"]["design_id"], initial["data"]["design_id"]);
    assert!(doc["path"].is_null());
    assert!(
        rejection(
            dir,
            &[
                "render",
                "field",
                "--open",
                "new.PcbDoc",
                "--out",
                "stale.png",
                "--report",
                r#"{"board_data_sha256":"bad"}"#
            ]
        )
        .contains("指纹")
    );
    assert!(!dir.join("stale.png").exists());
}

#[test]
fn typed_parameters_and_execution_modes_are_discoverable() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let measure = success(
        dir,
        &[
            "query",
            "measure",
            "--start",
            r#"{"x":3,"y":0}"#,
            "--end",
            r#"{"x":0,"y":4}"#,
        ],
    );
    assert_eq!(measure["dx_nm"], -3);
    assert_eq!(measure["length_nm"], 5.0);
    assert_eq!(measure["length_mm"], 0.000_005);
    let result = success(
        dir,
        &[
            "design",
            "query.measure",
            "--params",
            &json!({"start":{"x":3,"y":0},"end":{"x":0,"y":4}}).to_string(),
        ],
    );
    assert_eq!(measure, result);
    assert!(rejection(dir, &["history", "start"]).contains("--batch"));
    assert!(rejection(dir, &["view", "capture"]).contains("--attach"));
    let modes = success(dir, &["commands", "history.start", "--json"]);
    assert_eq!(modes["batch_only"], true);
    let dirs = success(dir, &["commands", "--json"]);
    let entries = dirs.as_array().unwrap();
    assert_eq!(entries.iter().filter(|e| e["headless"] == false).count(), 3);
    for e in entries {
        if e["headless"] == false {
            assert_eq!(e["attached"], true);
        }
    }
}

#[test]
fn example_checks_route_and_drc_before_releasing_the_reviewed_manufacturing_files() {
    let tmp = tempdir().unwrap();
    let dir = tmp.path();
    let args = ["design", "--batch", "--fail-fast"];
    let input = include_str!("../../../docs/examples/routing.ndjson");
    let bad = input.replace(r#""/valid":true"#, r#""/valid":false"#);
    let rejected = run(dir, &args, &bad);
    assert!(!rejected.status.success());
    assert!(
        lines(&rejected).last().unwrap()["error"]
            .as_str()
            .unwrap()
            .contains("/valid")
    );
    let folder = dir.join("fabrication");
    assert!(!folder.exists());
    let output = run(dir, &args, input);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let rows = lines(&output);
    assert_eq!(rows[4]["result"]["unconnected_count"], 0);
    assert_eq!(
        rows[5]["result"]["preview_sha256"],
        rows[6]["result"]["preview_sha256"]
    );
    assert!(folder.join("manifest.json").is_file());
    assert!(folder.join("Board-F_Cu.gbr").is_file());
    assert!(folder.join("Board-B_Cu.gbr").is_file());
}

#[test]
fn zero_airwires_do_not_give_warning_only_boards_a_success_exit_code() {
    let dir = tempdir().unwrap();
    let board = "draft.PcbDoc";
    let made = run(
        dir.path(),
        &["design", "--batch", "--fail-fast"],
        r#"
{"method":"document.new","params":{"kind":"pcb"}}
{"method":"board.outline","params":{"w":20000000,"h":16000000}}
{"method":"object.add","params":{"object":{"id":"short","net":"S","type":"track","layer":"F.Cu","width":200000,"x":0,"y":0,"x2":80000,"y2":0}}}
{"method":"document.save","params":{"path":"draft.PcbDoc"}}
"#,
    );
    assert!(
        made.status.success(),
        "{}",
        String::from_utf8_lossy(&made.stdout)
    );
    for args in [
        vec!["drc", board, "--json"],
        vec!["board", "routing-audit", "--open", board],
        vec!["design", "board.drc", "--open", board],
    ] {
        let out = run(dir.path(), &args, "");
        assert!(!out.status.success(), "{args:?}");
        let report: Value = serde_json::from_slice(&out.stdout)
            .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&out.stderr)));
        assert_eq!(report["unconnected_count"], 0);
        assert_eq!(report["routing_quality"]["status"], "HOLD");
        assert_eq!(report["routing_quality"]["by_code"]["SHORT_SEGMENT"], 1);
    }
    let fixed = run(
        dir.path(),
        &[
            "design",
            "object.update",
            "--open",
            board,
            "--params",
            r#"{"id":"short","changes":{"x2":200000}}"#,
            "--save-as",
            "fixed.PcbDoc",
        ],
        "",
    );
    assert!(
        fixed.status.success(),
        "{}",
        String::from_utf8_lossy(&fixed.stderr)
    );
    let clean = success(
        dir.path(),
        &["board", "routing-audit", "--open", "fixed.PcbDoc"],
    );
    assert_eq!(clean["routing_quality"]["status"], "PASS");
}
