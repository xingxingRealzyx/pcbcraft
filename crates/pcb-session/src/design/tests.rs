//! Regressions for the same JSON command boundary used by desktop and agents.
mod kicad_board;
mod pour_cache;
use super::*;
use std::fs;
use std::sync::{Arc, Barrier};
use std::thread;
use tempfile::tempdir;

fn call(session: &mut DesignSession, method: &str, args: Value) -> Value {
    session.request(method, args).unwrap()
}

fn current(session: &mut DesignSession) -> Value {
    call(session, "document.get", json!({}))
}

fn add(session: &mut DesignSession, object: Value) {
    let mut params = json!({});
    params["object"] = object;
    call(session, "object.add", params);
}

#[test]
fn five_document_types_are_independent_and_round_trip() {
    let dir = tempdir().unwrap();
    let mut s = DesignSession::default();
    for (kind, ext, object) in [
        (
            "sch",
            "SchDoc",
            json!({"type":"wire","x":0,"y":0,"x2":100,"y2":0}),
        ),
        (
            "schlib",
            "SchLib",
            json!({"type":"pin","x":50,"y":80,"x2":0,"y2":80,"number":"A1"}),
        ),
        (
            "pcb",
            "PcbDoc",
            json!({"type":"track","x":-5,"y":0,"x2":100,"y2":500}),
        ),
        (
            "pcblib",
            "PcbLib",
            json!({"type":"pad","x":0,"y":12,"w":200,"h":100}),
        ),
        ("libpkg", "LibPkg", Value::Null),
    ] {
        call(&mut s, "document.new", json!({"kind":kind,"name":"Design"}));
        assert_eq!(current(&mut s)["name"], format!("Design.{ext}"));
        if !object.is_null() {
            add(&mut s, object);
        }
        let original = current(&mut s);
        assert_eq!(original["dirty"], true);
        let path = dir.path().join(format!("Design.{ext}"));
        call(&mut s, "document.save", json!({"path":path}));
        assert_eq!(current(&mut s)["dirty"], false);
        let same = call(&mut s, "document.open", json!({"path":path}));
        assert_eq!(same["active"], original["id"]);
        let mut fresh = DesignSession::default();
        call(&mut fresh, "document.open", json!({"path":path}));
        assert_eq!(current(&mut fresh)["data"], original["data"]);
        assert_eq!(current(&mut fresh)["revision"], original["revision"]);
    }
    assert_eq!(s.workspace()["documents"].as_array().unwrap().len(), 5);
    let first = s.workspace()["documents"][0]["id"].clone();
    call(&mut s, "document.activate", json!({"id":first}));
    assert_eq!(current(&mut s)["kind"], "sch");
    assert!(s.request("document.new", json!({"kind":"intlib"})).is_err());
}

#[test]
fn batch_failure_and_stale_revisions_preserve_the_saved_history() {
    let dir = tempdir().unwrap();
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"sch","name":"Main"}));
    let original = json!({"id":"A","type":"text","name":"U1","x":-5,"y":6,"custom":{"variant":1}});
    add(&mut s, original.clone());
    call(
        &mut s,
        "document.save",
        json!({"path":dir.path().join("Main")}),
    );
    assert!(dir.path().join("Main.SchDoc").is_file());
    assert!(
        s.request(
            "object.add_many",
            json!({"objects":[{"id":"B","type":"text","x":0,"y":0},original]})
        )
        .is_err()
    );
    assert!(
        s.request("object.add", json!({"object":{"type":"via","x":0,"y":0}}))
            .is_err()
    );
    assert!(
        s.request(
            "object.update_many",
            json!({"updates":[{"id":"A","changes":{"x":1}},{"id":"A","changes":{"x":1.7}}]})
        )
        .is_err()
    );
    assert_eq!(current(&mut s)["revision"], 1);
    assert_eq!(current(&mut s)["dirty"], false);
    call(
        &mut s,
        "object.update",
        json!({"id":"A","changes":{"x":2},"expected_revision":1}),
    );
    assert!(
        s.request("object.remove", json!({"id":"A","expected_revision":1}))
            .is_err()
    );
    assert!(s.request("document.close", json!({})).is_err());
    call(&mut s, "document.undo", json!({"expected_revision":2}));
    let saved = current(&mut s);
    assert_eq!(saved["dirty"], false);
    assert_eq!(saved["can_redo"], true);
    assert_eq!(saved["data"]["objects"][0], original);
    call(&mut s, "document.redo", json!({"expected_revision":3}));
    assert_eq!(current(&mut s)["dirty"], true);
    call(
        &mut s,
        "object.update",
        json!({"id":"A","changes":{"locked":true}}),
    );
    let locked = current(&mut s);
    assert!(
        s.request("object.remove_many", json!({"ids":["A"]}))
            .is_err()
    );
    assert!(
        s.request(
            "object.update",
            json!({"id":"A","changes":{"locked":false,"x":0}})
        )
        .is_err()
    );
    assert_eq!(current(&mut s), locked);
    call(
        &mut s,
        "object.update",
        json!({"id":"A","changes":{"locked":false}}),
    );
    call(&mut s, "object.remove", json!({"id":"A"}));
    call(&mut s, "document.close", json!({"discard":true}));
    assert!(s.workspace()["active"].is_null());
}

