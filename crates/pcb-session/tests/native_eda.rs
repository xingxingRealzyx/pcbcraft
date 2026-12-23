#![cfg(not(target_arch = "wasm32"))]

#[path = "support/parts.rs"]
mod parts;
use pcb_session::design::DesignSession;
use serde_json::{Value, json};
use std::fs;

fn run(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|err| panic!("{method}: {err}"))
}
fn board() -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,"clearance":150_000,"board_edge_clearance":200_000,"hole_clearance":150_000}}),
    );
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":15_000_000,"radius":1_000_000}),
    );
    s
}
fn state(s: &mut DesignSession) -> Value {
    run(s, "document.get", json!({}))
}
fn pad(key: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"id":key,"type":"pad","w":600_000,"h":600_000,"x":x,"y":y,"layer":"Top Layer","net":net,"shape":"rect"})
}

#[test]
fn native_pair_and_tuning_are_atomic_and_measurable() {
    let mut s = board();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("p","P",-5_000_000,1_000_000),pad("p2","P",5_000_000,1_000_000),pad("n","N",-5_000_000,-1_000_000),pad("n2","N",5_000_000,-1_000_000)]}),
    );
    let old = state(&mut s);
    let mut options =
        json!({"ids":["p","p2","n","n2"],"width":200_000,"gap":200_000,"preview":true});
    let pair = run(&mut s, "board.route_pair", options.clone());
    assert_eq!(pair["skew_nm"], 0);
    assert_eq!(pair["segments"].as_array().unwrap().len(), 10);
    assert_eq!(old, state(&mut s));
    options["preview"] = json!(false);
    let paired = run(&mut s, "board.route_pair", options);
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
    let id = &paired["segments"][2]["id"];
    let tune = run(
        &mut s,
        "board.tune",
        json!({"id":id,"length":9_500_000,"pitch":750_000,"amplitude":2_000_000}),
    );
    assert_eq!(tune["length_nm"], 9_500_000);
    assert_eq!(tune["turns"], 1);
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
    let totals = run(&mut s, "board.analysis", json!({}));
    assert!(totals["single_ohm"].as_f64().unwrap() > 0.);
    assert!(totals["nets"][1]["length_nm"].as_f64() > totals["nets"][0]["length_nm"].as_f64());
    run(&mut s, "document.undo", json!({}));
    run(&mut s, "document.undo", json!({}));
    assert_eq!(state(&mut s)["data"], old["data"]);
}
#[test]
fn via_push_follows_both_layers_and_never_unlocks_a_fixed_endpoint() {
    let mut s = board();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"id":"a","type":"track","net":"CLK","x":-4_000_000,"x2":4_000_000,"y":0,"y2":0,"width":200_000,"layer":"Top Layer"},
            {"id":"v","type":"via","net":"GND","x":0,"y":1_000_000,"drill":300_000,"diameter":600_000,"layer":"Top Layer","layers":["Top Layer","Bottom Layer"]},
            {"id":"b","type":"track","net":"GND","x":0,"y":1_000_000,"x2":0,"y2":4_000_000,"width":200_000,"layer":"Bottom Layer"}
        ]}),
    );
    let old = state(&mut s);
    let mut drag = json!({"ids":["a"],"dx":0,"dy":1_000_000,"preview":true,"shove_vias":true});
    let preview = run(&mut s, "board.drag_tracks", drag.clone());
    assert_eq!(preview["routed"], true, "{preview}");
    assert_eq!(preview["moved_objects"].as_array().unwrap().len(), 2);
    assert_eq!(state(&mut s), old);
    drag["preview"] = json!(false);
    let changed = run(&mut s, "board.drag_tracks", drag.clone());
    assert_eq!(changed["committed"], true);
    assert_eq!(changed["moved_objects"], preview["moved_objects"]);
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(state(&mut s)["data"], old["data"]);
    run(
        &mut s,
        "object.update",
        json!({"id":"v","changes":{"locked":true}}),
    );
    let locked = state(&mut s);
    assert_eq!(run(&mut s, "board.drag_tracks", drag)["routed"], false);
    assert!(
        s.request("board.move_via", json!({"id":"v","dx":100}))
            .is_err()
    );
    assert_eq!(state(&mut s), locked);
}
#[test]
fn checked_two_layer_route_and_manufacturing_gate() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = board();
    let mut bottom = pad("b", "DATA", 6_000_000, 0);
    bottom["layer"] = json!("Bottom Layer");
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("a","DATA",-6_000_000,0),bottom,pad("obstacle","GND",0,0)]}),
    );
    let out = dir.path().join("fab");
    let output = json!({"strict":true,"format":"gerber","path":out});
    assert!(s.request("board.export", output.clone()).is_err());
    assert!(!out.exists());
    let result = run(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid","nets":["DATA"],"width":150_000,"grid_nm":50_000}),
    );
    assert_eq!(result["connected"], 1, "{result}");
    assert!(
        result["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["type"] == "via")
    );
    let report = run(&mut s, "board.drc", json!({}));
    assert_eq!(report["unconnected_count"], 0, "{report}");
    assert_eq!(report["valid"], true, "{report}");
    let generated = run(&mut s, "board.export", output.clone());
    assert_eq!(generated["engine"], "pcbcraft");
    assert!(fs::read_dir(&out).unwrap().count() >= 5);
    assert!(s.request("board.export", output).is_err());
}
#[test]
fn polygon_stitch_and_safety_margins() {
    let mut s = board();
    let old = state(&mut s);
    assert!(
        s.request(
            "board.outline",
            json!({"points":[[0,0],[500,500],[0,600],[500,0]]})
        )
        .is_err()
    );
    assert!(
        s.request("document.rules", json!({"rules":{"stackup":{"er":0}}}))
            .is_err()
    );
    assert_eq!(state(&mut s), old);
    run(&mut s, "object.add", json!({"object":pad("A","A",0,0)}));
    let holes = run(
        &mut s,
        "board.stitch",
        json!({"net":"GND","w":4_000_000,"h":4_000_000,"pitch":2_000_000}),
    );
    assert_eq!(holes["skipped"], 1);
    assert_eq!(holes["placed"], 8);
    for layer in ["Top Layer", "Bottom Layer"] {
        let fill = run(
            &mut s,
            "board.pour",
            json!({"net":"GND","remove_islands":true,"layer":layer}),
        );
        assert!(fill["area_mm2"].as_f64().unwrap() > 200.);
    }
    let report = run(&mut s, "board.drc", json!({}));
    assert_eq!(report["valid"], true, "{report}");
    let moved = run(
        &mut s,
        "board.move_via",
        json!({"id":holes["vias"][0]["id"],"dx":100_000}),
    );
    assert_eq!(moved["committed"], true);
    assert_eq!(run(&mut s, "board.drc", json!({}))["valid"], true);
}
#[test]
fn native_rules_reject_unassigned_pad_shorts_and_duplicate_net_classes() {
    let mut s = board();
    let rules = json!({"clearance":100_000,"net_classes":[{"name":"USB","nets":["D+"],"clearance":300_000,"min_track_width":250_000}]});
    run(&mut s, "document.rules", json!({"rules":rules}));
    assert!(
        s.request(
            "document.rules",
            json!({"rules":{"net_classes":[{"name":"a","nets":["D+"]},{"name":"b","nets":["D+"]}]}})
        )
        .is_err()
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("assigned","D+",0,0),pad("open","",820_000,0),
        {"type":"track","id":"p","x":0,"y":0,"x2":-1_000_000,"y2":0,"width":180_000,"net":"D+","layer":"Top Layer"}]}),
    );
    let report = run(&mut s, "board.drc", json!({}));
    for code in ["NET_CLASS_WIDTH", "COPPER_CLEARANCE"] {
        assert!(
            report["diagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["code"] == code),
            "{report}"
        );
    }
}
#[test]
fn schematic_export_and_erc_use_native_engines() {
    let home = parts::library("STM32F405RGT6");
    let mut s = DesignSession::with_library_home(home.path().to_owned());
    run(&mut s, "document.new", json!({"kind":"sch"}));
    run(
        &mut s,
        "parts.place",
        json!({"part_id":"STM32F405RGT6","reference":"U1"}),
    );
    let report = run(&mut s, "sheet.erc", json!({}));
    assert_eq!(report["pin_count"], 64);
    assert!(!report["diagnostics"].as_array().unwrap().is_empty());
    let dir = tempfile::tempdir().unwrap();
    for (format, magic) in [("pdf", "%PDF"), ("svg", "<svg")] {
        let path = dir.path().join(format!("schematic.{format}"));
        run(&mut s, "sheet.export", json!({"format":format,"path":path}));
        let bytes = fs::read(&path).unwrap();
        assert!(bytes.windows(magic.len()).any(|v| v == magic.as_bytes()));
    }
}

