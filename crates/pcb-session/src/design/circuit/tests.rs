use super::{Analysis, DesignSession, Value, json, parts, topology};

fn schematic() -> (tempfile::TempDir, DesignSession) {
    let (dir, mut s) = parts::fixture();
    s.request("document.new", json!({"kind":"sch"})).unwrap();
    for (id, name, y, first, second) in [
        ("R_0603", "R7", 0, "3V3", "RESET"),
        ("C_0603", "C25", 10_000_000, "RESET", "GND"),
        ("LED_0603", "D1", 20_000_000, "GND", "RESET"),
    ] {
        s.request(
            "parts.place",
            json!({"part_id":id,"reference":name,"x":0,"y":y}),
        )
        .unwrap();
        s.request(
            "object.add_many",
            json!({"objects":[
                {"type":"net_label","name":first,"x":-5_080_000,"y":y},
                {"type":"net_label","name":second,"x":5_080_000,"y":y}
            ]}),
        )
        .unwrap();
    }
    (dir, s)
}

fn request() -> Value {
    json!({"references":["R7","C25"],"drive":"3V3","ground":"GND",
    "probes":{"voltage":"RESET","current":"R7"},"analysis":{"kind":"tran","voltage_v":3.3,
    "rise_s":0.0001,"step_s":0.00001,"stop_s":0.05}})
}

#[test]
fn partial_scope_pins_origin_and_revision_are_bound_to_preflight() {
    let (_home, mut s) = schematic();
    let before = s.request("document.get", json!({})).unwrap();
    let preview = s.request("sheet.simulate", request()).unwrap();
    assert_eq!(preview["partial"], true);
    assert_eq!(preview["preview"], true);
    assert!(preview.get("result").is_none());
    assert_eq!(preview["boundary"][0]["reference"], "D1");
    assert_eq!(preview["boundary"][0]["pin"], "2");
    assert_eq!(preview["boundary"][0]["net"], "RESET");
    assert_eq!(preview["components"][0]["pins"], json!(["3V3", "RESET"]));
    assert!((preview["components"][1]["value_si"].as_f64().unwrap() - 1e-7).abs() < 1e-20);
    assert_eq!(preview["nodes"]["GND"], "0");
    assert!(preview["deck"].as_str().unwrap().contains("R1 N1 N2 1e4"));
    assert_eq!(s.request("document.get", json!({})).unwrap(), before);
    let mut p = request();
    p["preview"] = json!(false);
    assert!(
        s.request("sheet.simulate", p.clone())
            .unwrap_err()
            .contains("expected_fingerprint")
    );
    p["expected_fingerprint"] = preview["fingerprint"].clone();
    for (key, value) in [
        ("probes", json!({"current":"R7"})),
        ("analysis", json!({"kind":"op","voltage_v":3.3})),
    ] {
        let mut changed = p.clone();
        changed[key] = value;
        assert!(
            s.request("sheet.simulate", changed)
                .unwrap_err()
                .contains("重新检查")
        );
    }
    s.docs[0].file.revision += 1;
    assert!(
        s.request("sheet.simulate", p)
            .unwrap_err()
            .contains("重新检查")
    );
}

#[test]
fn no_implicit_omissions_untrusted_models_or_invalid_probes() {
    let (_home, mut s) = schematic();
    for (key, value, why) in [
        ("references", json!([]), "模型"),
        ("references", json!(["R7", "missing"]), "找不到"),
        ("references", json!(["R7", "R7"]), "重复"),
        ("ground", json!("3V3"), "短接"),
        ("probes", json!({}), "至少"),
        ("probes", json!({"current":"D1"}), "电流"),
        ("probes", json!({"voltage":"RESET\n.end"}), "电压"),
        ("expected_revision", json!(0), "修订冲突"),
        ("executable", json!("/tmp/ignored"), "参数无效"),
        ("preview", json!("false"), "参数无效"),
    ] {
        let mut p = request();
        p[key] = value;
        let err = s.request("sheet.simulate", p).unwrap_err();
        assert!(err.contains(why), "{key}: {err}");
    }
    let saved = s.docs[0].file.data["objects"][0].clone();
    for (key, value) in [
        ("value", json!("22k")),
        ("symbol_kind", json!("capacitor")),
        ("dnp", json!(true)),
        ("model_key", json!("broken")),
    ] {
        s.docs[0].file.data["objects"][0][key] = value;
        assert!(
            s.request("sheet.simulate", request())
                .unwrap_err()
                .contains("R7")
        );
        s.docs[0].file.data["objects"][0] = saved.clone();
    }
    s.docs[0].file.data["objects"][0]["pins"][0]["name"] = json!("edited");
    assert!(
        s.request("sheet.simulate", request())
            .unwrap_err()
            .contains("自有库")
    );
}