#[test]
fn concurrent_writers_keep_both_users_changes_available() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("Main.SchDoc");
    write_new_document(&file, "sch", "Main.SchDoc", &json!({"objects":[]})).unwrap();
    let start = Arc::new(Barrier::new(2));
    let handles: Vec<_> = ["left", "right"]
        .into_iter()
        .map(|id| {
            let barrier = Arc::clone(&start);
            let path = file.clone();
            thread::spawn(move || {
                let mut s = DesignSession::default();
                call(&mut s, "document.open", json!({"path":path}));
                add(&mut s, json!({"type":"text","id":id,"x":1,"y":0}));
                barrier.wait();
                let saved = s.request("document.save", json!({})).is_ok();
                let doc = current(&mut s);
                assert_eq!(doc["dirty"], !saved);
                assert_eq!(doc["data"]["objects"][0]["id"], id);
                (id, saved)
            })
        })
        .collect();
    let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let winners: Vec<_> = results.into_iter().filter(|r| r.1).collect();
    assert_eq!(winners.len(), 1);
    assert_eq!(
        read_design(&file).unwrap().data["objects"][0]["id"],
        winners[0].0
    );
}

#[test]
fn other_tabs_external_files_and_compiled_libraries_are_protected() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("Main.PcbDoc");
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(&mut s, "document.save", json!({"path":path}));
    let first = current(&mut s)["id"].clone();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    assert!(
        s.request("document.save_as", json!({"path":path,"overwrite":true}))
            .is_err()
    );
    let unrelated = dir.path().join("Unrelated.PcbDoc");
    fs::write(&unrelated, "owned by someone else").unwrap();
    assert!(
        s.request("document.save", json!({"path":unrelated}))
            .is_err()
    );
    assert_eq!(
        fs::read_to_string(&unrelated).unwrap(),
        "owned by someone else"
    );
    fs::write(&path, "external replacement").unwrap();
    assert!(
        s.request(
            "document.save",
            json!({"document_id":first,"overwrite":true})
        )
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), "external replacement");
    let lib = dir.path().join("Compiled.IntLib");
    write_new_document(
        &lib,
        "intlib",
        "Compiled.IntLib",
        &json!({"objects":[],"index":{"parts":[]}}),
    )
    .unwrap();
    call(&mut s, "document.open", json!({"path":lib}));
    assert_eq!(current(&mut s)["read_only"], true);
    assert!(
        s.request(
            "document.save",
            json!({"path":dir.path().join("Copy.IntLib")})
        )
        .is_err()
    );
    assert!(
        s.request("document.configure", json!({"changes":{"title":"changed"}}))
            .is_err()
    );
    let tab = current(&mut s)["id"].clone();
    let expected = fs::read(&lib).unwrap();
    write_design(
        &lib,
        "intlib",
        "Compiled.IntLib",
        &json!({"objects":[],"index":{"parts":["updated"]}}),
        Some(&expected),
    )
    .unwrap();
    call(&mut s, "document.open", json!({"path":lib}));
    assert_eq!(current(&mut s)["id"], tab);
    assert_eq!(
        current(&mut s)["data"]["index"]["parts"],
        json!(["updated"])
    );
    assert_eq!(current(&mut s)["dirty"], false);
}

