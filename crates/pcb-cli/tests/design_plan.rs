//! A plan can be checked and locked before a board exists.
use serde_json::{Value, json};
use std::process::{Command, Output};

fn invoke(method: &str, input: &Value) -> Output {
    Command::new(env!("CARGO_BIN_EXE_pcb"))
        .args(["project", method, "--params", &input.to_string()])
        .output()
        .unwrap()
}

fn example() -> Value {
    serde_json::from_str(include_str!("../../../docs/examples/design-plan.json")).unwrap()
}

#[test]
fn planning_requires_explicit_copper_and_four_solver_contracts() {
    let input = example();
    let output = invoke("plan", &input);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result["status"], "PLANNED");
    let hash = result["plan_sha256"].as_str().unwrap();
    assert_eq!(hash.len(), 64);
    for (key, bad) in [
        ("/layer_count", json!(3)),
        ("/routing_rules", Value::Null),
        ("/routing_rules/routing_style/severity", json!("disable")),
        ("/required_nets", json!([])),
        ("/required_pins/U1-6", json!("unknown")),
        ("/policy/copper_pour/required", json!(false)),
        ("/policy/copper_pour/layers/F.Cu/min_coverage", json!(0)),
        ("/policy/copper_pour/layers/B.Cu/min_coverage", json!(1.1)),
        ("/policy/copper_pour/require_ground_stitching", json!(false)),
        ("/policy/copper_pour/remove_islands", json!(false)),
        ("/policy/copper_pour/refill_after_routing", json!(false)),
        (
            "/policy/copper_pour/require_reference_continuity",
            json!(false),
        ),
        ("/policy/simulations/0/params/max_skew_ps", Value::Null),
        ("/policy/simulations/1/params/loads", json!([])),
        ("/policy/simulations/2/params/max_field_ut", json!(-1)),
        ("/policy/simulations/3/params/max_temp_c", Value::Null),
    ] {
        let mut modified = input.clone();
        *modified.pointer_mut(key).unwrap() = bad;
        assert!(!invoke("plan", &modified).status.success(), "{key}");
    }
    for mode in 0..4 {
        let mut modified = input.clone();
        modified["policy"]["simulations"]
            .as_array_mut()
            .unwrap()
            .remove(mode);
        assert!(!invoke("plan", &modified).status.success());
    }
    let mut changed = input;
    changed["policy"]["copper_pour"]["layers"]["In1.Cu"]["min_coverage"] = json!(0.35);
    changed["expected_plan_sha256"] = json!(hash);
    let denied = invoke("verify", &changed);
    assert!(!denied.status.success());
    assert!(String::from_utf8_lossy(&denied.stderr).contains("原计划指纹"));
}

#[test]
fn no_implicit_omission_of_a_copper_layer() {
    let mut input = example();
    input["policy"]["copper_pour"]["layers"]
        .as_object_mut()
        .unwrap()
        .remove("In2.Cu");
    assert!(!invoke("plan", &input).status.success());
    input["exempt_layers"] = json!({"In2.Cu":" "});
    assert!(!invoke("plan", &input).status.success());
    input["exempt_layers"]["In2.Cu"] = json!("separately validated split power plane");
    assert!(invoke("plan", &input).status.success());
    input["exempt_layers"]["In1.Cu"] = json!("also listed in copper_pour");
    assert!(!invoke("plan", &input).status.success());
}
