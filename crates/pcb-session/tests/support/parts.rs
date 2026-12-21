//! A private test library, shared between sessions only for the lifetime of
//! its temporary directory. No desktop configuration or remote access.
use pcb_session::design::DesignSession;
use serde_json::json;

pub fn library(part_id: &str) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("Test.IntLib");
    let mut s = DesignSession::with_library_home(home.path().to_owned());
    s.request(
        "parts.build",
        json!({"path":path,"library_id":"Test","items":[{"part_id":part_id,"template_id":part_id}]}),
    )
    .unwrap();
    let preview = s
        .request("parts.install", json!({"path":path,"preview":true}))
        .unwrap();
    let installed = s
        .request(
            "parts.install",
            json!({"path":path,"preview":false,
        "expected_sha256":preview["sha256"],"expected_current":preview["current_sha256"]}),
        )
        .unwrap();
    assert_eq!(installed["installed"], true);
    home
}