#[test]
fn design_diagnostics_reference_real_objects_and_respect_layers() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"clearance":100,"min_track_width":30,"min_drill":40}}),
    );
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"outline","type":"outline","x":0,"y":0,"w":1000,"h":1000},
            {"id":"h","type":"track","x":-100,"y":0,"x2":100,"y2":0,"width":20,"net":"VDD","layer":"Top"},
            {"id":"v","type":"track","x":0,"y":-100,"x2":0,"y2":100,"width":30,"net":"GND","layer":"Top"},
            {"id":"opposite","type":"track","x":0,"y":-100,"x2":0,"y2":100,"width":30,"net":"CLK","layer":"Bottom"},
            {"id":"via","type":"via","x":700,"y":0,"drill":30,"diameter":24,"net":"GND"}
        ]}),
    );
    let report = call(&mut s, "document.validate", json!({}));
    assert_eq!(report["valid"], false);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    for code in [
        "MIN_TRACK_WIDTH",
        "MIN_DRILL",
        "VIA_ANNULUS",
        "OUTSIDE_OUTLINE",
        "COPPER_SHORT",
    ] {
        assert!(diagnostics.iter().any(|d| d["code"] == code), "{code}");
    }
    assert_eq!(
        diagnostics
            .iter()
            .filter(|d| d["code"] == "COPPER_SHORT")
            .count(),
        1
    );
    let err = diagnostics
        .iter()
        .find(|d| d["code"] == "COPPER_SHORT")
        .unwrap();
    assert!(err["object_id"] == "h" || err["related_id"] == "h");
    assert!(err["object_id"] == "v" || err["related_id"] == "v");
}

#[test]
fn older_envelopes_and_extension_properties_survive_saving() {
    let dir = tempdir().unwrap();
    let file = dir.path().join("Legacy.SchLib");
    let legacy = json!({"format":"pcbcraft.design","version":1,"kind":"schlib","name":"Legacy","vendor_version":"1.4",
        "data":{"vendor":{"mode":"A"},"objects":[{"id":"legacy","type":"vendor.custom","x":1,"y":-2}]}});
    fs::write(&file, legacy.to_string()).unwrap();
    let mut s = DesignSession::default();
    call(&mut s, "document.open", json!({"path":file}));
    assert_eq!(current(&mut s)["revision"], 0);
    add(&mut s, json!({"type":"body","x":0,"y":0,"w":20,"h":30}));
    call(&mut s, "document.save", json!({}));
    let saved = read_design(&file).unwrap();
    assert_eq!(saved.extra["vendor_version"], "1.4");
    assert_eq!(saved.data["vendor"]["mode"], "A");
    assert_eq!(saved.data["objects"][0], legacy["data"]["objects"][0]);
}

#[test]
fn transform_and_delete_footprint_move_and_remove_its_pads_in_one_revision() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    legacy_objects(
        &mut s,
        &json!([
            {"id":"U1","type":"footprint","x":100,"y":200},
            {"id":"P1","parent":"U1","type":"pad","number":"1","x":110,"y":200,"w":10,"h":5}
        ]),
    );
    call(
        &mut s,
        "object.update",
        json!({"id":"U1","changes":{"x":500,"y":400,"rotation":90}}),
    );
    let p = call(&mut s, "object.get", json!({"id":"P1"}))["object"].clone();
    assert_eq!(
        json!([p["x"], p["y"], p["rotation"]]),
        json!([500, 410, 90])
    );
    call(&mut s, "object.remove", json!({"id":"U1"}));
    assert_eq!(current(&mut s)["data"]["objects"], json!([]));
    call(&mut s, "document.undo", json!({}));
    call(&mut s, "document.undo", json!({}));
    assert_eq!(current(&mut s)["data"]["objects"][1]["x"], 110);
}