#[test]
fn mode_validation_and_ideal_step() {
    let invalid = [
        Analysis::Tran {
            voltage_v: 3.,
            step_s: 0.,
            stop_s: 1.,
            rise_s: 0.,
        },
        Analysis::Tran {
            voltage_v: 3.,
            step_s: 1e-12,
            stop_s: 1.,
            rise_s: 0.,
        },
        Analysis::Tran {
            voltage_v: 3.,
            step_s: 0.1,
            stop_s: 1.,
            rise_s: 2.,
        },
        Analysis::Dc {
            start_v: 3.,
            stop_v: 0.,
            step_v: 0.1,
        },
        Analysis::Ac {
            bias_v: 0.,
            amplitude_v: 1.,
            start_hz: 0.,
            stop_hz: 100.,
            points_per_decade: 10,
        },
    ];
    for a in invalid {
        assert!(a.directives(None).is_err());
    }
    let tran = Analysis::Tran {
        voltage_v: 3.,
        step_s: 0.1,
        stop_s: 1.,
        rise_s: 0.,
    };
    assert_eq!(tran.directives(None).unwrap().0, "DC 0 PWL(0 3e0 1e0 3e0)");
}

#[test]
fn nominal_values_use_library_units_not_spice_suffixes() {
    for (kind, label, mark, num) in [
        ("resistor", "0Ω", "jumper", 0.),
        ("resistor", "1MΩ", "R", 1e6),
        ("resistor", "10k", "R", 1e4),
        ("capacitor", "1μF", "C", 1e-6),
        ("inductor", "2nH", "L", 2e-9),
    ] {
        assert_eq!(topology::nominal(kind, label), Some((mark, num)));
    }
    for (kind, label) in [
        ("led", "10k"),
        ("resistor", "NaN"),
        ("capacitor", "100"),
        ("inductor", "0H"),
        ("resistor", "-1Ω"),
        ("resistor", "1e-999Ω"),
        ("resistor", "33\n.end"),
    ] {
        assert_eq!(topology::nominal(kind, label), None);
    }
}

#[test]
fn fixed_supply_is_distinct_from_dc_bias_and_bound_to_approval() {
    let (_home, mut s) = schematic();
    let mut p = request();
    p["analysis"] = json!({"kind":"ac","amplitude_v":1.0,"bias_v":0.75,
        "start_hz":100,"stop_hz":1000,"points_per_decade":10});
    p["supply"] = json!({"net":"RESET","voltage_v":2.5});
    let report = s.request("sheet.simulate", p.clone()).unwrap();
    assert!(
        report["deck"]
            .as_str()
            .unwrap()
            .contains("DC 7.5e-1 AC 1e0")
    );
    assert!(
        report["deck"]
            .as_str()
            .unwrap()
            .contains("VBIAS N2 0 DC 2.5e0")
    );
    assert_eq!(report["supply"], p["supply"]);
    assert_eq!(report["basis"], "nominal");
    assert_eq!(report["boundary"], json!([]));
    p["expected_fingerprint"] = report["fingerprint"].clone();
    p["supply"]["voltage_v"] = json!(1.8);
    assert!(
        s.request("sheet.simulate", p.clone())
            .unwrap_err()
            .contains("已更改")
    );
    for bad in ["3V3", "GND", "unknown"] {
        p["supply"]["net"] = json!(bad);
        assert!(
            s.request("sheet.simulate", p.clone())
                .unwrap_err()
                .contains("辅助供电")
        );
    }
}

#[test]
fn noise_uses_generated_nodes_and_rejects_current_or_ground() {
    let (_home, mut s) = schematic();
    let mut p = request();
    p["analysis"] = json!({"kind":"noise","start_hz":20,"stop_hz":22050,"points_per_decade":10});
    for probes in [json!({}), json!({"voltage":"GND"}), p["probes"].clone()] {
        p["probes"] = probes;
        assert_eq!(
            s.request("sheet.simulate", p.clone()).unwrap_err(),
            super::NOISE_PROBE
        );
    }
    p["probes"] = json!({"voltage":"RESET"});
    p["study"] = json!({"kind":"sweep","parts":[{"reference":"R7","tolerance_pct":1}],
        "probe":"voltage","measure":"max","points":5});
    assert!(
        s.request("sheet.simulate", p.clone())
            .unwrap_err()
            .contains("参数研究")
    );
    let noise: Analysis = serde_json::from_value(p["analysis"].clone()).unwrap();
    assert!(noise.directives(None).is_err());
    assert_eq!(
        noise.directives(Some("N2")).unwrap(),
        (
            "DC 0e0 AC 1".to_owned(),
            ".noise V(N2) VDRIVE dec 10 2e1 2.205e4".to_owned()
        )
    );
}
