use crate::design::{
    DesignSession,
    engineering::channel::{ChannelMap, Hit},
};
use serde_json::{Value, json};

fn pair() -> Value {
    json!({"name":"lane","positive":"A","negative":"B"})
}

fn track(net: &str, y: i64) -> Value {
    json!({"type":"track","layer":"F.Cu","net":net,"id":net,"width":200_000,
        "x":-4_000_000,"x2":4_000_000,"y":y,"y2":y})
}

fn board(mut rules: Value, mut objects: Vec<Value>, y: i64, height: i64) -> DesignSession {
    let mut s = DesignSession::default();
    s.request("document.new", json!({"kind":"pcb"})).unwrap();
    rules["clearance"] = json!(100_000);
    rules["max_vias"] = json!(0);
    s.request("document.rules", json!({"rules":rules})).unwrap();
    s.request("board.outline", json!({"w":16_000_000,"h":height}))
        .unwrap();
    for (id, x) in [("left", -6_000_000), ("right", 6_000_000)] {
        objects.push(
            json!({"type":"pad","shape":"rect","id":id,"net":"SIG","layer":"F.Cu",
          "x":x,"y":y,"w":500_000,"h":500_000}),
        );
    }
    crate::design::legacy_objects(&mut s, &json!(objects));
    s
}

fn route(s: &mut DesignSession, algo: &str, y: i64) -> Vec<Value> {
    let doc = &s.docs[0].file;
    let revision = doc.revision;
    let map = ChannelMap::new(&doc.data, "SIG");
    let result = s
        .request(
            "board.autoroute",
            json!({"algorithm":algo,"preview":true,
        "nets":["SIG"],"width":200_000}),
        )
        .unwrap();
    assert_eq!(result["connected"], 1, "{algo}: {result}");
    assert_eq!(s.docs[0].file.revision, revision);
    let segments = result["segments"].as_array().unwrap();
    assert!(!segments.is_empty());
    for o in segments {
        assert_eq!(o["net"], "SIG");
        assert_eq!(o["width"], 200_000);
        assert_ne!(hit(&map, o), Hit::Forbidden);
    }
    for x in [-6_000_000, 6_000_000] {
        assert!(
            segments
                .iter()
                .any(|o| o["x"] == x && o["y"] == y || o["x2"] == x && o["y2"] == y)
        );
    }
    segments.clone()
}

fn hit(map: &ChannelMap, o: &Value) -> Hit {
    let pt = |x: &str, y: &str| [o[x].as_i64().unwrap(), o[y].as_i64().unwrap()];
    map.evaluate("F.Cu", pt("x", "y"), pt("x2", "y2"), 200_000)
}

#[test]
fn a_legal_copper_gap_cannot_be_used_as_a_lane_inside_a_pair() {
    for enabled in [true, false] {
        let mut rules = json!({"differential_pairs":[pair()]});
        if !enabled {
            rules["pair_channel_protection"] = json!(false);
        }
        let mut s = board(
            rules,
            vec![track("A", -500_000), track("B", 500_000)],
            0,
            10_000_000,
        );
        let direct = s
            .request(
                "board.route",
                json!({"start":{"x":-6_000_000,"y":0},"end":{"x":6_000_000,"y":0},
            "net":"SIG","mode":"direct","preview":true,"layer":"Top Layer","width":200_000}),
            )
            .unwrap();
        assert_eq!(direct["routed"], !enabled, "{direct}");
        if enabled {
            assert_eq!(direct["diagnostics"][0]["code"], "PAIR_CHANNEL_CROSSING");
        }
        for algorithm in ["grid", "walkaround"] {
            let lines = route(&mut s, algorithm, 0);
            assert_eq!(lines.len() > 1, enabled, "{algorithm}: {lines:?}");
        }
    }
}

#[test]
fn protected_margin_is_a_preference_and_respects_its_configured_size() {
    for clearance in [0, 750_000] {
        let mut s = board(
            json!({"differential_pairs":[pair()],"pair_channel_clearance":clearance}),
            vec![track("A", -500_000), track("B", 500_000)],
            1_000_000,
            10_000_000,
        );
        for algorithm in ["grid", "walkaround"] {
            let lines = route(&mut s, algorithm, 1_000_000);
            assert_eq!(lines.len() > 1, clearance > 0, "{algorithm}: {lines:?}");
        }
    }
}

#[test]
fn series_windows_are_avoided_unless_they_are_the_only_route() {
    let mut objects = vec![];
    for (name, x, input, output) in [("R1", -550_000, "A", "X"), ("R2", 550_000, "B", "Y")] {
        objects.push(
            json!({"type":"footprint","id":name,"name":name,"x":x,"y":0,"w":600_000,"h":1_600_000}),
        );
        for (net, y) in [(input, -800_000), (output, 800_000)] {
            objects.push(
                json!({"type":"pad","id":net,"parent":name,"shape":"rect","layer":"F.Cu",
              "net":net,"x":x,"y":y,"w":600_000,"h":500_000}),
            );
        }
    }
    let rules =
        json!({"differential_pairs":[pair(),{"name":"second","positive":"X","negative":"Y"}]});
    for roomy in [true, false] {
        let mut s = board(
            rules.clone(),
            objects.clone(),
            0,
            if roomy { 10_000_000 } else { 2_600_000 },
        );
        let map = ChannelMap::new(&s.docs[0].file.data, "SIG");
        assert_eq!(hit(&map, &track("SIG", 0)), Hit::Component);
        for algorithm in ["grid", "walkaround"] {
            let lines = route(&mut s, algorithm, 0);
            assert_eq!(
                lines.iter().any(|o| hit(&map, o) == Hit::Component),
                !roomy,
                "{algorithm}: {lines:?}"
            );
        }
    }
}
