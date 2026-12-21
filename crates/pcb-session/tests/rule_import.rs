#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};
use uuid::Uuid;
struct File(PathBuf);
impl File {
    fn new(text: &str) -> Self {
        let path = std::env::temp_dir().join(format!("pcbcraft-rules-{}.json", Uuid::now_v7()));
        fs::write(&path, text).unwrap();
        Self(path)
    }
    fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
    fn set(&self, text: &str) {
        fs::write(&self.0, text).unwrap();
    }
}
impl Drop for File {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
fn call(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m}: {e}"))
}
fn snapshot(s: &mut DesignSession) -> Value {
    call(s, "document.get", json!({}))
}
#[test]
fn preview_apply_and_undo_replace_rules_without_changing_other_data() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":150_000,"min_track_width":100_000}}),
    );
    let before = snapshot(&mut s);
    let file = File::new(
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"avoid_right_angles":true,"pair_channel_protection":true,"pair_channel_clearance":400000,"clearance":250000}}"#,
    );
    let preview = call(&mut s, "document.import_rules", json!({"path":file.path()}));
    assert_eq!(preview["preview"], true);
    assert_eq!(preview["replacement_scope"], json!(["data.rules"]));
    assert_eq!(
        preview["rules"],
        json!({"avoid_right_angles":true,"pair_channel_protection":true,"pair_channel_clearance":400_000,"clearance":250_000})
    );
    assert_eq!(snapshot(&mut s), before);
    assert!(
        s.request(
            "document.import_rules",
            json!({"path":file.path(),"preview":false})
        )
        .is_err()
    );
    assert_eq!(snapshot(&mut s), before);
    let result = call(
        &mut s,
        "document.import_rules",
        json!({"path":file.path(),"preview":false,"expected_revision":before["revision"],"expected_fingerprint":preview["fingerprint"]}),
    );
    assert_eq!(result["preview"], false);
    assert_eq!(result["revision"], before["revision"].as_u64().unwrap() + 1);
    let after = snapshot(&mut s);
    assert_eq!(after["data"]["rules"], preview["rules"]);
    assert_eq!(after["data"]["objects"], before["data"]["objects"]);
    call(&mut s, "document.undo", json!({}));
    assert_eq!(snapshot(&mut s)["data"], before["data"]);
}
#[test]
fn errors_never_change_the_document() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    let before = snapshot(&mut s);
    let file = File::new("");
    for contents in [
        "{",
        r#"{"format":"other","version":1,"rules":{}}"#,
        r#"{"format":"pcbcraft-rules","version":2,"rules":{}}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":[]}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"avoid_right_angles":"yes"}}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"clearance":-1}}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"pair_channel_protection":1}}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"pair_channel_clearance":-1}}"#,
        r#"{"format":"pcbcraft-rules","version":1,"rules":{"pair_channel_clearance":0.3}}"#,
    ] {
        file.set(contents);
        assert!(
            s.request("document.import_rules", json!({"path":file.path()}))
                .is_err(),
            "{contents}"
        );
        assert!(
            s.request(
                "document.import_rules",
                json!({"path":file.path(),"preview":false,"expected_revision":before["revision"],"expected_fingerprint":format!("{:x}",Sha256::digest(contents.as_bytes()))})
            )
            .is_err(),
            "{contents}"
        );
        assert_eq!(snapshot(&mut s), before);
    }
    file.set(r#"{"format":"pcbcraft-rules","version":1,"rules":{}}"#);
    assert!(
        s.request(
            "document.import_rules",
            json!({"path":file.path(),"preview":false,"expected_revision":123_456})
        )
        .is_err()
    );
    assert!(
        s.request(
            "document.import_rules",
            json!({"path":file.path(),"preview":"yes"})
        )
        .is_err()
    );
    assert_eq!(snapshot(&mut s), before);
}

#[test]
fn changed_file_after_preview_is_rejected() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    let before = snapshot(&mut s);
    let file = File::new(r#"{"format":"pcbcraft-rules","version":1,"rules":{"clearance":100}}"#);
    let preview = call(&mut s, "document.import_rules", json!({"path":file.path()}));
    assert_eq!(preview["fingerprint"].as_str().unwrap().len(), 64);
    file.set(r#"{"format":"pcbcraft-rules","version":1,"rules":{"clearance":200}}"#);
    assert!(s.request("document.import_rules",json!({"path":file.path(),"preview":false,"expected_revision":before["revision"],"expected_fingerprint":preview["fingerprint"]})).is_err());
    assert_eq!(snapshot(&mut s), before);
    assert!(
        s.request(
            "document.import_rules",
            json!({"path":file.path(),"preview":false,"expected_revision":before["revision"]})
        )
        .is_err()
    );
    assert_eq!(snapshot(&mut s), before);
}

#[test]
fn size_limit_accepts_one_mib_and_rejects_larger_files_without_mutation() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    let before = snapshot(&mut s);
    let mut contents = String::from(r#"{"format":"pcbcraft-rules","version":1,"rules":{}}"#);
    contents.push_str(&" ".repeat(1024 * 1024 - contents.len()));
    let file = File::new(&contents);
    let preview = call(&mut s, "document.import_rules", json!({"path":file.path()}));
    assert_eq!(snapshot(&mut s), before);
    contents.push(' ');
    file.set(&contents);
    for params in [
        json!({"path":file.path()}),
        json!({"path":file.path(),"preview":false,"expected_revision":before["revision"],"expected_fingerprint":preview["fingerprint"]}),
    ] {
        let error = s.request("document.import_rules", params).unwrap_err();
        assert!(error.contains("1 MiB"), "{error}");
        assert_eq!(snapshot(&mut s), before);
    }
}
