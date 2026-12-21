use super::*;
use crate::design::{DesignSession, desktop::live_read};
use serde_json::json;
use tempfile::tempdir;

#[test]
fn get_merge_and_reset_are_independent_of_documents() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("workbench.json");
    let target = json!({"path":path});
    let mut s = DesignSession::default();
    let defaults = s.request("preferences.get", target.clone()).unwrap();
    assert!(!path.exists());
    assert_eq!(
        defaults,
        json!({"language":"zh","unit":"mm","theme":"system","density":"normal","layout":"design","snapshots":true,"interval":60,
        "keys":{"select":"v","fit":"f","route":"x","measure":"m","width":"w","filter":"q"}})
    );
    let changes = json!({"theme":"dark","language":"en","unit":"mil","density":"compact","layout":"focus","snapshots":false,"interval":180,"keys":{"fit":"a"}});
    let first = s
        .request("preferences.set", json!({"path":path,"changes":changes}))
        .unwrap();
    assert_eq!(first["keys"]["fit"], "a");
    assert_eq!(first["keys"]["route"], "x");
    assert_eq!(first["interval"], 180);
    let second = s
        .request(
            "preferences.set",
            json!({"path":path,"changes":{"theme":"light","keys":{"route":"z"}}}),
        )
        .unwrap();
    assert_eq!(second["keys"]["fit"], "a");
    assert_eq!(second["keys"]["route"], "z");
    assert_eq!(second["theme"], "light");
    assert_eq!(second["snapshots"], false);
    assert_eq!(
        s.request("preferences.get", target.clone()).unwrap(),
        second
    );
    assert_eq!(
        s.request("preferences.reset", target.clone()).unwrap(),
        defaults
    );
    assert_eq!(s.request("preferences.get", target).unwrap(), defaults);
    assert!(!s.has_unsaved());
}

#[test]
fn reject_invalid_patch_without_changing_existing_bytes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("prefs.json");
    let original = br#"{"language":"en","theme":"dark","keys":{"select":"a"}}"#;
    fs::write(&path, original).unwrap();
    for changes in [
        json!(null),
        json!([]),
        json!({"foo":1}),
        json!({"theme":"midnight"}),
        json!({"layout":"dashboard"}),
        json!({"language":"fr"}),
        json!({"interval":90}),
        json!({"interval":"60"}),
        json!({"snapshots":1}),
        json!({"density":null}),
        json!({"unit":"inch"}),
        json!({"keys":[]}),
        json!({"keys":{"unknown":"c"}}),
        json!({"keys":{"fit":"a"}}),
        json!({"keys":{"fit":"v"}}),
        json!({"keys":{"fit":"r"}}),
        json!({"keys":{"fit":"l"}}),
        json!({"keys":{"fit":"F"}}),
        json!({"keys":{"fit":"zz"}}),
    ] {
        assert!(
            request("preferences.set", &json!({"path":path,"changes":changes})).is_err(),
            "{changes}"
        );
        assert_eq!(fs::read(&path).unwrap(), original);
    }
}

#[test]
fn broken_or_foreign_files_are_never_overwritten() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("workbench.json");
    for bad in [
        "",
        "{",
        "[]",
        "null",
        r#"{"keys":{"filter":"w"}}"#,
        r#"{"format":"pcbcraft.design","version":1}"#,
        r#"{"language":"zh","language":"en"}"#,
        r#"{"theme":"red"}"#,
        r#"{"keys":["v","f","x","m","w","q"]}"#,
    ] {
        fs::write(&path, bad).unwrap();
        for method in ["preferences.get", "preferences.set", "preferences.reset"] {
            let mut params = json!({"path":path});
            if method == "preferences.set" {
                params["changes"] = json!({"theme":"light"});
            }
            assert!(request(method, &params).is_err(), "{method} accepted {bad}");
            assert_eq!(fs::read_to_string(&path).unwrap(), bad);
        }
    }
}

#[test]
fn explicit_regular_local_files_only() {
    let dir = tempdir().unwrap();
    for method in ["preferences.get", "preferences.set", "preferences.reset"] {
        assert!(!live_read(method));
        assert!(request(method, &json!({})).is_err());
        assert!(request(method, &json!({"path":dir.path()})).is_err());
    }
    #[cfg(unix)]
    {
        let file = dir.path().join("original.json");
        let link = dir.path().join("link.json");
        fs::write(&file, "{}").unwrap();
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(request("preferences.reset", &json!({"path":link})).is_err());
        assert_eq!(fs::read_to_string(file).unwrap(), "{}");
    }
}