// Exercise conversion of legacy geometry separately from release policy.
fn legacy_export(s: &DesignSession, p: &Value) -> Value {
    board::request(&s.docs[s.index(p, false).unwrap()], "board.export", p).unwrap()
}

fn exhibition_board(s: &mut DesignSession) {
    call(s, "document.new", json!({"kind":"pcb","name":"Bench"}));
    legacy_objects(
        s,
        &json!([
            {"id":"boundary","type":"outline","x":0,"y":0,"w":24_000_000,"h":16_000_000},
            {"id":"fp","type":"footprint","name":"U1","x":3_000_000,"y":2_000_000,"w":3_900_000,"h":4_900_000,"rotation":90,"library":"PCBCraft:SOIC8"},
            {"id":"p","type":"pad","parent":"fp","net":"GND","number":"1","x":3_000_000,"y":4_700_000,"w":600_000,"h":1_800_000,"rotation":90},
            {"id":"t","type":"track","net":"GND","x":3_000_000,"y":4_700_000,"x2":0,"y2":0,"width":300_000},
            {"id":"v","type":"via","net":"GND","x":0,"y":0,"diameter":700_000,"drill":300_000}
        ]),
    );
}

#[test]
fn export_kicad_preserves_coordinates_nets_and_protects_every_existing_output() {
    let dir = tempdir().unwrap();
    let mut s = DesignSession::default();
    exhibition_board(&mut s);
    let dest = dir.path().join("Bench.kicad_pcb");
    assert!(
        s.request("board.export", json!({"format":"kicad","path":dest}))
            .is_err()
    );
    assert!(!dest.exists());
    legacy_export(&s, &json!({"format":"kicad","path":dest}));
    let native = pcb_io::read_kicad_pcb(&dest).unwrap().doc;
    assert_eq!(native.footprints.len(), 1);
    let fp = &native.footprints[0];
    assert_eq!(fp.reference, "U1");
    assert_eq!(fp.at, pcb_ir::Point::new(3_000_000, -2_000_000));
    assert_eq!(
        pcb_render::build::place_pad(pcb_ir::Point::default(), &fp.pads[0], fp),
        pcb_ir::Point::new(3_000_000, -4_700_000)
    );
    assert_eq!(native.net_name(fp.pads[0].net.unwrap()), Some("GND"));
    assert_eq!(native.vias[0].drill.raw(), 300_000);
    assert_eq!(native.tracks[0].width.raw(), 300_000);
    for format in ["kicad", "gerber", "drill", "position", "svg", "step"] {
        assert!(
            s.request("board.export", json!({"format":format,"path":dest}))
                .is_err()
        );
    }
    add(
        &mut s,
        json!({"type":"pad","shape":"unsupported_custom","x":0,"y":0}),
    );
    let rejected = dir.path().join("Reject.kicad_pcb");
    assert!(
        s.request("board.export", json!({"format":"kicad","path":rejected}))
            .is_err()
    );
    assert!(!rejected.exists());
}

