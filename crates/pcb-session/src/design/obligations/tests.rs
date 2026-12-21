use super::{AntennaProtection, Value, infer, json};

fn task<'a>(report: &'a Value, id: &str) -> &'a Value {
    report["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["id"] == id)
        .unwrap()
}

#[test]
fn explicit_antenna_intent_survives_missing_net_information() {
    for objective in [
        "板载 PCB 天线",
        "onboard 2.4 GHz etched monopole",
        "printed antenna",
    ] {
        let r = infer(&json!({"objective":objective}), None, None);
        assert_eq!(r["antenna_required"], true);
        assert_eq!(r["antenna_nets"], json!([]));
        assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
    }
    let r = infer(
        &json!({"objective":"板载 PCB 天线","required_nets":["ANT_FEED","VANTAGE","RF_EN"]}),
        None,
        None,
    );
    assert_eq!(r["antenna_nets"], json!(["ANT_FEED"]));
}

#[test]
fn independent_board_scan_finds_renamed_feed_behind_matching_parts() {
    // Deliberately use no RF words in the objective, net names or component values.
    let pcb = json!({"objects":[
        {"type":"footprint","name":"L1","id":"inductor","model_key":"m"},
        {"type":"footprint","name":"C1","id":"shunt","category":"Ceramic Capacitors"},
        {"type":"track","net":"N22","x":0,"y":0,"x2":5_000_000,"y2":0,"width":300_000,"layer":"F.Cu"},
        {"type":"track","net":"N22","x":5_000_000,"y":0,"x2":6_000_000,"y2":1_000_000,"width":300_000,"layer":"Top Layer"},
        {"type":"pad","net":"N22","x":0,"y":0,"w":600_000,"h":600_000,"layer":"F.Cu","parent":"inductor"}
    ],"models":{"m":{"manifest":{"part":{"origin":{"category":"无源器件/电感"}}}}},
    "nets":[
        {"name":"N21","pins":[{"reference":"U1","name":"RF_OUT"},{"reference":"L1","name":"1"}]},
        {"name":"N22","pins":[{"reference":"L1","name":"2"},{"reference":"C1","name":"1"}]}
    ]});
    let p = json!({"rf_cases":[{"name":"first","net":"N99"}]});
    let r = infer(&p, None, Some(&pcb));
    assert_eq!(r["antenna_nets"], json!(["N22"]));
    assert_eq!(r["full_board_rf_nets"], json!(["N99"]));
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
    let r = infer(
        &json!({"rf_cases":[{"name":"second","net":"N22"}]}),
        None,
        Some(&json!({"data":pcb})),
    );
    assert_eq!(r["antenna_nets"], json!(["N22"]));
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
    assert_eq!(task(&r, "full_board_rf")["status"], "NEEDS_EVIDENCE");
    assert_eq!(task(&r, "full_board_rf")["cases"], json!(["second"]));
}

#[test]
fn external_connector_or_rf_control_is_not_a_printed_radiator() {
    let r = infer(
        &json!({"required_nets":["VANTAGE","ANT_SEL","RF_EN","ANT_SW"]}),
        None,
        None,
    );
    assert_eq!(r["tasks"], json!([]));
    let pcb = json!({"objects":[
        {"type":"footprint","name":"J1","id":"J","category":"连接器"},
        {"type":"pad","net":"ANT","parent":"J","x":0,"y":0,"w":500_000,"h":500_000,"layer":"F.Cu"},
        {"type":"track","net":"ANT","x":0,"y":0,"x2":5_000_000,"y2":0,"width":300_000,"layer":"F.Cu"}
    ]});
    let r = infer(
        &json!({"objective":"external antenna on coax connector"}),
        None,
        Some(&pcb),
    );
    assert_eq!(r["antenna_required"], false);
    assert_eq!(task(&r, "review:rf")["status"], "REVIEW");
    assert_eq!(task(&r, "review:connector")["references"], json!(["J1"]));
}

