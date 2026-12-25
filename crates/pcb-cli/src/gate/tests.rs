use super::{Evidence, Request, Value, assess, json, satisfied};

// Exercise the independent stages without a solver or fabricated PASS results.
fn stages(erc: &Value, baseline: &Value, rules: &Value) -> Value {
    let req: Request = serde_json::from_value(json!({
        "objective":"test", "layer_count":2, "required_nets":["A"], "policy":{}
    }))
    .unwrap();
    assess(
        &req,
        &Evidence {
            task: &json!({"baseline":baseline}),
            pcb: &json!({"data":{"rules":rules}}),
            nets: &json!({"valid":true}),
            erc,
            eco: &json!({"changes":[],"warnings":[]}),
            conn: &json!({"complete":true,"fully_connected":true,"unconnected_count":0}),
            stack: &Value::Null,
            preview: &Value::Null,
            parts: &Value::Null,
            scope: &Value::Null,
            rf: &Value::Null,
            antenna: &Value::Null,
        },
    )["stages"]
        .take()
}

#[test]
fn valid_and_connected_does_not_clear_warnings_or_missing_diagnostics() {
    let mut report = json!({
        "valid":true, "pair_checks_complete":true, "pin_count":2,
        "routing_quality":{"passed":true}
    });
    for diagnostics in [
        Value::Null,
        json!({}),
        json!([{}]),
        json!([{"severity":"warning"}]),
        json!([{"severity":"error"}]),
    ] {
        report["diagnostics"] = diagnostics;
        let result = stages(&report, &report, &json!({}));
        assert_eq!(result["schematic"], "HOLD");
        assert_eq!(result["layout_drc"], "HOLD");
        assert_eq!(result["routing"], "PASS");
    }
    report["diagnostics"] = json!([{"severity":"info"}]);
    let result = stages(&report, &report, &json!({}));
    assert_eq!(result["schematic"], "PASS");
    assert_eq!(result["layout_drc"], "PASS");
    assert_eq!(result["routing_quality"], "PASS");
}

#[test]
fn routing_quality_requires_evidence_and_an_explicit_policy_must_be_frozen() {
    let mut board = json!({"valid":true,"diagnostics":[],"pair_checks_complete":true});
    let result = stages(&Value::Null, &board, &json!({}));
    assert_eq!(result["routing_quality"], "HOLD");
    board["routing_quality"] = json!({"passed":false});
    let result = stages(&Value::Null, &board, &json!({}));
    assert_eq!(result["routing_quality"], "HOLD");
    assert_eq!(result["routing"], "PASS");
    board["routing_quality"]["passed"] = json!(true);
    let result = stages(
        &Value::Null,
        &board,
        &json!({"routing_quality":{"warnings":"hold"}}),
    );
    assert_eq!(result["routing_quality"], "PASS");
    assert_eq!(result["routing_rules"], "HOLD");
}

#[test]
fn a_summary_cannot_override_a_missing_or_out_of_budget_metric() {
    let mut case = json!({
        "mode":"pi","status":"satisfied","decision":"satisfied",
        "metrics":[{"status":"satisfied"}]
    });
    assert!(satisfied(&case));
    for metrics in [
        Value::Null,
        json!([]),
        json!([{"status":"satisfied"},{"status":"margin"}]),
        json!([{"status":"failed"}]),
    ] {
        case["metrics"] = metrics;
        assert!(!satisfied(&case));
    }
}

#[test]
fn test_point_needs_paired_unique_exposed_copper_and_device_pin() {
    let req:Request=serde_json::from_value(json!({"objective":"link","layer_count":2,"required_nets":["A"],"required_pins":{"probe":"A"},"policy":{}})).unwrap();
    let mut pcb = json!({"data":{"objects":[{"type":"pad","name":"probe","mount":"smd","layer":"B.Cu","mask":true,"paste":false,"w":300_000,"h":300_000,"test_point":true,"net":"A"}]}});
    let mut nets =
        json!({"nets":[{"name":"A","pins":[{"reference":"U"}]}],"test_points":{"probe":"A"}});
    let conn = json!({"nets":[{"name":"A","component_count":1}]});
    assert!(super::missing_nets(&req, &pcb, &nets, &conn).is_empty());
    assert!(super::mismatched_pins(&req, &pcb, &nets).is_empty());
    let pad = pcb["data"]["objects"][0].clone();
    pcb["data"]["objects"][0]["paste"] = json!(true);
    assert!(!super::missing_nets(&req, &pcb, &nets, &conn).is_empty());
    pcb["data"]["objects"][0] = pad.clone();
    nets["nets"][0]["pins"] = json!([]);
    assert!(!super::missing_nets(&req, &pcb, &nets, &conn).is_empty());
    pcb["data"]["objects"].as_array_mut().unwrap().push(pad);
    assert!(!super::mismatched_pins(&req, &pcb, &nets).is_empty());
}
