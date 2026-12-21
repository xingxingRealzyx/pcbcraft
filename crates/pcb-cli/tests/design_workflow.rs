//! Keep the documented NDJSON recipe executable, including admission and undo.
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

const DEMO: &str = include_str!("../../../docs/design-workflow.ndjson");

fn batch(input: &str) -> Vec<Value> {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pcb"))
        .env("PCBCRAFT_LIBRARY_HOME", home.path())
        .args(["design", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect()
}

#[test]
fn autonomous_example_combines_placement_with_a_branch_route() {
    let lines = include_str!("../../../docs/design-auto.ndjson");
    let replies = batch(lines);
    assert_eq!(replies.len(), lines.lines().count());
    for reply in &replies {
        assert!(reply.get("error").is_none(), "{reply}");
    }
    let review = replies
        .iter()
        .map(|r| &r["result"])
        .find(|r| r["stage"] == "ready")
        .unwrap();
    assert!(
        review["search"]["strategies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == "保留局部改进")
    );
    let winner = review["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == review["recommended_id"])
        .unwrap();
    assert_eq!(winner["changes"]["nets"].as_array().unwrap().len(), 5);
    assert_eq!(winner["moved"], json!(["R1", "R2"]));
    assert!(
        winner["evaluation"]["metrics"]["track_length_nm"]
            .as_i64()
            .unwrap()
            < review["candidates"][0]["evaluation"]["metrics"]["track_length_nm"]
                .as_i64()
                .unwrap()
    );
}

#[test]
fn documented_global_example_reorders_the_signal_chain() {
    let input = include_str!("../../../docs/design-global.ndjson");
    let replies = batch(input);
    assert_eq!(replies.len(), input.lines().count());
    for reply in &replies {
        assert!(reply.get("error").is_none(), "{reply}");
    }
    assert_eq!(replies.last().unwrap()["result"]["fully_connected"], true);
}

#[test]
fn documented_example_adopts_once_then_reverts() {
    let replies = batch(DEMO);
    assert_eq!(replies.len(), DEMO.lines().count());
    for row in &replies {
        assert!(row.get("error").is_none(), "{row}");
    }
    assert_eq!(replies.last().unwrap()["result"]["object"]["x"], 4_000_000);
}

#[test]
fn no_direct_edit_or_save_in_a_live_task() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("bypass.PcbDoc");
    let requests = [
        json!({"method":"document.rules","params":{"rules":{}}}),
        json!({"method":"object.remove","params":{"id":"a"}}),
        json!({"method":"document.save_as","params":{"path":file}}),
        json!({"method":"task.next"}),
        json!({"method":"task.cancel","bind":{"task_id":"task#/task_id"}}),
        json!({"method":"document.rules","params":{"rules":{}}}),
    ];
    let lines = DEMO
        .lines()
        .take_while(|line| !line.contains("task.trial"))
        .map(str::to_owned)
        .chain(requests.iter().map(Value::to_string))
        .collect::<Vec<_>>();
    let replies = batch(&lines.join("\n"));
    let last = &replies[replies.len() - requests.len()..];
    for reply in &last[..3] {
        assert!(reply["error"].as_str().unwrap().contains("task.trial"));
    }
    assert_eq!(last[3]["result"]["active"], true);
    assert_eq!(last[4]["result"]["active"], false);
    assert!(last[5].get("error").is_none());
    assert!(!file.exists());
}

#[test]
fn documented_margin_example_rechecks_the_bend_and_stops_early() {
    let input = include_str!("../../../docs/design-margin.ndjson");
    let replies = batch(input);
    assert_eq!(replies.len(), input.lines().count());
    for reply in &replies {
        assert!(reply.get("error").is_none(), "{reply}");
    }
    let task = &replies[4]["result"];
    assert_eq!(task["search"]["strategies"][0], "仿真偏斜补偿");
    assert!(task["remaining_budget"].as_u64().unwrap() > 0);
    assert_eq!(
        task["candidates"][0]["comparison"]["delta"]["bend_count"],
        0
    );
}