#[test]
fn same_net_pads_close_the_feed_even_with_layer_aliases() {
    let mut pcb = json!({"objects":[
        {"type":"pad","net":"RF","x":0,"y":0,"w":500_000,"h":500_000,"layer":"F.Cu","shape":"rect"},
        {"type":"pad","net":"RF","x":5_050_000,"y":0,"w":500_000,"h":500_000,"layer":"F.Cu","shape":"circle"},
        {"type":"track","net":"RF","x":0,"y":0,"x2":5_000_000,"y2":0,"width":300_000,"layer":"Top Layer"}
    ]});
    assert_eq!(
        infer(&json!({}), None, Some(&pcb))["antenna_required"],
        false
    );
    pcb["objects"][1]["layer"] = json!("B.Cu");
    assert_eq!(
        infer(&json!({}), None, Some(&pcb))["antenna_nets"],
        json!(["RF"])
    );
}

#[test]
fn native_nc_and_unused_chip_pairs_do_not_create_cases_but_live_pins_do() {
    let mut pcb = json!({"objects":[
        {"type":"pad","intentional_nc":true,"net":"USB_DP"},
        {"type":"pad","intentional_nc":true,"net":"USB_DM"}
    ],"nets":[
        {"name":"Net-U1-44","pins":[{"reference":"U1","name":"USB_DP"}]},
        {"name":"Net-U1-45","pins":[{"reference":"U1","name":"USB_DM"}]},
        {"name":"VDD","pins":[{"reference":"U1","name":"VDD","electrical_type":"power_in"}]}
    ]});
    assert_eq!(
        infer(&json!({}), None, Some(&pcb))["missing_coverage"],
        json!([])
    );
    for net in [0, 1] {
        pcb["nets"][net]["pins"]
            .as_array_mut()
            .unwrap()
            .push(json!({"reference":"R1","name":"1"}));
    }
    assert_eq!(
        infer(&json!({}), None, Some(&pcb))["missing_coverage"],
        json!(["si:Net-U1-44:Net-U1-45"])
    );
}

#[test]
fn unrelated_cases_cannot_satisfy_pair_or_supply_tasks() {
    let mut plan = json!({"required_nets":["GND","3V3","USB_DP","USB_DM","XTAL_P","XTAL_N"],
    "policy":{"copper_pour":{"require_reference_continuity":true},"simulations":[
        {"name":"rail","params":{"mode":"pi","net":"VBUS"}},
        {"name":"data","params":{"mode":"si","signal_net":"USB_DP","negative_net":"UNRELATED","max_skew_ps":15}}
    ]}});
    let r = infer(&plan, None, None);
    assert_eq!(r["missing_coverage"], json!(["si:USB_DP:USB_DM", "pi:3V3"]));
    plan["policy"]["simulations"][0]["params"]["net"] = json!("3V3");
    plan["policy"]["simulations"][1]["params"]["negative_net"] = json!("USB_DM");
    let r = infer(&plan, None, None);
    assert_eq!(r["missing_coverage"], json!([]));
    assert_eq!(task(&r, "si:USB_DP:USB_DM")["cases"], json!(["data"]));
    assert_eq!(task(&r, "pi:3V3")["cases"], json!(["rail"]));
}

#[test]
fn storage_clock_requires_related_si_and_emc_while_missing_heat_is_advisory() {
    let pcb = json!({"objects":[
        {"type":"footprint","value":"SPI Flash","name":"U2"},
        {"type":"footprint","value":"buck","name":"U3"},
        {"type":"footprint","library":"Crystal-4P","name":"Y1"}
    ],"nets":[
        {"name":"clock","pins":[{"reference":"U2","name":"CLK"},{"reference":"R1","name":"1"}]},
        {"name":"logic","pins":[{"reference":"U2","name":"VCC","electrical_type":"power_in"},{"reference":"U2","name":"IO2"},{"reference":"L1","name":"1"}]},
        {"name":"GND","pins":[{"reference":"U2","name":"VSS"},{"reference":"U2","name":"IO3"}]}
    ]});
    let r = infer(&json!({}), None, Some(&pcb));
    assert_eq!(
        r["missing_coverage"],
        json!(["pi:logic", "si:clock", "emc:clock"])
    );
    assert_eq!(task(&r, "review:converter")["required"], false);
    assert_eq!(task(&r, "review:crystal")["status"], "REVIEW");
}