#[test]
fn installed_kicad_produces_manufacturing_files_and_drc_reports() {
    let available = std::process::Command::new(super::board::program())
        .arg("version")
        .output()
        .is_ok_and(|r| r.status.success());
    if !available {
        return;
    }
    let dir = tempdir().unwrap();
    let mut s = DesignSession::default();
    exhibition_board(&mut s);
    add(
        &mut s,
        json!({"type":"keepout","x":0,"y":0,"w":400_000,"h":400_000,"layer":"Top Layer"}),
    );
    let doc = dir.path().join("Bench.kicad_pcb");
    legacy_export(&s, &json!({"format":"kicad","path":doc}));
    let native_drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(native_drc["engine"], "pcbcraft");
    assert!(
        native_drc["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "KEEPOUT")
    );
    call(&mut s, "document.open", json!({"path":doc}));
    let kicad_drc = call(&mut s, "board.drc", json!({}));
    assert_eq!(kicad_drc["engine"], "kicad-cli");
    assert!(
        kicad_drc["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(
                |d| d["code"].as_str().is_some_and(|s| s == "items_not_allowed"
                    || s.contains("disallow")
                    || s.contains("keepout"))
            ),
        "{kicad_drc}"
    );
    for (fmt, filename, signature) in [
        ("gerber", "gerbers", ""),
        ("drill", "nc", ""),
        ("position", "Bench.csv", "Ref"),
        ("svg", "Bench.svg", "<svg"),
        ("step", "Bench.step", "ISO-10303-21"),
    ] {
        let path = dir.path().join(filename);
        let info = call(&mut s, "board.export", json!({"format":fmt,"path":path}));
        let files = info["files"].as_array().unwrap();
        assert!(!files.is_empty());
        let first = Path::new(files[0].as_str().unwrap());
        assert!(first.metadata().unwrap().len() > 0);
        if !signature.is_empty() {
            assert!(
                fs::read_to_string(first).unwrap().contains(signature),
                "{fmt}"
            );
        }
        assert!(
            s.request("board.export", json!({"format":fmt,"path":path}))
                .is_err()
        );
    }
    fs::write(&doc, "external update").unwrap();
    assert!(s.request("board.drc", json!({})).is_err());
}

#[test]
fn package_save_as_preserves_sources_during_undo_and_redo() {
    let dir = tempdir().unwrap();
    let old = dir.path().join("original");
    let new = dir.path().join("new");
    fs::create_dir(&old).unwrap();
    fs::create_dir(&new).unwrap();
    let part = old.join("Timers.SchLib");
    write_new_document(&part, "schlib", "Timers.SchLib", &json!({"objects":[]})).unwrap();
    let original = old.join("Timers.LibPkg");
    write_new_document(
        &original,
        "libpkg",
        "Timers.LibPkg",
        &json!({"objects":[],"sources":[{"kind":"schlib","path":"Timers.SchLib"}]}),
    )
    .unwrap();
    let mut s = DesignSession::default();
    call(&mut s, "document.open", json!({"path":original}));
    call(
        &mut s,
        "document.configure",
        json!({"changes":{"description":"revised"}}),
    );
    call(
        &mut s,
        "document.save_as",
        json!({"path":new.join("Timers.LibPkg")}),
    );
    call(&mut s, "document.undo", json!({}));
    assert_eq!(
        current(&mut s)["data"]["sources"][0]["path"],
        json!(part.canonicalize().unwrap())
    );
    assert!(current(&mut s)["data"].get("description").is_none());
    call(&mut s, "document.redo", json!({}));
    assert_eq!(current(&mut s)["dirty"], false);
}

#[test]
fn exact_clearance_treats_distant_coordinates_and_boundary_equality_consistently() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    let x = 8_000_000_000_000_000_000_i64;
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"a","type":"pad","number":"1","net":"GND","shape":"rect","x":x,"y":x,"w":10,"h":20,"rotation":90},
            {"id":"b","type":"via","net":"SIG","x":x+15,"y":x,"diameter":4,"drill":2}
        ]}),
    );
    call(&mut s, "document.rules", json!({"rules":{"clearance":3}}));
    assert_eq!(call(&mut s, "board.drc", json!({}))["valid"], true);
    call(&mut s, "document.rules", json!({"rules":{"clearance":4}}));
    assert_eq!(
        call(&mut s, "board.drc", json!({}))["diagnostics"][0]["code"],
        "COPPER_CLEARANCE"
    );
    call(
        &mut s,
        "object.update",
        json!({"id":"b","changes":{"x":x+12}}),
    );
    assert_eq!(
        call(&mut s, "board.drc", json!({}))["diagnostics"][0]["code"],
        "COPPER_SHORT"
    );
}

