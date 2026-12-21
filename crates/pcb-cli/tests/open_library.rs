//! Test the ordinary public CLI with no credentials, Git executable, or cache.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn offline_first_run_places_all_six_families_and_keeps_their_provenance() {
    if option_env!("PCBCRAFT_SUITE_LIBRARY_RECEIPT").is_some() {
        // An authorized private edition is intentionally on a different channel.
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pcb"))
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("PATH", home.path())
        .env_remove("PCBCRAFT_LIBRARY_HOME")
        .args(["design", "--batch", "--fail-fast"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let ids = [
        "R_0603_10K",
        "C_0603_100NF",
        "L_0805_10UH",
        "LED_0603_K1",
        "HEADER_2x03_P254",
        "TP_1000UM",
    ];
    writeln!(input, "{}", json!({"method":"parts.list","params":{}})).unwrap();
    writeln!(
        input,
        "{}",
        json!({"method":"document.new","params":{"kind":"sch"}})
    )
    .unwrap();
    for id in ids {
        writeln!(
            input,
            "{}",
            json!({"method":"parts.place","params":{"part_id":id}})
        )
        .unwrap();
    }
    for method in ["parts.audit", "sheet.to_pcb", "parts.audit"] {
        writeln!(input, "{}", json!({"method":method,"params":{}})).unwrap();
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let results: Vec<Value> = std::str::from_utf8(&out.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap()["result"].take())
        .collect();
    assert_eq!(results.len(), ids.len() + 5);
    let list = &results[0];
    assert_eq!(list["total"], 124);
    assert_eq!(list["library"]["library_id"], "OpenBasics");
    assert!(list["commit"].is_null());
    let [sch, transfer, pcb] = &results[ids.len() + 2..] else {
        unreachable!()
    };
    assert!(
        transfer["documents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["kind"] == "pcb" && d["id"] == transfer["active"])
    );
    for audit in [sch, pcb] {
        assert_eq!(audit["baseline"], list["library"]);
        assert_eq!(
            audit["counts"],
            json!({"baseline":6,"changed":0,"unbound":0,"unknown":0,"unreviewed":6})
        );
        for id in ids {
            let item = audit["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|i| i["origin"]["part_id"] == id)
                .unwrap();
            assert_eq!(item["origin"]["original_kind"], "generated");
            assert_eq!(item["land_review"]["status"], "unverified");
        }
    }
    assert!(!home.path().join(".pcbcraft/github").exists());
}