#[test]
fn unproven_mapping_is_not_supplied_by_a_case() {
    let r = infer(
        &json!({"objective":"on-board PCB antenna","rf_cases":[{"name":"a","net":"other"}]}),
        None,
        None,
    );
    assert_eq!(r["inferred_antenna_nets"], json!([]));
    assert_eq!(r["antenna_mapping_unknown"], true);
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
    let board = json!({"objects":[{"type":"footprint","name":"AE1","category":"射频/印制天线"}]});
    let r = infer(&json!({}), None, Some(&board));
    assert_eq!(r["antenna_required"], true);
    assert_eq!(r["antenna_mapping_unknown"], true);
}

#[test]
fn printed_part_is_detected_even_without_a_free_tip() {
    let board = json!({"objects":[
        {"type":"footprint","name":"AE1","id":"a","category":"天线/板载天线"},
        {"type":"pad","parent":"a","net":"N27"},{"type":"pad","parent":"a","net":"GND"}
    ]});
    let r = infer(
        &json!({"rf_cases":[{"name":"wrong","net":"N91"}]}),
        None,
        Some(&board),
    );
    assert_eq!(r["inferred_antenna_nets"], json!(["N27"]));
    assert_eq!(r["antenna_mapping_unknown"], false);
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
}

#[test]
fn closed_rf_loop_and_copper_patch_are_detected_independently_of_cases() {
    let pcb = json!({"objects":[
        {"type":"zone","net":"ANT_1","points":[[0,0],[500_000,0],[0,500_000]]},
        {"type":"track","net":"ANT_2","layer":"F.Cu","x":0,"y":0,"x2":5_000_000,"y2":0,"width":300_000},
        {"type":"track","net":"ANT_2","layer":"F.Cu","x":5_000_000,"y":0,"x2":5_000_000,"y2":1_000_000,"width":300_000},
        {"type":"track","net":"ANT_2","layer":"F.Cu","x":5_000_000,"y":1_000_000,"x2":0,"y2":1_000_000,"width":300_000},
        {"type":"track","net":"ANT_2","layer":"F.Cu","x":0,"y":1_000_000,"x2":0,"y2":0,"width":300_000},
        {"type":"zone","net":"GND","points":[[0,0],[500_000,0],[0,500_000]]}
    ]});
    let r = infer(
        &json!({"antenna_designs":[{"net":"ANT_1"}],"rf_cases":[{"name":"partial","net":"ANT_2"}]}),
        None,
        Some(&pcb),
    );
    assert_eq!(r["inferred_antenna_nets"], json!(["ANT_1", "ANT_2"]));
    assert_eq!(
        task(&r, "antenna")["inference"],
        json!({"ANT_1":"feed_copper_zone","ANT_2":"feed_loop"})
    );
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_DESIGN");
    assert_eq!(task(&r, "antenna")["cases"], json!(["ANT_1"]));
}

#[test]
fn declared_antenna_and_full_board_review_are_independent() {
    let r = infer(
        &json!({"antenna_designs":[{"net":"N9","keepout_mm":[1,2,3,4]}]}),
        None,
        None,
    );
    assert_eq!(r["antenna_required"], true);
    assert_eq!(r["antenna_nets"], json!(["N9"]));
    assert_eq!(r["inferred_antenna_nets"], json!([]));
    assert_eq!(
        task(&r, "antenna")["checks"],
        json!(["project.antenna", "design_conditions"])
    );
    assert_eq!(task(&r, "antenna")["status"], "NEEDS_EVIDENCE");
    assert_eq!(r["full_board_rf_required"], false);
    let r = infer(&json!({"rf_cases":[{"name":"old","net":"N9"}]}), None, None);
    assert_eq!(r["antenna_required"], false);
    assert_eq!(r["full_board_rf_required"], true);
    assert_eq!(task(&r, "full_board_rf")["required"], true);
    assert_eq!(task(&r, "full_board_rf")["cases"], json!(["old"]));
}

