use super::*;
use crate::design::{DesignFile, DesignSession};

#[test]
fn native_board_and_document_checks_include_related_objects_without_mutating_revision() {
    let mut session = DesignSession::default();
    session
        .request("document.new", json!({"kind":"pcb"}))
        .unwrap();
    session.request("object.add_many", json!({"objects":[
        {"id":"track","type":"track","net":"A","x":1_000_000,"y":2_000_000,"x2":3_000_000,"y2":2_000_000,"width":300_000,"layer":"Bottom Layer"},
        {"id":"via","type":"via","net":"B","x":2_000_000,"y":2_000_000,"diameter":700_000,"drill":300_000,"layer":"Bottom Layer"}
    ]})).unwrap();
    let before = session.request("document.get", json!({})).unwrap();
    for method in ["document.validate", "board.drc"] {
        let report = session.request(method, json!({})).unwrap();
        let short = report["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["code"] == "COPPER_SHORT")
            .unwrap();
        let ids = short["object_ids"].as_array().unwrap();
        assert!(ids.contains(&json!("track")) && ids.contains(&json!("via")));
        assert_eq!(short["layers"], json!(["Bottom Layer"]));
        assert!(
            short["locations_nm"]
                .as_array()
                .unwrap()
                .contains(&json!([2_000_000, 2_000_000]))
        );
        assert_eq!(report["document_id"], before["id"]);
        assert_eq!(report["revision"], before["revision"]);
        assert_eq!(session.request("document.get", json!({})).unwrap(), before);
    }
}

#[cfg(unix)]
#[test]
fn drc_refills_only_a_disposable_copy_with_project_rules_and_explicit_units() {
    use std::{os::unix::fs::PermissionsExt, sync::Arc};
    let project = tempdir().unwrap();
    let original = project
        .path()
        .canonicalize()
        .unwrap()
        .join("Board.kicad_pcb");
    fs::write(&original, "saved board").unwrap();
    fs::write(original.with_extension("kicad_pro"), "project rules").unwrap();
    fs::write(original.with_extension("kicad_dru"), "custom rules").unwrap();
    let cli = project.path().join("fake-kicad-cli");
    fs::write(&cli, r#"#!/bin/sh
set -eu
last=''; output=''; units=''; project=''; refill=0; all=0; source=''
for arg in "$@"; do
  case "$last" in
    --output) output="$arg" ;;
    --units) units="$arg" ;;
    --define-var) project="$arg" ;;
  esac
  case "$arg" in
    --refill-zones) refill=1 ;;
    --all-track-errors) all=1 ;;
  esac
  last="$arg"
  source="$arg"
done
test "$units" = mm
test "$refill" = 1
test "$all" = 1
test "$project" = "KIPRJMOD=$PWD"
test "$source" != "$PWD/Board.kicad_pcb"
cmp "$source" "$PWD/expected-board.txt"
cmp "${source%.kicad_pcb}.kicad_pro" "$PWD/Board.kicad_pro"
cmp "${source%.kicad_pcb}.kicad_dru" "$PWD/Board.kicad_dru"
printf 'refilled board' > "$source"
printf 'updated rules' > "${source%.kicad_pcb}.kicad_pro"
printf 'updated custom rules' > "${source%.kicad_pcb}.kicad_dru"
printf '%s' '{"coordinate_units":"mm","violations":[],"unconnected_items":[],"schematic_parity":[]}' > "$output"
"#).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    let source: Arc<str> = Arc::from("saved board");
    let mut document = Document {
        id: "board-id".into(),
        path: Some(original.clone()),
        file: DesignFile::new("pcb", "Board.kicad_pcb".into(), json!({"objects":[]})),
        saved_data: None,
        saved_revision: None,
        disk: None,
        board_digest: Some(digest(&original).unwrap()),
        kicad_source: Some(source.clone()),
        saved_kicad: Some(source),
        undo: vec![],
        redo: vec![],
        read_only: false,
    };
    for dirty in [false, true] {
        if dirty {
            document.kicad_source = Some(Arc::from("edited board"));
            document.file.revision = 3;
        }
        fs::write(
            project.path().join("expected-board.txt"),
            document.kicad_source.as_deref().unwrap(),
        )
        .unwrap();
        let before = document.snapshot();
        let result = drc_with_program(&document, &cli).unwrap();
        assert_eq!(result["valid"], true);
        assert_eq!(result["engine"], "kicad-cli");
        assert_eq!(result["revision"], document.file.revision);
        assert_eq!(document.snapshot(), before);
        assert_eq!(document.dirty(), dirty);
        assert_eq!(fs::read_to_string(&original).unwrap(), "saved board");
        assert_eq!(
            fs::read_to_string(original.with_extension("kicad_pro")).unwrap(),
            "project rules"
        );
        assert_eq!(
            fs::read_to_string(original.with_extension("kicad_dru")).unwrap(),
            "custom rules"
        );
    }
}