#[test]
fn tune_must_not_break_a_crossing_without_a_vertex() {
    let mut s = board();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[
            {"type":"track","id":"h","net":"CLK","x":-5_000_000,"y":0,"x2":5_000_000,"y2":0,"width":150_000,"layer":"Top Layer"},
            {"type":"track","id":"v","net":"CLK","x":0,"y":-800_000,"x2":0,"y2":500_000,"width":150_000,"layer":"Top Layer"}
        ]}),
    );
    let old = state(&mut s);
    assert!(
        s.request(
            "board.tune",
            json!({"id":"h","length":12_000_000,"pitch":2_000_000})
        )
        .is_err()
    );
    assert_eq!(state(&mut s), old);
}
#[test]
fn stitch_respects_drill_separation_and_board_margin() {
    let mut s = board();
    run(
        &mut s,
        "document.rules",
        json!({"rules":{"hole_clearance":700_000,"board_edge_clearance":300_000,"clearance":150_000}}),
    );
    let old = state(&mut s);
    assert!(
        s.request(
            "board.stitch",
            json!({"net":"GND","x":8_700_000,"w":1_700_000,"h":500_000,"pitch":850_000})
        )
        .is_err()
    );
    assert_eq!(state(&mut s), old);
    let out = run(
        &mut s,
        "board.stitch",
        json!({"net":"GND","x":8_700_000,"w":2_200_000,"h":500_000,"pitch":1_100_000}),
    );
    assert_eq!(out["placed"], 2);
    assert_eq!(out["skipped"], 1);
}
#[test]
fn automatic_routing_cannot_adopt_nc_or_invent_outer_layer_connections() {
    let mut s = board();
    let mut bottom = pad("b", "A", 4_000_000, 0);
    bottom["layer"] = json!("Bottom Layer");
    let mut nc = pad("nc", "", 0, 0);
    nc["intentional_nc"] = json!(true);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("a","A",-4_000_000,0),bottom,nc]}),
    );
    let old = state(&mut s);
    let r = run(&mut s, "board.autoroute", json!({"algorithm":"walkaround"}));
    assert_eq!(r["connected"], 0);
    assert_eq!(state(&mut s), old);
    run(
        &mut s,
        "document.configure",
        json!({"changes":{"layers":["F.Cu","In1.Cu","In2.Cu","B.Cu"]}}),
    );
    let r = run(&mut s, "board.autoroute", json!({"algorithm":"grid"}));
    assert_eq!(r["connected"], 1, "{r}");
    let via = r["segments"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["type"] == "via")
        .unwrap();
    assert_eq!(via["layers"], json!(["F.Cu", "In1.Cu", "In2.Cu", "B.Cu"]));
    assert_ne!((via["x"].as_i64(), via["y"].as_i64()), (Some(0), Some(0)));
}