#[test]
fn marked_keepouts_check_actual_copper_geometry_and_repositioned_bodies() {
    let before = json!({"objects":[{"id":"a","type":"track","net":"n4","layer":"F.Cu",
        "x":1,"y":1,"x2":98,"y2":99,"width":4,"antenna_keepout_nm":[0,0,100,100]}]});
    let mut report = infer(&json!({}), None, Some(&before));
    let guard = AntennaProtection::from_board(&mut report, &before, true)
        .unwrap()
        .unwrap();
    assert_eq!(report["inferred_antenna_nets"], json!(["n4"]));
    for intruder in [
        json!({"type":"track","layer":"In1.Cu","x":-100,"x2":300,"y":104,"y2":104,"width":10}),
        json!({"type":"pad","layer":"B.Cu","shape":"rect","x":103,"y":80,"w":10,"h":5}),
        json!({"type":"via","x":40,"y":-2,"diameter":10}),
        json!({"type":"footprint","layer":"B.Cu","x":110,"y":40,"w":4,"h":50,"rotation":90}),
        json!({"type":"zone","layer":"In2.Cu","filled_polygons":[[[-100,-100],[500,-100],[-100,500]]]}),
    ] {
        let mut after = before.clone();
        after["objects"].as_array_mut().unwrap().push(intruder);
        assert!(
            guard
                .verify(&before, &after)
                .unwrap_err()
                .contains("天线跨层净空")
        );
    }
    let mut first = before.clone();
    first["objects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id":"z","type":"zone","layer":"B.Cu","net":"GND",
        "filled_polygons":[[[0,0],[25,0],[0,25]]]}));
    let mut next = first.clone();
    next["objects"][1]["filled_polygons"] = json!([
        [[0, 0], [25, 0], [10, 15]],
        [[0, 0], [10, 15], [0, 25]],
        [[200, 200], [210, 200], [200, 210]]
    ]);
    guard.verify(&first, &next).unwrap();
    next["objects"][1]["filled_polygons"][2] = json!([[50, 50], [100, 50], [50, 100]]);
    assert!(guard.verify(&first, &next).is_err());
    let mut malformed = first.clone();
    malformed["objects"][0]["antenna_keepout_nm"] = json!([0, 0, 1, 0]);
    assert!(AntennaProtection::from_board(&mut report, &malformed, true).is_err());
}

#[test]
fn packaged_antenna_cues_trigger_review_without_imposing_a_board_radiator() {
    for objective in [
        "采用模组自带 PCB 天线",
        "WiFi module with a PCB antenna",
        "external antenna without PCB antenna",
    ] {
        let r = infer(&json!({"objective":objective}), None, None);
        assert_eq!(r["antenna_required"], false, "{objective}");
        assert_eq!(task(&r, "review:rf")["status"], "REVIEW");
    }
    for category in [
        "天线/芯片天线",
        "Ceramic antenna",
        "Wi-Fi 模组/板载天线",
        "MODULE PCB ANTENNA",
        "U.FL",
    ] {
        let pcb = json!({"objects":[
            {"type":"footprint","id":"a","name":"AE1","category":category},
            {"type":"pad","parent":"a","net":"ANT"},
            {"type":"track","net":"ANT","layer":"F.Cu","x":0,"y":0,"x2":5_000_000,"y2":0,"width":300_000}
        ]});
        let r = infer(&json!({}), None, Some(&pcb));
        assert_eq!(r["antenna_required"], false, "{category}");
        assert_eq!(task(&r, "review:rf")["references"], json!(["AE1"]));
    }
}

fn path(from: &str, to: &str) -> Value {
    json!({"name":format!("{from} to {to}"),"params":{"mode":"si","signal_net":"line_7",
        "from_pad":from,"to_pad":to,"branch_load_pf":0,"max_overshoot_pct":8}})
}

#[test]
fn branch_coverage_follows_the_frozen_direction_and_physical_contacts() {
    let board = json!({"objects":[
        {"type":"pad","name":"A","net":"line_7","id":"x"},
        {"type":"pad","name":"B","net":"line_7","id":"y"},
        {"type":"pad","name":"C","net":"line_7","id":"z"},
        {"type":"pad","name":"D","net":"elsewhere","id":"w"}
    ]});
    let id = "si:branches:line_7";
    let check = |cases: Value| {
        let r = infer(&json!({"policy":{"simulations":cases}}), None, Some(&board));
        task(&r, id)["status"].clone()
    };
    assert_eq!(check(json!([])), "REVIEW");
    for bad in [
        path("A", "B"),
        path("x", "y"),
        path("A", "D"),
        path("C", "A"),
        path("B", "C"),
    ] {
        assert_eq!(check(json!([path("A", "B"), bad])), "MISSING");
    }
    for key in ["branch_load_pf", "max_overshoot_pct"] {
        let mut incomplete = path("A", "C");
        incomplete["params"].as_object_mut().unwrap().remove(key);
        assert_eq!(check(json!([path("A", "B"), incomplete])), "MISSING");
    }
    assert_eq!(check(json!([path("y", "A"), path("C", "x")])), "COVERED");
    assert_eq!(check(json!([path("x", "B"), path("A", "z")])), "COVERED");
    let mut driven = board.clone();
    driven["objects"][0]["name"] = json!("A-1");
    driven["nets"] =
        json!([{"name":"line_7","pins":[{"reference":"A","pin":"1","electrical_type":"output"}]}]);
    let reversed = json!({"policy":{"simulations":[path("y","x"),path("C","x")]}});
    assert_eq!(
        task(&infer(&reversed, None, Some(&driven)), id)["status"],
        "MISSING"
    );
}