#[test]
fn native_step_reports_envelopes_and_explicit_kicad_includes_bound_component_body() {
    let dir = tempdir().unwrap();
    let mut s = DesignSession::default();
    exhibition_board(&mut s);
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/ui-ux/NE555-器件模型");
    let manifest: Value =
        serde_json::from_slice(&fs::read(input.join("component.json")).unwrap()).unwrap();
    let mut data = current(&mut s)["data"].clone();
    let body_path = manifest["facets"]["body"]["source"]["path"]
        .as_str()
        .unwrap();
    let step = fs::read_to_string(input.join(body_path)).unwrap();
    data["models"]["timer"] = json!({"manifest":manifest,"resources":{body_path:step}});
    data["objects"][1]["model_key"] = json!("timer");
    let source = dir.path().join("Bound.PcbDoc");
    write_new_document(&source, "pcb", "Bound.PcbDoc", &data).unwrap();
    call(&mut s, "document.open", json!({"path":source}));
    let preview = dir.path().join("Preview.step");
    let native = legacy_export(&s, &json!({"format":"step","path":preview}));
    assert_eq!(native["engine"], "pcbcraft");
    assert!(
        native["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "PACKAGE_ENVELOPE" && d["object_id"] == "fp")
    );
    assert!(fs::read_to_string(preview).unwrap().contains("ENVELOPE U1"));

    if !std::process::Command::new(super::board::program())
        .arg("version")
        .output()
        .is_ok_and(|r| r.status.success())
    {
        return;
    }
    let output = dir.path().join("Bound.step");
    let result = legacy_export(
        &s,
        &json!({"format":"step","engine":"kicad-cli","path":output}),
    );
    assert_eq!(result["engine"], "kicad-cli");
    assert_eq!(result["diagnostics"], json!([]));
    // The demonstrator contains a molded body and eight individual terminals.
    let assembled = fs::read_to_string(&output).unwrap();
    let solids = assembled.matches("MANIFOLD_SOLID_BREP").count();
    assert!(
        solids >= 10,
        "{solids} solids in assembly; {}",
        result["log"]
    );
}

#[test]
fn route_previews_then_commits_a_connected_legal_path_and_adopts_an_empty_pad_once() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
          {"type":"pad","id":"from","net":"CLK","number":"1","x":0,"y":0,"w":100,"h":100},
          {"type":"pad","id":"to","number":"2","x":4000,"y":3000,"w":100,"h":100},
          {"type":"via","id":"block","net":"GND","x":2000,"y":0,"diameter":300,"drill":100}
        ]}),
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":100,"clearance":80}}),
    );
    let before = current(&mut s);
    let mut args = json!({"start":"from","end":{"x":4000,"y":3000},"style":"orthogonal","width":120,
        "expected_revision":before["revision"],"preview":true});
    let preview = call(&mut s, "board.route", args.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["committed"], false);
    assert_eq!(current(&mut s), before);
    assert_eq!(preview["net"], "CLK");
    assert_eq!(preview["points"][1], json!({"x":0,"y":3000}));
    args["preview"] = false.into();
    let done = call(&mut s, "board.route", args.clone());
    assert_eq!(done["committed"], true);
    assert_eq!(done["segments"], preview["segments"]);
    assert_eq!(done["segments"].as_array().unwrap().len(), 2);
    assert_eq!(
        call(&mut s, "object.get", json!({"id":"to"}))["object"]["net"],
        "CLK"
    );
    assert!(s.request("board.route", args).is_err());
    call(&mut s, "document.undo", json!({}));
    assert_eq!(current(&mut s)["data"], before["data"]);
}
#[test]
fn conflicting_routes_return_object_ids_and_leave_the_document_unchanged() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
          {"id":"P1","type":"pad","net":"A","x":1000,"y":0,"w":100,"h":100},
          {"id":"P2","type":"via","net":"B","x":3000,"y":0,"diameter":80,"drill":40},
          {"id":"wall","type":"track","x":2000,"y":-1000,"x2":2000,"y2":1000,"width":100,"net":"B"}
        ]}),
    );
    call(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":75,"clearance":50}}),
    );
    let before = current(&mut s);
    let attempt = |s: &mut DesignSession, params: Value| {
        let r = call(s, "board.route", params);
        assert_eq!(r["routed"], false);
        assert_eq!(r["committed"], false);
        assert_eq!(current(s), before);
        r["diagnostics"][0].clone()
    };
    assert_eq!(
        attempt(&mut s, json!({"start":"P1","end":"P2"}))["code"],
        "NET_MISMATCH"
    );
    assert_eq!(
        attempt(
            &mut s,
            json!({"start":"P1","end":{"x":2500,"y":0},"width":100})
        )["related_id"],
        "wall"
    );
    assert_eq!(
        attempt(
            &mut s,
            json!({"start":"P1","end":{"x":2500,"y":0},"width":50})
        )["code"],
        "ROUTE_RULE"
    );
    assert_eq!(
        attempt(
            &mut s,
            json!({"start":"P1","end":{"x":1500,"y":0},"layer":"Bottom Layer"})
        )["code"],
        "LAYER_MISMATCH"
    );
    let too_close = attempt(
        &mut s,
        json!({"start":{"x":1800,"y":500},"end":{"x":1860,"y":500},"net":"A","width":100}),
    );
    assert_eq!(too_close["code"], "COPPER_CLEARANCE");
    assert_eq!(too_close["object_id"], "wall");
    let other = call(
        &mut s,
        "board.route",
        json!({"start":{"x":1500,"y":500},"end":{"x":2500,"y":500},"layer":"Bottom Layer","net":"A","width":100}),
    );
    assert_eq!(other["committed"], true);
}

