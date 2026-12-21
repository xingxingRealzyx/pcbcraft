//! Native source, edit previews, display geometry and manufacturing output must
//! describe the same revision even before the user saves.
use super::{DesignSession, call, current, fs, json, tempdir};
use serde_json::Value;

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator pcbnew)
 (general (thickness 1.6)) (paper "A4")
 (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user) (44 "Edge.Cuts" user))
 (setup (pad_to_mask_clearance 0))
 (net 0 "") (net 1 "DATA")
 (footprint "Local:Package" (layer "F.Cu") (uuid 67480000-0000-4000-9000-000000000001) (at 10 12)
  (property "Reference" "U1" (at 0 -2) (layer "F.SilkS") (effects (font (size 1 1) (thickness 0.15))))
  (pad "1" smd rect (at 0.5 0) (size 1.6 0.5) (layers "F.Cu") (net 1 "DATA") (uuid 67480000-0000-4000-9000-000000000002))
  (model "${KIPRJMOD}/Case.step" (offset (xyz 0 0 0)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))
 (arc (start 11 12) (mid 12 11) (end 13 12) (width 0.2) (layer "F.Cu") (net 1) (uuid 67480000-0000-4000-9000-000000000003))
 (gr_rect (start 1 2) (end 18 19) (stroke (width 0.05) (type solid)) (fill none) (layer "Edge.Cuts") (uuid 67480000-0000-4000-9000-000000000004))
)"#;

fn object<'a>(d: &'a Value, kind: &str) -> &'a Value {
    d["data"]["objects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["type"] == kind)
        .unwrap()
}

#[test]
fn footprint_and_arc_edits_survive_native_save_as_and_reopen() {
    let tmp = tempdir().unwrap();
    let original = tmp.path().join("Original.kicad_pcb");
    let copy = tmp.path().join("Edited.kicad_pcb");
    fs::write(&original, BOARD).unwrap();
    let mut session = DesignSession::default();
    call(&mut session, "document.open", json!({"path":original}));
    let start = current(&mut session);
    assert_eq!(start["read_only"], false);
    assert!(
        session
            .request(
                "document.configure",
                json!({"changes":{"title":"ignored?"}})
            )
            .is_err()
    );
    assert_eq!(current(&mut session)["revision"], start["revision"]);
    let part = object(&start, "footprint");
    let arc = object(&start, "track");
    let changes = json!({"updates":[
        {"id":part["id"],"changes":{"x":11_000_000,"y":-9_000_000,"rotation":90}},
        {"id":arc["id"],"changes":{"x":12_000_000,"x2":14_000_000,"width":350_000}}
    ]});
    let preview = call(
        &mut session,
        "edit.preview",
        json!({"method":"object.update_many","params":changes}),
    );
    assert_eq!(preview["changed"], true);
    assert_eq!(current(&mut session), start);
    call(&mut session, "object.update_many", changes);
    let edited = current(&mut session);
    assert_eq!(edited["dirty"], true);
    let pad = object(&edited, "pad");
    assert_eq!(
        (&pad["x"], &pad["y"]),
        (&json!(11_000_000), &json!(-8_500_000))
    );
    let track = object(&edited, "track");
    assert_eq!(track["mid_x"], 13_000_000);
    assert_eq!(track["mid_y"], -11_000_000);
    assert_eq!(track["width"], 350_000);
    assert_ne!(edited["data"]["drawing"], start["data"]["drawing"]);
    let exported = tmp.path().join("snapshot.kicad_pcb");
    call(
        &mut session,
        "board.export",
        json!({"format":"kicad","path":exported}),
    );
    call(&mut session, "document.undo", json!({}));
    assert_eq!(current(&mut session)["data"], start["data"]);
    call(&mut session, "document.redo", json!({}));
    assert_eq!(current(&mut session)["data"], edited["data"]);
    call(&mut session, "document.save_as", json!({"path":copy}));
    let saved = fs::read_to_string(&copy).unwrap();
    assert_eq!(fs::read_to_string(original).unwrap(), BOARD);
    assert!(saved.contains(r#"(model "${KIPRJMOD}/Case.step""#));
    assert_eq!(saved, fs::read_to_string(exported).unwrap());
    let mut reopened = DesignSession::default();
    call(&mut reopened, "document.open", json!({"path":copy}));
    let read = current(&mut reopened);
    assert_eq!(read["dirty"], false);
    for field in ["objects", "drawing", "board_bounds_nm", "layers"] {
        assert_eq!(read["data"][field], edited["data"][field], "{field}");
    }
}