#[test]
fn timing_intent_survives_omitted_cases_and_a_new_terminal_in_the_layout() {
    let id = "si:branches:line_7";
    let mut plan = json!({"required_pins":{"A":"line_7","B":"line_7","C":"line_7"},
        "routing_rules":{"routing_groups":[{"name":"bus","nets":["line_7","another"],"synchronized":true}]}});
    assert_eq!(infer(&plan, None, None)["missing_coverage"], json!([id]));
    plan["routing_rules"] = json!({"clock_nets":["line_7"]});
    assert_eq!(infer(&plan, None, None)["missing_coverage"], json!([id]));
    plan["policy"] = json!({"simulations":[path("A","B"),path("A","C")]});
    assert_eq!(task(&infer(&plan, None, None), id)["status"], "COVERED");
    let mut board = json!({"objects":(["A","B","C","D"].map(|pin| json!({"type":"pad","name":pin,"net":"line_7","parent":pin})))});
    assert_eq!(
        infer(&plan, None, Some(&board))["missing_coverage"],
        json!([id])
    );
    board["objects"].as_array_mut().unwrap().extend([
        json!({"type":"footprint","id":"D","name":"Z","category":"resistor"}),
        json!({"type":"pad","net":"GND","parent":"D","name":"Z-2"}),
    ]);
    let r = infer(&plan, None, Some(&board));
    assert_eq!(task(&r, id)["status"], "COVERED");
    assert_eq!(task(&r, id)["shunts"], json!(["D"]));
}

#[test]
fn board_only_branch_loads_require_an_intact_native_passive_symbol() {
    use crate::library::{new_bundle, set_bundle_resource};
    let mut bundle = new_bundle("part", "Part");
    let symbol = json!({"format":"pcbcraft.symbol/1","kind":"capacitor",
        "pins":[{"id":"1","electrical_type":"passive"},{"id":"2","electrical_type":"passive"}]});
    set_bundle_resource(
        &mut bundle,
        "symbol",
        "resources/symbol.json",
        &symbol.to_string(),
        json!({"status":"ready","source":{"format":"pcbcraft.symbol/1"}}),
    )
    .unwrap();
    let key = crate::design::parts::digest(&bundle);
    let board = json!({"objects":[
        {"type":"pad","name":"A","net":"line_7","id":"source"},
        {"type":"pad","name":"B","net":"line_7","id":"sink"},
        {"type":"footprint","id":"body","name":"Device7","model_key":key},
        {"type":"pad","name":"P","net":"line_7","parent":"body","id":"signal"},
        {"type":"pad","name":"Q","net":"GND","parent":"body","id":"rail"}
    ],"models":{(key.clone()):bundle}});
    let plan =
        json!({"routing_rules":{"clock_nets":["line_7"]},"policy":{"simulations":[path("A","B")]}});
    let check = |data: &Value| task(&infer(&plan, None, Some(data)), "si:branches:line_7").clone();
    let pass = check(&board);
    assert_eq!(pass["status"], "COVERED");
    assert_eq!(pass["shunts"], json!(["P"]));
    let mut series = board.clone();
    series["objects"][4]["net"] = json!("other_signal");
    assert_eq!(check(&series)["status"], "MISSING");
    let mut invalid = board.clone();
    invalid["models"][&key]["resources"]["resources/symbol.json"] = json!("{}");
    assert_eq!(check(&invalid)["status"], "MISSING");
    let mut stale = board;
    stale["models"][&key]["manifest"]["revision"] = json!("changed");
    assert_eq!(check(&stale)["status"], "MISSING");
}
