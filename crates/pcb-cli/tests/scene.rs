//! End-to-end snapshots using the public batch CLI, including unsaved geometry.
use serde_json::{Value, json};
use std::io::Write;
use std::process::{Command, Stdio};

fn batch(steps: &[(&str, Value)]) -> Vec<Value> {
    let home = tempfile::tempdir().unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_pcb"))
        .env("PCBCRAFT_LIBRARY_HOME", home.path())
        .args(["design", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    for (method, params) in steps {
        writeln!(input, "{}", json!({"method":method,"params":params})).unwrap();
    }
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(replies.len(), steps.len());
    replies
}

fn ok(reply: &Value) -> &Value {
    reply.get("result").unwrap_or_else(|| panic!("{reply}"))
}

#[test]
fn pick_and_select_use_copper_geometry_and_preserve_the_document() {
    let steps = [
        ("document.new", json!({"kind":"pcb"})),
        (
            "object.add_many",
            json!({"objects":[
                {"id":"diagonal","type":"track","layer":"Top Layer","net":"VCC","x":-2_000_000,"y":-2_000_000,"x2":2_000_000,"y2":2_000_000,"width":200_000},
                {"id":"via","type":"via","diameter":600_000,"drill":200_000,"net":"VCC","x":0,"y":0},
                {"id":"pad","type":"pad","w":2_000_000,"h":500_000,"x":5_000_000,"y":0,"layer":"B.Cu","rotation":45,"shape":"oval"},
                {"id":"outline","type":"outline","x":0,"y":0,"w":20_000_000,"h":10_000_000},
                {"id":"ghost","type":"text","x":0,"y":0,"hidden":true,"text":"Hidden"},
                {"id":"arc","type":"track","x":-6_000_000,"y":0,"x2":-4_000_000,"y2":0,"mid_x":-5_000_000,"mid_y":1_000_000,"width":150_000}
            ]}),
        ),
        ("document.get", json!({})),
        ("query.pick", json!({"x":0,"y":0,"tolerance_nm":0})),
        (
            "query.region",
            json!({"bounds_nm":[-1_900_000,1_600_000,-1_300_000,1_900_000]}),
        ),
        (
            "query.region",
            json!({"bounds_nm":[-310_000,-310_000,310_000,310_000],"mode":"contains"}),
        ),
        (
            "query.region",
            json!({"bounds_nm":[-1,-1,1,1],"net":"VCC","layers":["F.Cu"],"offset":1,"limit":1}),
        ),
        (
            "query.pick",
            json!({"x":0,"y":400_000,"layers":["Bottom Layer"],"tolerance_nm":100_000}),
        ),
        (
            "query.pick",
            json!({"x":4_500_000,"y":500_000,"tolerance_nm":0}),
        ),
        (
            "query.pick",
            json!({"x":5_500_000,"y":500_000,"tolerance_nm":0}),
        ),
        (
            "query.pick",
            json!({"x":-5_000_000,"y":1_000_000,"tolerance_nm":0}),
        ),
        (
            "query.region",
            json!({"include_hidden":true,"types":["text"]}),
        ),
        ("document.get", json!({})),
    ];
    let result = batch(&steps);
    let replies: Vec<_> = result.iter().map(ok).collect();
    assert_eq!(replies[3]["object_ids"], json!(["via", "diagonal"]));
    assert_eq!(replies[4]["total"], 0);
    assert_eq!(replies[5]["object_ids"], json!(["via"]));
    assert_eq!(replies[6]["total"], 2);
    assert_eq!(replies[6]["object_ids"], json!(["via"]));
    assert_eq!(replies[7]["objects"][0]["distance_nm"], 100_000);
    assert_eq!(replies[8]["total"], 0);
    assert_eq!(replies[9]["object_ids"], json!(["pad"]));
    assert_eq!(replies[10]["object_ids"], json!(["arc"]));
    assert_eq!(replies[11]["object_ids"], json!(["ghost"]));
    assert_eq!(replies[2], replies[12]);
}

#[test]
fn png_and_svg_share_mirrored_crop_and_highlight_coordinates() {
    let dir = tempfile::tempdir().unwrap();
    let png = dir.path().join("crop.png");
    let svg = dir.path().join("crop.svg");
    let mut frame = json!({"path":png,"width":400,"height":300,"padding_px":0,
        "highlight_net":"CLK","bounds_nm":[-2_000_000,-1_000_000,2_000_000,1_000_000],
        "theme":"dark","mirrored":true});
    let mut vector = frame.clone();
    vector["path"] = json!(svg);
    let bitmap = frame.clone();
    frame["overwrite"] = json!(true);
    let result = batch(&[
        ("document.new", json!({"kind":"pcb"})),
        ("render.2d", bitmap.clone()),
        (
            "object.add_many",
            json!({"objects":[
                {"id":"clk","type":"track","net":"CLK","x":1_000_000,"y":-2_000_000,"x2":1_000_000,"y2":2_000_000,"width":200_000},
                {"id":"pad","type":"pad","net":"VCC","x":-1_000_000,"y":0,"w":1_000_000,"h":1_000_000,"shape":"circle","drill":250_000}
            ]}),
        ),
        ("render.2d", bitmap),
        ("render.2d", frame),
        ("render.2d", vector),
    ]);
    assert_eq!(ok(&result[1])["object_count"], 0);
    assert!(result[3]["error"].is_string());
    let image = ok(&result[4]);
    assert_eq!(image["highlighted_count"], 1);
    assert_eq!(image["transform"], ok(&result[5])["transform"]);
    assert_eq!(image["transform"]["origin_px"], json!([200., 150.]));
    assert_eq!(image["transform"]["px_per_nm"], json!([-0.0001, -0.0001]));
    let pixmap = tiny_skia::Pixmap::load_png(png).unwrap();
    assert_eq!((pixmap.width(), pixmap.height()), (400, 300));
    let background = pixmap.pixel(0, 0).unwrap();
    assert_eq!(pixmap.pixel(100, 20).unwrap(), background);
    assert_eq!(pixmap.pixel(300, 150).unwrap(), background);
    assert_ne!(pixmap.pixel(320, 150).unwrap(), background);
    let lit = pixmap.pixel(100, 150).unwrap();
    assert_eq!([lit.red(), lit.green(), lit.blue()], [0x55, 0xed, 0xff]);
    let paths = std::fs::read_to_string(svg).unwrap();
    assert!(paths.contains("clipPath") && paths.contains("#55edff") && paths.contains("<path"));
}

#[test]
fn schematic_crossings_need_a_connection_and_text_stays_inert() {
    let dir = tempfile::tempdir().unwrap();
    let svg = dir.path().join("sheet.svg");
    let reply = batch(&[
        (
            "document.recover_copy",
            json!({"kind":"sch","name":"Legacy","data":{"objects":[
                {"id":"symbol","type":"component","name":"U1","x":3_000_000,"y":3_000_000,"rotation":90,
                 "pins":[{"x":-3_000_000,"y":0,"x2":-2_000_000,"y2":0,"number":"1","name":"CLK"}]}
            ]}}),
        ),
        (
            "object.add_many",
            json!({"objects":[
                {"id":"seg","type":"wire","x":-3_000_000,"y":0,"x2":3_000_000,"y2":0},
                {"id":"cross","type":"wire","x":0,"y":-2_000_000,"x2":0,"y2":2_000_000},
                {"id":"name","type":"net_label","name":"CLK","x":-2_000_000,"y":0},
                {"id":"annotation","type":"text","text":"<script>bad()</script>","x":-3_000_000,"y":-3_000_000}
            ]}),
        ),
        ("query.region", json!({"net":"CLK","types":["wire"]})),
        (
            "query.pick",
            json!({"x":3_000_000,"y":100_000,"types":["component"],"tolerance_nm":0}),
        ),
        (
            "object.add",
            json!({"object":{"type":"junction","id":"join","x":0,"y":0}}),
        ),
        ("render.2d", json!({"path":svg,"highlight_net":"CLK"})),
        ("query.region", json!({"net":"CLK"})),
    ]);
    assert_eq!(ok(&reply[2])["object_ids"], json!(["seg"]));
    assert_eq!(ok(&reply[3])["object_ids"], json!(["symbol"]));
    assert_eq!(ok(&reply[5])["highlighted_count"], 4);
    assert_eq!(
        ok(&reply[6])["object_ids"],
        json!(["seg", "cross", "name", "join"])
    );
    let content = std::fs::read_to_string(svg).unwrap();
    assert!(content.contains("#007acc") && !content.contains("<script>"));
}

#[test]
fn invalid_inputs_and_stale_requests_do_not_write_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blocked.png");
    let replies = batch(&[
        ("document.new", json!({"kind":"sch"})),
        ("query.pick", json!({"x":1})),
        ("query.pick", json!({"x":0,"y":0,"tolerance_nm":-1})),
        ("query.region", json!({"bounds_nm":[0,0,1,0]})),
        ("query.region", json!({"mode":"unexpected"})),
        ("render.2d", json!({"path":path,"width":1_000_000})),
        ("render.2d", json!({"path":path,"expected_revision":999})),
        ("render.2d", json!({"path":path,"padding_px":800})),
        ("render.2d", json!({"path":path,"limit":1})),
        ("query.region", json!({"width":1})),
        (
            "render.2d",
            json!({"path":dir.path().join("blocked.PcbDoc")}),
        ),
        ("render.2d", json!({})),
    ]);
    ok(&replies[0]);
    for reply in &replies[1..] {
        assert!(reply["error"].is_string(), "{reply}");
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn probe_requires_a_link_and_retains_every_physical_land_for_each_pin() {
    let dir = tempfile::tempdir().unwrap();
    let sheet = dir.path().join("sheet.SchDoc");
    let board = dir.path().join("board.PcbDoc");
    let duplicate = dir.path().join("duplicate.PcbDoc");
    let schematic = json!({
    "format":"pcbcraft.design","version":1,"kind":"sch","name":"sheet.SchDoc","revision":13,
    "data":{"design_id":"source","models":{"bundle":{"manifest":{"facets":{"land":{"pin_pad_map":[
        {"symbol_pin":"01","land_pad":"1a"},{"symbol_pin":"01","land_pad":"1b"}]}}}}},
    "objects":[
        {"id":"chip","type":"component","name":"U1","model_key":"bundle","x":1_000_000,"y":2_000_000,"rotation":90,
            "pins":[{"number":"01","name":"VDD","x":-2_000_000,"y":0,"x2":-1_000_000,"y2":0}]},
        {"id":"vcc","type":"power","name":"VCC","x":1_000_000,"y":0}
    ]}});
    let pcb = json!({"format":"pcbcraft.design","version":1,"kind":"pcb","name":"board.PcbDoc","revision":19,
    "data":{"source_sheet":"source","objects":[
        {"id":"fp","type":"footprint","name":"U1","source_instance":"chip","model_key":"bundle","x":0,"y":0},
        {"id":"p1","type":"pad","number":"1","land_id":"1a","net":"VCC","parent":"fp","x":0,"y":500_000},
        {"id":"p2","type":"pad","number":"1","land_id":"1b","net":"VDD","parent":"fp","x":0,"y":-500_000}
    ]}});
    std::fs::write(&sheet, schematic.to_string()).unwrap();
    std::fs::write(&board, pcb.to_string()).unwrap();
    std::fs::write(&duplicate, pcb.to_string()).unwrap();
    let reply = batch(&[
        ("document.open", json!({"path":sheet})),
        ("query.probe", json!({"reference":"U1"})),
        ("document.open", json!({"path":board})),
        (
            "query.probe",
            json!({"reference":"U1","pin":"01","net":"VCC"}),
        ),
        ("query.probe", json!({"pad_id":"p2"})),
        ("query.probe", json!({"instance_id":"chip","net":"VDD"})),
        ("document.open", json!({"path":duplicate})),
        ("query.probe", json!({})),
    ]);
    assert!(reply[1]["error"].is_string());
    let all = ok(&reply[3]);
    assert_eq!(all["sheet_revision"], 13);
    assert_eq!(all["board_revision"], 19);
    assert_eq!(all["total"], 2);
    assert_eq!(all["matches"][0]["pin_xy_nm"], json!([1_000_000, 0]));
    assert_eq!(all["matches"][0]["net_matches"], true);
    let reverse = ok(&reply[4]);
    assert_eq!(reverse["total"], 1);
    assert_eq!(reverse["matches"][0]["pin"], "01");
    assert_eq!(reverse["matches"][0]["net_matches"], false);
    assert_eq!(reverse["matches"][0]["land_id"], "1b");
    assert_eq!(reverse, ok(&reply[5]));
    assert!(reply[7]["error"].as_str().unwrap().contains("multiple"));
}

#[test]
fn imported_board_projects_arcs_and_edges_in_editor_coordinates() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("Arc.kicad_pcb");
    let output = dir.path().join("edges.svg");
    std::fs::write(&src, r#"(kicad_pcb (version 20241229) (generator pcbnew)
        (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
        (net 0 "") (net 1 "DATA")
        (arc (start 11 12) (mid 12 11) (end 13 12) (width 0.2) (layer "F.Cu") (net 1)
            (uuid 67480000-0000-4000-9000-000000000003))
        (gr_rect (start 1 2) (end 18 19) (stroke (width 0.05) (type solid)) (fill none) (layer "Edge.Cuts")
            (uuid 67480000-0000-4000-9000-000000000004)))"#).unwrap();
    let id = "67480000-0000-4000-9000-000000000003";
    let reply = batch(&[
        ("document.open", json!({"path":src})),
        (
            "query.pick",
            json!({"x":12_000_000,"y":-11_000_000,"tolerance_nm":0}),
        ),
        (
            "query.pick",
            json!({"x":12_000_000,"y":-12_000_000,"tolerance_nm":0}),
        ),
        (
            "render.2d",
            json!({"path":output,"layers":["Board Outline"]}),
        ),
        ("object.rotate", json!({"ids":[id],"preview":true})),
        ("object.get", json!({"id":id})),
        ("object.rotate", json!({"ids":[id]})),
        (
            "query.pick",
            json!({"x":10_000_000,"y":-11_000_000,"tolerance_nm":0}),
        ),
        ("document.undo", json!({})),
        ("object.get", json!({"id":id})),
    ]);
    assert_eq!(ok(&reply[1])["objects"][0]["net"], "DATA");
    assert_eq!(ok(&reply[2])["total"], 0);
    assert_eq!(ok(&reply[3])["object_count"], 0);
    assert!(std::fs::read_to_string(output).unwrap().contains("<path"));
    assert_eq!(ok(&reply[4])["changes"][0]["after"]["mid_x"], 10_000_000);
    assert_eq!(ok(&reply[5])["object"]["mid_x"], 12_000_000);
    ok(&reply[6]);
    assert_eq!(ok(&reply[7])["object_ids"], json!([id]));
    assert_eq!(ok(&reply[9])["object"], ok(&reply[5])["object"]);
}

#[test]
fn inner_layer_queries_respect_physical_via_extents() {
    let result = batch(&[
        ("document.new", json!({"kind":"pcb","layer_count":64})),
        (
            "object.add_many",
            json!({"objects":[
                {"id":"buried","type":"via","layers":["In2.Cu","In61.Cu"],"net":"A","diameter":600_000,"drill":250_000,"x":0,"y":0},
                {"id":"through","type":"via","net":"B","diameter":600_000,"drill":250_000,"x":2_000_000,"y":0}
            ]}),
        ),
        ("query.region", json!({"layers":["In31.Cu"]})),
        ("query.region", json!({"layers":["In62.Cu"]})),
        ("query.region", json!({"layers":["Bottom Layer"]})),
        ("board.set_stackup", json!({"layer_count":63})),
        ("board.stackup", json!({})),
    ]);
    assert_eq!(ok(&result[2])["total"], 2);
    assert_eq!(ok(&result[3])["object_ids"], json!(["through"]));
    assert_eq!(ok(&result[4])["object_ids"], json!(["through"]));
    assert!(result[5]["error"].as_str().unwrap().contains("偶数"));
    assert_eq!(ok(&result[6])["layer_count"], 64);
}
