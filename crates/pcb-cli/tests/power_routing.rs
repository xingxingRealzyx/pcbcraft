//! Exercise power routing through the same batch interface used by agents.
use serde_json::{Value, json};
use std::{
    io::Write,
    process::{Command, Stdio},
};

#[test]
fn power_route_keeps_a_locked_width_across_detour_and_layer_change() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_pcb"))
        .args(["design", "--batch", "--fail-fast"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let route = json!({"net":"+5V","start":{"x":-5_000_000,"y":0},
        "end":{"x":5_000_000,"y":0},"layer":"F.Cu",
        "waypoints":[{"x":0,"y":2_000_000,"layer":"B.Cu"}],
        "mode":"walkaround","style":"orthogonal","width":500_000,"width_locked":true,
        "via_diameter":1_000_000,"via_drill":300_000});
    let mut preview = route.clone();
    preview["preview"] = json!(true);
    let requests = [
        json!({"method":"document.new","params":{"kind":"pcb","name":"power"}}),
        json!({"method":"board.outline","params":{"w":30_000_000,"h":20_000_000}}),
        json!({"method":"document.rules","params":{"rules":{"clearance":150_000,
            "min_track_width":150_000,"net_classes":[{"name":"PWR","nets":["+5V"],
            "min_track_width":400_000,"preferred_track_width":500_000}]}}}),
        json!({"method":"object.add_many","params":{"objects":[
            {"id":"src","type":"pad","x":-5_000_000,"y":0,"w":1_000_000,"h":1_000_000,"net":"+5V","layer":"F.Cu"},
            {"id":"dst","type":"pad","x":5_000_000,"y":0,"w":1_000_000,"h":1_000_000,"net":"+5V","layer":"B.Cu"},
            {"id":"obstacle","type":"pad","x":-2_500_000,"y":0,"w":1_200_000,"h":1_200_000,"net":"OTHER","layer":"F.Cu"}
        ]}}),
        json!({"method":"document.get","as":"before"}),
        json!({"method":"board.route","params":preview,"as":"preview",
            "bind":{"expected_revision":"before#/revision"}}),
        json!({"method":"document.get"}),
        json!({"method":"board.route","params":route,"bind":{"expected_revision":"preview#/revision"}}),
        json!({"method":"board.width_review","params":{"net":"+5V"}}),
        json!({"method":"board.connectivity"}),
        json!({"method":"board.drc"}),
    ];
    {
        let mut input = child.stdin.take().unwrap();
        for request in requests {
            writeln!(input, "{request}").unwrap();
        }
    }
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "stdout={}\nstderr={}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let rows: Vec<Value> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 11);
    assert_eq!(
        rows[4]["result"], rows[6]["result"],
        "preview changed the document"
    );
    for result in [&rows[5]["result"], &rows[7]["result"]] {
        assert_eq!(result["routed"], true, "{result}");
        assert!(result["necks"].as_array().unwrap().is_empty(), "{result}");
        let parts = result["segments"].as_array().unwrap();
        let tracks: Vec<_> = parts.iter().filter(|o| o["type"] == "track").collect();
        assert!(tracks.len() >= 2, "{result}");
        assert!(tracks.iter().all(|o| o["width"] == 500_000), "{result}");
        assert!(
            tracks
                .iter()
                .any(|o| matches!(o["layer"].as_str(), Some("F.Cu" | "Top Layer")))
        );
        assert!(
            tracks
                .iter()
                .any(|o| matches!(o["layer"].as_str(), Some("B.Cu" | "Bottom Layer")))
        );
        assert!(parts.iter().any(|o| o["type"] == "via"));
    }
    assert_eq!(rows[5]["result"]["committed"], false);
    assert_eq!(rows[7]["result"]["committed"], true);
    let widths = rows[8]["result"]["widths"].as_array().unwrap();
    assert_eq!(widths.len(), 1, "{}", rows[8]);
    assert_eq!(widths[0]["width_nm"], 500_000);
    assert_eq!(rows[9]["result"]["unconnected_count"], 0, "{}", rows[9]);
    assert_eq!(rows[10]["result"]["valid"], true, "{}", rows[10]);
}