#[test]
fn slow_inspection_is_read_only_and_revision_specific() {
    let mut s = board();
    let before = state(&mut s);
    let request = json!({"expected_revision":before["revision"]});
    let work = s.prepare_inspection("board.drc", request.clone()).unwrap();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("a","U",0,0),pad("b","U",2_000_000,0)]}),
    );
    let result = work.run().unwrap();
    assert_eq!(result["revision"], before["revision"]);
    assert_eq!(result["unconnected_count"], 0);
    assert!(s.prepare_inspection("board.connectivity", request).is_err());
    assert!(s.prepare_inspection("board.export", json!({})).is_err());
    assert_eq!(run(&mut s, "board.drc", json!({}))["unconnected_count"], 1);
}

#[test]
fn paired_routing_runs_on_an_isolated_revision_and_rejects_stale_edits() {
    let mut s = board();
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("p","P",-5_000_000,1_000_000),pad("p2","P",5_000_000,1_000_000),pad("n","N",-5_000_000,-1_000_000),pad("n2","N",5_000_000,-1_000_000)]}),
    );
    let old = state(&mut s);
    let mut p = json!({"ids":["p","p2","n","n2"],"width":200_000,"gap":200_000,"preview":true,
        "expected_revision":old["revision"]});
    let view = s.prepare_inspection("board.route_pair", p.clone()).unwrap();
    assert_eq!(view.run().unwrap()["committed"], false);
    p["preview"] = json!(false);
    let prepare = |s: &DesignSession| {
        s.prepare_optimization("board.route_pair", p.clone())
            .unwrap()
            .run()
            .unwrap()
    };
    let first = prepare(&s);
    let stale = prepare(&s);
    assert_eq!(state(&mut s), old);
    assert_eq!(s.apply_board_edit(first).unwrap()["committed"], true);
    let committed = state(&mut s);
    assert!(s.apply_board_edit(stale).is_err());
    assert_eq!(state(&mut s), committed);
    run(&mut s, "document.undo", json!({}));
    assert_eq!(state(&mut s)["data"], old["data"]);
}
