#![cfg(not(target_arch = "wasm32"))]

use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn request(s: &mut DesignSession, method: &str, args: Value) -> Value {
    s.request(method, args)
        .unwrap_or_else(|error| panic!("{method}: {error}"))
}

fn setup(width: i64, height: i64) -> DesignSession {
    let mut s = DesignSession::default();
    request(&mut s, "document.new", json!({"kind":"pcb"}));
    request(
        &mut s,
        "document.rules",
        json!({"rules":{"min_track_width":150_000,"clearance":150_000,"board_edge_clearance":200_000,"hole_clearance":150_000,"max_vias":0}}),
    );
    request(&mut s, "board.outline", json!({"w":width,"h":height}));
    s
}

fn pad(id: &str, net: &str, x: i64, y: i64) -> Value {
    json!({"id":id,"type":"pad","w":600_000,"h":600_000,"x":x,"y":y,"layer":"Top Layer","net":net,"shape":"rect"})
}

#[test]
fn routes_short_airwires_in_separate_regions_of_a_large_board() {
    let mut s = setup(300_000_000, 300_000_000);
    request(
        &mut s,
        "object.add_many",
        json!({"objects":[
            pad("a1", "A", -100_000_000, 0), pad("a2", "A", -96_000_000, 0),
            pad("b1", "B", 96_000_000, 0), pad("b2", "B", 100_000_000, 0)
        ]}),
    );
    let out = request(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid", "preview":true}),
    );
    assert_eq!(out["connected"], 2, "{out}");
    assert_eq!(out["failed"], json!([]));
}

#[test]
fn routes_around_multisegment_copper_using_its_actual_shape() {
    let mut s = setup(20_000_000, 15_000_000);
    request(
        &mut s,
        "object.add_many",
        json!({"objects":[
            pad("a", "A", -4_000_000, 0), pad("b", "A", 4_000_000, 0),
            {"id":"bend","type":"track","net":"B","layer":"Top Layer","width":200_000,
             "x":0,"y":-4_000_000,"x2":0,"y2":-3_000_000,
             "pts":[[0,-4_000_000],[0,2_000_000],[2_000_000,2_000_000],[2_000_000,-3_000_000],[0,-3_000_000]]}
        ]}),
    );
    let out = request(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid", "preview":true, "nets":["A"]}),
    );
    assert_eq!(out["connected"], 1, "{out}");
    assert_eq!(out["failed"], json!([]));
}

#[test]
fn expands_local_window_when_a_detour_needs_more_room() {
    let mut s = setup(300_000_000, 300_000_000);
    request(
        &mut s,
        "object.add_many",
        json!({"objects":[
            pad("a", "A", -4_000_000, 0), pad("b", "A", 4_000_000, 0),
            {"id":"wall","type":"pad","w":2_000_000,"h":30_000_000,
             "x":0,"y":0,"layer":"Top Layer","net":"B","shape":"rect"}
        ]}),
    );
    let out = request(
        &mut s,
        "board.autoroute",
        json!({"algorithm":"grid", "preview":true, "nets":["A"]}),
    );
    assert_eq!(out["connected"], 1, "{out}");
}