#[test]
fn assigning_a_floating_terminal_cannot_create_a_short_away_from_the_route() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    // Synthetic nanometre geometry tests topology, not manufacturing rules.
    call(&mut s, "document.rules", json!({"rules":{}}));
    call(
        &mut s,
        "object.add_many",
        json!({"objects":[
          {"type":"pad","id":"end","net":"VDD","number":"1","x":0,"y":2000,"w":100,"h":100},
          {"type":"track","id":"floating","x":0,"y":0,"x2":3000,"y2":0,"width":100},
          {"type":"via","id":"ground","x":2000,"y":0,"net":"GND","diameter":120,"drill":60}
        ]}),
    );
    let before = current(&mut s);
    let plan = call(
        &mut s,
        "board.route",
        json!({"width":100,"start":"end","end":"floating"}),
    );
    assert_eq!(plan["routed"], false);
    assert_eq!(plan["diagnostics"][0]["code"], "COPPER_SHORT");
    assert_eq!(plan["diagnostics"][0]["related_id"], "ground");
    assert_eq!(current(&mut s), before);
}

#[test]
fn routing_infers_the_layer_at_coordinate_terminals() {
    let mut s = DesignSession::default();
    call(&mut s, "document.new", json!({"kind":"pcb"}));
    // Synthetic nanometre geometry tests topology, not manufacturing rules.
    call(&mut s, "document.rules", json!({"rules":{}}));
    add(
        &mut s,
        json!({"type":"pad","id":"back","x":500,"y":-100,"number":"1","w":100,"h":100,"layer":"Bottom Layer","net":"CLK"}),
    );
    let mut args =
        json!({"start":{"x":500,"y":-100},"end":{"x":4500,"y":1000},"width":120,"preview":true});
    let path = call(&mut s, "board.route", args.clone());
    assert_eq!(path["layer"], "Bottom Layer");
    assert_eq!(path["net"], "CLK");
    assert_eq!(path["routed"], true);
    args["layer"] = json!("Top Layer");
    let wrong = call(&mut s, "board.route", args);
    assert_eq!(wrong["diagnostics"][0]["code"], "LAYER_MISMATCH");
    assert_eq!(wrong["diagnostics"][0]["object_id"], "back");
}

