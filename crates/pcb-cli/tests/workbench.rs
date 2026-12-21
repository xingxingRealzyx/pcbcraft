//! Exercise the public NDJSON interface used by agents, including filesystem persistence.
mod support;

use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Stdio};

struct Workbench {
    process: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}
impl Workbench {
    fn start(dir: &Path) -> Self {
        let mut process = support::pcb(dir)
            .args(["design", "--batch"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let input = process.stdin.take().unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Self {
            process,
            input,
            output,
        }
    }
    fn call(&mut self, method: &str, params: &Value) -> Value {
        serde_json::to_writer(&mut self.input, &json!({"method":method,"params":params})).unwrap();
        self.input.write_all(b"\n").unwrap();
        self.input.flush().unwrap();
        let mut line = String::new();
        assert!(
            self.output.read_line(&mut line).unwrap() > 0,
            "CLI closed while executing {method}"
        );
        let mut answer: Value = serde_json::from_str(&line).unwrap();
        assert!(
            answer.get("error").is_none(),
            "{method}: {}",
            answer["error"]
        );
        answer["result"].take()
    }
    fn stop(mut self) {
        drop(self.input);
        assert!(self.process.wait().unwrap().success());
    }
}

fn create_document_types(cli: &mut Workbench, dir: &Path) {
    for (kind, ext) in [
        ("sch", "SchDoc"),
        ("schlib", "SchLib"),
        ("pcb", "PcbDoc"),
        ("pcblib", "PcbLib"),
        ("libpkg", "LibPkg"),
    ] {
        let name = format!("Blank.{ext}");
        let path = dir.join(&name);
        cli.call("document.new", &json!({"kind":kind,"name":name}));
        cli.call("document.save", &json!({"path":path}));
        cli.call("document.close", &json!({}));
        cli.call("document.open", &json!({"path":path}));
        let read = cli.call("document.get", &json!({}));
        assert_eq!(read["kind"], kind);
        assert_eq!(read["dirty"], false);
        assert_eq!(read["data"]["objects"], json!([]));
        cli.call("document.close", &json!({}));
    }
}

#[test]
fn a_failed_zone_refill_cannot_commit_a_drag_or_touch_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Pour.kicad_pcb");
    let board = r#"(kicad_pcb (version 20241229) (generator pcbnew)
      (layers (0 "F.Cu" signal) (31 "B.Cu" signal))
      (net 1 "A") (net 2 "GND")
      (segment (start 1 0) (end 2 0) (width 0.2) (layer "F.Cu") (net 1)
        (uuid 12300000-0000-4000-8000-000000000001))
      (zone (net 2) (net_name "GND") (layer "F.Cu")
        (uuid 12300000-0000-4000-8000-000000000002)
        (polygon (pts (xy 0 1) (xy 4 1) (xy 4 3) (xy 0 3)))
        (filled_polygon (layer "F.Cu") (pts (xy 0 1) (xy 4 1) (xy 4 3) (xy 0 3)))))"#;
    std::fs::write(&path, board).unwrap();
    std::fs::write(
        path.with_extension("kicad_pro"),
        r#"{"board":{"design_settings":{"rules":{"min_clearance":0.15}}}}"#,
    )
    .unwrap();
    let mut child = support::pcb(dir.path())
        .args(["design", "--batch", "--open"])
        .arg(&path)
        .env("PCBCRAFT_KICAD_CLI", dir.path().join("missing-cli"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut movement = json!({"ids":["12300000-0000-4000-8000-000000000001"],
                              "dx":0,"dy":-2_000_000,"preview":true});
    let get = json!({"method":"document.get","params":{}});
    writeln!(input, "{get}").unwrap();
    for preview in [true, false] {
        movement["preview"] = json!(preview);
        writeln!(
            input,
            "{}",
            json!({"method":"board.drag_tracks","params":movement})
        )
        .unwrap();
    }
    writeln!(input, "{get}").unwrap();
    drop(input);
    let result = child.wait_with_output().unwrap();
    assert!(result.status.success());
    let replies: Vec<Value> = serde_json::Deserializer::from_slice(&result.stdout)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(replies[1]["result"]["refill_zones"], true);
    assert!(
        replies[2]["error"].to_string().contains("重铺铜失败"),
        "{}",
        replies[2]
    );
    assert_eq!(replies[0]["result"]["dirty"], false);
    assert_eq!(replies[0]["result"], replies[3]["result"]);
    assert_eq!(std::fs::read_to_string(path).unwrap(), board);
}

fn compile_sealed_timer(cli: &mut Workbench, dir: &Path) -> Value {
    let ex = cli.call("library.example", &json!({"path":dir}));
    cli.call("document.open", &json!({"path":ex["project_path"]}));
    let artifact = dir.join("Sealed.IntLib");
    let build = cli.call("library.compile", &json!({"path":artifact}));
    assert_eq!(
        build["path"],
        json!(artifact),
        "compile diagnostics: {}",
        build["diagnostics"]
    );
    cli.call("document.close", &json!({}));
    std::fs::remove_dir_all(ex["directory"].as_str().unwrap()).unwrap();
    support::install(dir, &artifact);
    let lib = cli.call("document.open", &json!({"path":artifact}))["active"].clone();
    assert_eq!(cli.call("document.get", &json!({}))["read_only"], true);
    for facet in ["symbol", "land", "body", "time", "freq"] {
        let model = cli.call("component.get", &json!({"facet":facet}));
        assert_eq!(model["ready_count"], 5);
        assert_eq!(model["ok"], true);
        assert_eq!(model["properties"]["status"], "ready");
        match facet {
            "symbol" => assert_eq!(model["geometry"]["pins"].as_array().unwrap().len(), 8),
            "land" => assert_eq!(model["geometry"]["pads"].as_array().unwrap().len(), 8),
            "body" => assert!(
                model["step"]
                    .as_str()
                    .unwrap()
                    .contains("MANIFOLD_SOLID_BREP(")
            ),
            _ => assert!(model["rows"].as_array().unwrap().len() > 2),
        }
    }
    let sample = cli.call("component.sample", &json!({"facet":"freq","at":1_000_000}));
    assert_eq!(sample["sample"]["units"]["magnitude_ohm"], "Ohm");
    assert!(
        (sample["sample"]["values"]["magnitude_ohm"]
            .as_f64()
            .unwrap()
            - 20.963_740_544_2)
            .abs()
            < 1e-9
    );
    let edge = cli.call("component.sample", &json!({"facet":"time","at":0.2}));
    assert_eq!(edge["sample"]["edge_policy"], "post_edge_last_record");
    assert_eq!(edge["sample"]["values"]["out_v"], 5.);
    lib
}

fn place_and_connect(cli: &mut Workbench, dir: &Path, library_id: &Value) -> Value {
    let sch =
        cli.call("document.new", &json!({"name":"Timer.SchDoc","kind":"sch"}))["active"].clone();
    cli.call("sheet.place_component",&json!({"library_id":library_id,"component_id":"timingparts.ne555","reference":"U1","x":10_000_000,"y":-5_000_000}));
    let instances = cli.call("object.list", &json!({}));
    let timer = &instances["objects"][0];
    let pin = timer["pins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["number"] == "3")
        .unwrap();
    let x = timer["x"].as_i64().unwrap() + pin["x"].as_i64().unwrap();
    let y = timer["y"].as_i64().unwrap() + pin["y"].as_i64().unwrap();
    cli.call(
        "object.add_many",
        &json!({"objects":[
            {"type":"wire","x":x,"y":y,"x2":x+1_000_000,"y2":y},
            {"type":"net_label","x":x+1_000_000,"y":y,"name":"TIMER_OUT"}
        ]}),
    );
    let netlist = cli.call("sheet.netlist", &json!({"path":dir.join("timer.net.json")}));
    assert_eq!(netlist["valid"], true);
    let net = netlist["nets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == "TIMER_OUT")
        .unwrap();
    assert!(
        net["pins"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["reference"] == "U1" && p["pin"] == "3")
    );
    let bom = cli.call("sheet.bom", &json!({"path":dir.join("timer.bom.json")}));
    assert_eq!(
        bom["items"],
        json!([{"value":"NE555","component_id":"timingparts.ne555","quantity":1,"references":["U1"]}])
    );
    let saved_bom: Value =
        serde_json::from_slice(&std::fs::read(dir.join("timer.bom.json")).unwrap()).unwrap();
    assert_eq!(saved_bom, bom);
    let info = cli.call("component.validate", &json!({"instance_id":timer["id"]}));
    assert_eq!(info["complete"], true);
    cli.call("document.save", &json!({"path":dir.join("Timer.SchDoc")}));
    sch
}

fn move_and_reopen_board(cli: &mut Workbench, dir: &Path, sheet: &Value) {
    cli.call("sheet.to_pcb", &json!({"document_id":sheet}));
    let before = cli.call("object.list", &json!({}));
    let objects = before["objects"].as_array().unwrap();
    let fp = objects.iter().find(|o| o["type"] == "footprint").unwrap();
    assert_eq!(fp["name"], "U1");
    let pads: Vec<_> = objects.iter().filter(|p| p["parent"] == fp["id"]).collect();
    assert_eq!(pads.len(), 8);
    assert!(
        pads.iter()
            .any(|p| p["number"] == "3" && p["net"] == "TIMER_OUT")
    );
    let (dx, dy) = (4_000_000, -2_000_000);
    cli.call("object.update",&json!({"id":fp["id"],"changes":{"x":fp["x"].as_i64().unwrap()+dx,"y":fp["y"].as_i64().unwrap()+dy}}));
    let path = dir.join("Timer.PcbDoc");
    cli.call("document.save", &json!({"path":path}));
    cli.call("document.close", &json!({}));
    cli.call("document.open", &json!({"path":path}));
    let after = cli.call("object.list", &json!({}));
    let list = after["objects"].as_array().unwrap();
    for previous in pads {
        let current = list.iter().find(|p| p["id"] == previous["id"]).unwrap();
        for key in [
            "parent", "net", "number", "w", "h", "shape", "mount", "layer",
        ] {
            assert_eq!(current[key], previous[key], "changed pad field {key}");
        }
        assert_eq!(current["x"], previous["x"].as_i64().unwrap() + dx);
        assert_eq!(current["y"], previous["y"].as_i64().unwrap() + dy);
    }
    let verified = cli.call("component.validate", &json!({"instance_id":fp["id"]}));
    assert_eq!(verified["ready_count"], 5);
    assert_eq!(verified["complete"], true);
}
fn revise_routed_net(cli: &mut Workbench, sheet: &Value, dir: &Path) {
    let board = cli.call("document.summary", &json!({}));
    let origin = cli.call("query.find", &json!({"type":"footprint"}))["objects"][0].clone();
    let track = json!({"type":"track","x":0,"y":0,"x2":1_000_000,"y2":1_000_000,"width":250_000,"net":"TIMER_OUT","layer":"Top Layer"});
    cli.call("object.add", &json!({"object":track}));
    let labels = cli.call(
        "query.find",
        &json!({"document_id":sheet,"type":"net_label","text":"TIMER_OUT"}),
    );
    cli.call(
        "object.update",
        &json!({"document_id":sheet,"id":labels["objects"][0]["id"],"changes":{"name":"CLK"}}),
    );
    let params = json!({"document_id":sheet,"board_id":board["id"]});
    let eco = cli.call("sheet.eco", &params);
    assert_eq!(
        eco["changes"],
        json!([{"action":"update","reference":"U1"}])
    );
    let mut apply = params.clone();
    apply["board_revision"] = eco["board_revision"].clone();
    apply["expected_revision"] = eco["sheet_revision"].clone();
    cli.call("sheet.apply_eco", &apply);
    assert_eq!(
        cli.call("query.find", &json!({"type":"track","net":"CLK"}))["total"],
        1
    );
    let updated = cli.call("query.find", &json!({"type":"footprint"}))["objects"][0].clone();
    for k in ["id", "x", "y", "model_key"] {
        assert_eq!(updated[k], origin[k]);
    }
    assert_eq!(cli.call("sheet.eco", &params)["changes"], json!([]));
    let path = dir.join("Timer.kicad_sch");
    cli.call(
        "sheet.export",
        &json!({"document_id":sheet,"format":"kicad","path":path}),
    );
    let raw = std::fs::read_to_string(path).unwrap();
    let drawing = pcb_io::sexp::parse(&raw).unwrap();
    assert_eq!(drawing.head(), Some("kicad_sch"));
    assert_eq!(drawing.children("symbol").count(), 1);
    assert_eq!(drawing.children("wire").count(), 1);
    assert!(raw.contains("(label \"CLK\""));
}
#[test]
fn design_batch_compiles_places_connects_and_moves_a_complete_component() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path();
    let mut cli = Workbench::start(dir);
    create_document_types(&mut cli, dir);
    let compiled = compile_sealed_timer(&mut cli, dir);
    let sheet = place_and_connect(&mut cli, dir, &compiled);
    move_and_reopen_board(&mut cli, dir, &sheet);
    revise_routed_net(&mut cli, &sheet, dir);
    cli.stop();
}
