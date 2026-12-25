#![cfg(not(target_arch = "wasm32"))]
use pcb_session::design::DesignSession;
use serde_json::{Value, json};

fn run(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m}: {e}"))
}
fn board() -> DesignSession {
    let mut s = DesignSession::default();
    run(&mut s, "document.new", json!({"kind":"pcb"}));
    run(
        &mut s,
        "board.outline",
        json!({"w":20_000_000,"h":14_000_000}),
    );
    s
}
fn line(id: &str, net: &str, y: i64, width: i64) -> Value {
    json!({"id":id,"type":"track","net":net,"layer":"Top Layer","x":-2_000_000,"y":y,"x2":2_000_000,"y2":y,"width":width})
}
fn has(report: &Value, code: &str) -> bool {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .any(|d| d["code"] == code)
}
fn save(s: &mut DesignSession, r: Value) {
    run(
        s,
        "document.rules",
        Value::Object([("rules".into(), r)].into_iter().collect()),
    );
}
#[test]
fn resolve_scoped_fields_and_reject_ambiguous_drafts_atomically() {
    let mut s = board();
    let rules = json!({"min_track_width":100_000,"clearance":100_000,
        "net_classes":[{"name":"PWR","nets":["VCC","VIN"],"min_track_width":175_000}],
        "scopes":[{"name":"all power","priority":10,"net_class":"PWR","min_track_width":350_000,"clearance":200_000},
                  {"name":"narrow escape","priority":20,"net_class":"PWR","nets":["VCC"],"layer":"F.Cu","min_track_width":200_000},
                  {"name":"disabled","priority":50,"enabled":false,"clearance":500_000}]});
    let before = run(&mut s, "document.get", json!({}));
    let report = run(
        &mut s,
        "board.rules_report",
        json!({"rules":rules,"net":"VCC","layer":"Top Layer"}),
    );
    assert_eq!(
        report["matched_scopes"],
        json!(["narrow escape", "all power"])
    );
    assert_eq!(report["effective"]["min_track_width"], 200_000);
    assert_eq!(report["effective"]["clearance"], 200_000);
    assert_eq!(run(&mut s, "document.get", json!({})), before);
    save(&mut s, rules.clone());
    for (net, l, w) in [
        ("VCC", "Bottom Layer", 350_000),
        ("VIN", "F.Cu", 350_000),
        ("OTHER", "F.Cu", 100_000),
    ] {
        assert_eq!(
            run(&mut s, "board.rules_report", json!({"net":net,"layer":l}))["effective"]["min_track_width"],
            w
        );
    }
    let mut conflict = rules;
    conflict["scopes"][1]["priority"] = json!(10);
    let before = run(&mut s, "document.get", json!({}));
    for r in [
        conflict,
        json!({"max_vias":-1}),
        json!({"scopes":[{"name":"bad","net_class":"unknown"}]}),
        json!({"clearance_matrix":[{"a":"track","b":"via","clearance":1},{"a":"via","b":"track","clearance":1}]}),
        json!({"allowed_layers":[]}),
        json!({"min_track_width":10,"max_track_width":9}),
        json!({"differential_pairs":[{"name":"usb","positive":"P","negative":"P"}]}),
        json!({"net_classes":[{"name":"foo","nets":["V"],"clearance":-5}]}),
    ] {
        assert!(
            s.request("document.rules", json!({"rules":r})).is_err(),
            "{r}"
        );
    }
    assert_eq!(before, run(&mut s, "document.get", json!({})));
}
#[test]
fn symmetric_matrix_and_via_in_pad_are_real_copper_checks() {
    let mut s = board();
    let pad = json!({"type":"pad","id":"p","name":"A","net":"B","x":0,"y":500_000,"w":600_000,"h":400_000,"layer":"Top Layer","mount":"smd"});
    let via = json!({"type":"via","id":"v","net":"B","x":0,"y":500_000,"diameter":350_000,"drill":150_000,"layer":"Top Layer","end_layer":"Bottom Layer"});
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad,via,line("t","A",0,200_000)]}),
    );
    let mut rules = json!({"clearance":100_000,"clearance_matrix":[{"a":"pad","b":"track","clearance":200_000}]});
    save(&mut s, rules.clone());
    let ok = run(&mut s, "board.drc", json!({}));
    assert!(ok["valid"] == true, "{ok}");
    rules["clearance_matrix"][0]["clearance"] = json!(200_001);
    rules["forbid_via_in_pad"] = json!(true);
    rules["max_vias"] = json!(0);
    save(&mut s, rules);
    let bad = run(&mut s, "board.drc", json!({}));
    for code in ["COPPER_CLEARANCE", "VIA_IN_PAD", "VIA_COUNT"] {
        assert!(has(&bad, code), "{bad}");
    }
    assert_eq!(bad, run(&mut s, "document.validate", json!({})));
    assert_eq!(
        bad,
        s.prepare_inspection("document.validate", json!({}))
            .unwrap()
            .run()
            .unwrap()
    );
}
#[test]
fn full_board_and_document_validate_apply_layer_area_and_width_overrides() {
    let mut s = board();
    save(
        &mut s,
        json!({"min_track_width":100_000,"max_track_width":500_000,"board_edge_clearance":250_000,
        "scopes":[{"name":"USB front","priority":10,"nets":["P"],"layer":"F.Cu","min_track_width":200_000,"clearance":250_000},
        {"name":"B only","priority":5,"nets":["Q"],"allowed_layers":["B.Cu"]}]}),
    );
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[line("1","P",0,150_000),line("2","Q",350_000,150_000),line("3","C",6_600_000,600_000)]}),
    );
    let d = run(&mut s, "board.drc", json!({}));
    for k in [
        "NET_CLASS_WIDTH",
        "COPPER_CLEARANCE",
        "ROUTING_LAYER",
        "MAX_TRACK_WIDTH",
        "EDGE_CLEARANCE",
    ] {
        assert!(has(&d, k), "{d}");
    }
    assert_eq!(run(&mut s, "document.validate", json!({})), d);
}
#[test]
fn differential_gap_parallelism_length_and_split_reference_are_audited() {
    let mut s = board();
    let rules = json!({"min_track_width":100_000,"clearance":100_000,
        "differential_pairs":[{"name":"USB","positive":"DP","negative":"DM","min_gap":180_000,"max_gap":200_000,
        "max_skew":10_000,"max_uncoupled":50_000,"reference_net":"GND"}]});
    save(&mut s, rules);
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[line("P","DP",0,200_000),line("N","DM",400_000,200_000)]}),
    );
    let d = run(&mut s, "board.drc", json!({}));
    assert!(has(&d, "RETURN_PATH"));
    assert_eq!(d["routing_quality"]["passed"], false);
    assert!(!has(&d, "PAIR_UNCOUPLED"));
    assert_eq!(d["pair_analysis"][0]["nets"][0]["uncoupled_nm"], 0);
    run(
        &mut s,
        "board.pour",
        json!({"net":"GND","layer":"Bottom Layer","remove_islands":false}),
    );
    let good = run(&mut s, "board.drc", json!({}));
    assert!(!has(&good, "RETURN_PATH"), "{good}");
    assert_eq!(good["routing_quality"]["passed"], true, "{good}");
    let mut split = line("VBUS", "VBUS", -2_000_000, 200_000);
    split["x"] = json!(0);
    split["x2"] = json!(0);
    split["y2"] = json!(2_000_000);
    split["layer"] = json!("Bottom Layer");
    run(&mut s, "object.add", json!({"object":split}));
    run(
        &mut s,
        "object.update",
        json!({"id":"N","changes":{"y":500_000,"y2":500_000,"x2":1_500_000}}),
    );
    let bad = run(&mut s, "board.drc", json!({}));
    for k in ["RETURN_PATH", "PAIR_UNCOUPLED", "PAIR_SKEW"] {
        assert!(has(&bad, k), "{bad}");
        assert!(bad["routing_quality"]["by_code"][k].is_number());
    }
    let missing = bad["pair_analysis"][0]["nets"][0]["unreferenced_nm"]
        .as_i64()
        .unwrap();
    assert!((500_000..=700_000).contains(&missing), "{bad}");
    run(
        &mut s,
        "object.update",
        json!({"id":"N","changes":{"y":379_999,"y2":379_999}}),
    );
    let bad = run(&mut s, "board.drc", json!({}));
    assert!(has(&bad, "COPPER_CLEARANCE"), "{bad}");
}
#[test]
fn zone_follows_matrix_and_refills_on_rule_change() {
    let mut s = board();
    run(
        &mut s,
        "object.add",
        json!({"object":line("1","A",0,150_000)}),
    );
    run(
        &mut s,
        "board.pour",
        json!({"net":"GND","layer":"F.Cu","clearance":200_000,"remove_islands":false}),
    );
    let area = |s: &mut DesignSession| {
        run(s, "document.get", json!({}))["data"]["objects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|o| o["type"] == "zone")
            .unwrap()["area_mm2"]
            .as_f64()
            .unwrap()
    };
    let old = area(&mut s);
    save(
        &mut s,
        json!({"clearance_matrix":[{"a":"track","b":"zone","clearance":400_000}]}),
    );
    assert!(area(&mut s) < old - 1.);
    let report = run(&mut s, "board.drc", json!({}));
    assert_eq!(report["valid"], true, "{report}");
}
#[test]
fn differential_breakout_regroups_unequal_pitch_without_shorting() {
    let mut s = board();
    let pad = |id: &str, net: &str, x: i64, y: i64| json!({"type":"pad","id":id,"w":350_000,"h":300_000,"net":net,"x":x,"y":y,"layer":"Top Layer"});
    run(
        &mut s,
        "object.add_many",
        json!({"objects":[pad("p","P",-2_500_000,250_000),pad("q","P",2_500_000,1_450_000),pad("n","N",-2_500_000,-250_000),pad("m","N",2_500_000,-450_000)]}),
    );
    save(
        &mut s,
        json!({"min_track_width":150_000,"clearance":127_000,"preferred_track_width":150_000,"differential_pairs":[{"name":"USB","positive":"P","negative":"N","min_gap":200_000,"max_gap":350_000}]}),
    );
    let p = json!({"ids":["p","q","n","m"],"gap":350_000});
    let r = run(&mut s, "board.route_pair", p);
    assert_eq!(r["strategy"], "coupled_fanout");
    let d = run(&mut s, "board.drc", json!({}));
    assert!(d["valid"] == true, "{d}");
    assert_eq!(d["unconnected_count"], 0);
}
