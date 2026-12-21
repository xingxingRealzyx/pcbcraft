use super::{Value, json, methods};
use crate::design::DesignSession;
use std::{collections::BTreeSet, fs, path::Path};

fn names(values: &Value) -> BTreeSet<&str> {
    let values = values.as_array().unwrap();
    let mut result = BTreeSet::new();
    for v in values {
        let s = v.as_str().unwrap();
        assert!(
            s.bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        );
        assert!(
            !s.is_empty() && result.insert(s),
            "invalid or duplicate parameter {s}"
        );
    }
    result
}

#[test]
fn metadata_is_consistent() {
    let entries = methods();
    let commands = entries.as_array().unwrap();
    let mut previous = "";
    for entry in commands {
        let method = entry["method"].as_str().unwrap();
        assert!(method > previous, "duplicate or unordered method {method}");
        previous = method;
        assert!(!entry["description"].as_str().unwrap().trim().is_empty());
        let params = names(&entry["params"]);
        let required = names(&entry["required"]);
        assert!(required.is_subset(&params), "{method}");
        assert_eq!(
            required.contains("preview"),
            entry["preview"] == "required",
            "{method}"
        );
        assert_eq!(
            params.contains("preview"),
            !matches!(entry["preview"].as_str(), Some("none" | "only")),
            "{method}"
        );
        if let Some(alias) = entry.get("alias_of") {
            let target = commands.iter().find(|e| e["method"] == *alias).unwrap();
            for field in ["effect", "preview", "params", "required"] {
                assert_eq!(target[field], entry[field], "{method}");
            }
        }
    }
}

// A source check in the reverse direction catches newly added dispatch arms
// even when no callers use them yet. Look for dotted names in match patterns,
// matches! lists and comparisons, independent of the domain name.
fn collect_dispatch(path: &Path, methods: &mut BTreeSet<String>) {
    if path.is_dir() {
        for entry in fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            if entry.file_name() != "tests" {
                collect_dispatch(&entry.path(), methods);
            }
        }
        return;
    }
    // Desktop allowlists describe transport permissions. They are not
    // additional command handlers in DesignSession.
    if path.extension().is_none_or(|ext| ext != "rs")
        || path.ends_with("tests.rs")
        || path.ends_with("design/desktop.rs")
        || path.ends_with("design/catalog.rs")
    {
        return;
    }
    let source = fs::read_to_string(path).unwrap();
    let source = source.split("mod tests {").next().unwrap();
    for (offset, _) in source.match_indices('"') {
        let Some((name, after)) = source[offset + 1..].split_once('"') else {
            break;
        };
        let Some((domain, action)) = name.split_once('.') else {
            continue;
        };
        if domain.is_empty()
            || action.is_empty()
            || name == "pcbcraft.design"
            || !domain.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
            || !action
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'/'))
        {
            continue;
        }
        let after = after.trim_start();
        let before = source[..offset].trim_end();
        if after.starts_with("=>")
            || after.starts_with("if ")
            || after.starts_with('|')
            || before.ends_with('|')
            || before.ends_with("==")
            || before.ends_with("!=")
        {
            methods.insert(name.to_owned());
        }
    }
}

#[test]
fn registry_covers_rust_dispatch() {
    let mut found = BTreeSet::new();
    collect_dispatch(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    let registered: BTreeSet<_> = methods()
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["method"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        found == registered,
        "unregistered: {:?}, no dispatch: {:?}",
        found.difference(&registered).collect::<Vec<_>>(),
        registered.difference(&found).collect::<Vec<_>>()
    );
}

#[test]
fn registered_commands_reach_their_handlers() {
    // Empty payloads intentionally exercise argument validation without
    // supplying file paths or applying user data.
    for entry in methods().as_array().unwrap() {
        let method = entry["method"].as_str().unwrap();
        let kind = if method.starts_with("board.") {
            "pcb"
        } else if method.starts_with("library.asset") || method.starts_with("component.") {
            "schlib"
        } else if method.starts_with("library.") {
            "libpkg"
        } else if method.starts_with("database.") {
            "dblib"
        } else {
            "sch"
        };
        let home = tempfile::tempdir().unwrap();
        let mut session = DesignSession::with_library_home(home.path().to_owned());
        session
            .request("document.new", json!({"kind":kind}))
            .unwrap();
        if method == "library.extract" {
            session.docs[0].file.kind = "intlib".into();
        }
        if let Err(error) = session.request(method, json!({})) {
            for marker in [
                "未知方法",
                "未知器件命令",
                "未知原理图交换命令",
                "unknown component request",
                "unknown library request",
                "unsupported asset command",
                "unknown database library command",
                "is unavailable in document type",
            ] {
                assert!(!error.contains(marker), "{method}: {error}");
            }
        }
    }
}