#[test]
fn cross_document_clipboard_keeps_models_and_footprint_children_in_one_edit() {
    let dir = tempdir().unwrap();
    for (kind, ext, ty) in [
        ("pcb", "PcbDoc", "footprint"),
        ("sch", "SchDoc", "component"),
    ] {
        let src = dir.path().join(format!("Source.{ext}"));
        let dst = dir.path().join(format!("Target.{ext}"));
        let (_home, mut s) = parts::fixture();
        call(&mut s, "document.new", json!({"kind":"sch"}));
        call(
            &mut s,
            "parts.place",
            json!({"part_id":"C_0603","reference":"U1","x":40,"y":10}),
        );
        if kind == "pcb" {
            call(&mut s, "sheet.to_pcb", json!({}));
        }
        let mut source = current(&mut s)["data"].clone();
        let original = source["objects"][0]["id"].clone();
        let key = source["objects"][0]["model_key"]
            .as_str()
            .unwrap()
            .to_owned();
        let bundle = source["models"][&key].clone();
        let ids = if kind == "pcb" {
            source["objects"][1]["net"] = json!("VDD");
            source["objects"][2]["net"] = json!("CLK");
            json!([source["objects"][1]["id"], original])
        } else {
            json!([original])
        };
        s.docs.clear();
        s.active = None;
        let previous = json!({"objects":[{"id":"existing","type":ty,"name":"U1","x":0,"y":0,"model_key":"timer"}],"models":{"timer":{"other":true}}});
        write_new_document(&src, kind, "Source", &source).unwrap();
        write_new_document(&dst, kind, "Target", &previous).unwrap();
        call(&mut s, "document.open", json!({"path":src}));
        let receipt = call(
            &mut s,
            "document.clipboard_copy",
            json!({"ids":ids,"expected_revision":0}),
        );
        let number = if kind == "pcb" { 3 } else { 1 };
        assert_eq!(receipt["count"], number);
        assert_eq!(current(&mut s)["dirty"], false);
        call(&mut s, "document.close", json!({}));
        call(&mut s, "document.new", json!({"kind":"schlib"}));
        let wrong = current(&mut s);
        assert!(
            s.request(
                "document.clipboard_paste",
                json!({"clipboard_id":receipt["clipboard_id"]})
            )
            .is_err()
        );
        assert_eq!(current(&mut s), wrong);
        call(&mut s, "document.open", json!({"path":dst}));
        assert!(
            s.request("document.clipboard_paste", json!({"dx":i64::MAX,"dy":0}))
                .is_err()
        );
        assert!(
            s.request("document.clipboard_paste", json!({"clipboard_id":"stale"}))
                .is_err()
        );
        assert_eq!(current(&mut s)["data"], previous);
        let result = call(
            &mut s,
            "document.clipboard_paste",
            json!({"clipboard_id":receipt["clipboard_id"],"dx":100,"dy":-25,"expected_revision":0}),
        );
        assert_eq!(result["count"], number);
        assert_eq!(result["revision"], 1);
        assert_eq!(result["root_ids"].as_array().unwrap().len(), 1);
        let target = current(&mut s);
        let objects = target["data"]["objects"].as_array().unwrap();
        let new = &objects[1];
        assert_eq!(new["name"], "U2");
        assert_ne!(new["id"], original);
        assert_eq!(new["id"], result["root_ids"][0]);
        assert!(new.get("source_instance").is_none());
        assert_eq!(new["x"], source["objects"][0]["x"].as_i64().unwrap() + 100);
        assert_eq!(new["y"], source["objects"][0]["y"].as_i64().unwrap() - 25);
        assert_eq!(new["pins"], source["objects"][0]["pins"]);
        assert_eq!(
            target["data"]["models"]["timer"],
            previous["models"]["timer"]
        );
        let key = new["model_key"].as_str().unwrap();
        assert_ne!(key, "timer");
        assert_eq!(target["data"]["models"][key], bundle);
        if kind == "pcb" {
            check_pasted_pads(&source, objects, new);
        }
        call(&mut s, "document.undo", json!({}));
        assert_eq!(current(&mut s)["data"], previous);
        call(&mut s, "document.redo", json!({}));
        assert_eq!(current(&mut s)["data"], target["data"]);
    }
}

fn check_pasted_pads(source: &Value, objects: &[Value], parent: &Value) {
    for (old, pad) in source["objects"]
        .as_array()
        .unwrap()
        .iter()
        .skip(1)
        .zip(&objects[2..])
    {
        assert_eq!(pad["parent"], parent["id"]);
        assert_ne!(pad["id"], old["id"]);
        assert_eq!(
            pad["name"],
            format!("U2-{}", old["number"].as_str().unwrap())
        );
        assert_eq!(pad["x"].as_i64().unwrap(), old["x"].as_i64().unwrap() + 100);
        assert_eq!(pad["y"].as_i64().unwrap(), old["y"].as_i64().unwrap() - 25);
        assert_eq!(pad["net"], old["net"]);
    }
}
