//! Exercise the AI gate in fresh CLI processes, including a real native release.
mod support;

use serde_json::{Value, json};
use std::{
    io::Write,
    path::Path,
    process::{Output, Stdio},
};
use tempfile::tempdir;

fn invoke(root: &Path, method: &str, params: &Value) -> Output {
    support::pcb(root)
        .args(["project", method, "--params", &params.to_string()])
        .output()
        .unwrap()
}

fn report(out: &Output, pass: bool) -> Value {
    let error = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.success(), pass, "{error}");
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{error}: {e}"))
}

fn plan() -> Value {
    json!({
        "objective":"Check the two-resistor test fixture",
        "layer_count":2, "required_nets":["TEST","GND"],
        "required_pins":{"R1-1":"TEST","R2-2":"GND"},
        "policy":{
            "aesthetic_target":0,
            "copper_pour":{
                "required":true,"remove_islands":true,"max_floating_islands":0,
                "refill_after_routing":true,"require_ground_stitching":true,
                "layers":{
                    "F.Cu":{"net":"GND","min_coverage":0.85},
                    "B.Cu":{"net":"GND","min_coverage":0.85}
                }
            },
            "simulations":[
                {"name":"DC","params":{"mode":"pi","net":"TEST","source":"R1-1",
                    "loads":[{"pad":"R2-1","current_a":0.05}],"max_drop_mv":10}},
                {"name":"Heat","params":{"mode":"thermal","max_temp_c":85,
                    "heat_sources":[{"reference":"R1","watts":0.015},{"reference":"R2","watts":0.015}]}},
                {"name":"Field","params":{"mode":"emc","signal_net":"TEST","from_pad":"R1-1",
                    "to_pad":"R2-1","probe_samples":9,"max_field_ut":50}},
                {"name":"Signal","params":{"mode":"si","signal_net":"TEST","from_pad":"R1-1",
                    "to_pad":"R2-1","max_overshoot_pct":15,"load_ohm":45,"load_pf":3,
                    "driver_model":{"kind":"thevenin","device":"Synthetic source","from_pad":"R1-1",
                    "source_kind":"measurement","source_ref":"Test port 1","conditions":"3.3 V","rise_ns":0.8,
                    "points":[{"current_ma":0,"voltage_v":3.3},{"current_ma":40,"voltage_v":1.5}]}}}
            ]
        }
    })
}

// Save the same two-layer design before and after filling the back. The front
// alone already connects the pins, so DRC alone cannot detect the omission.
fn fixture(root: &Path) -> Value {
    support::template(root, "R_0603");
    let mut request = plan();
    let locked = report(&invoke(root, "plan", &request), true);
    request["expected_plan_sha256"] = locked["plan_sha256"].clone();
    request["path"] = json!(root.join("both"));
    let rows = [
        json!({"method":"document.new","params":{"kind":"sch","name":"Network"}}),
        json!({"method":"parts.place","params":{"part_id":"R_0603","reference":"R1","x":0,"y":-4_000_000}}),
        json!({"method":"parts.place","params":{"part_id":"R_0603","reference":"R2","x":0,"y":4_000_000}}),
        json!({"method":"object.add_many","params":{"objects":[
            {"type":"net_label","name":"TEST","x":-5_080_000,"y":-4_000_000},
            {"type":"net_label","name":"TEST","x":-5_080_000,"y":4_000_000},
            {"type":"net_label","name":"GND","x":5_080_000,"y":-4_000_000},
            {"type":"net_label","name":"GND","x":5_080_000,"y":4_000_000}
        ]}}),
        json!({"method":"sheet.to_pcb","params":{"layer_count":2}}),
        json!({"method":"board.outline","params":{"w":20_000_000,"h":16_000_000}}),
        json!({"method":"object.list","as":"all","expect":{"/objects/3/name":"R2"}}),
        json!({"method":"object.update","bind":{"id":"all#/objects/3/id"},
            "params":{"changes":{"x":0,"y":4_000_000}}}),
        json!({"method":"object.add_many","params":{"objects":[
            {"type":"track","layer":"F.Cu","net":"TEST","x":-800_000,"y":0,
                "x2":-800_000,"y2":4_000_000,"width":500_000},
            {"type":"via","net":"GND","layer":"F.Cu","end_layer":"B.Cu","via_type":"through",
                "x":3_000_000,"y":2_000_000,"diameter":800_000,"drill":400_000}
        ]}}),
        json!({"method":"board.pour","params":{"net":"GND","layer":"F.Cu","remove_islands":true}}),
        json!({"method":"board.drc","expect":{"/valid":true,"/unconnected_count":0}}),
        json!({"method":"project.save","params":{"path":root.join("front"),"all":true}}),
        json!({"method":"board.pour","params":{"net":"GND","layer":"B.Cu","remove_islands":true}}),
        json!({"method":"project.save","params":{"path":request["path"],"all":true}}),
        json!({"method":"object.add","params":{"object":{"type":"via","net":"GND","layer":"F.Cu",
            "end_layer":"B.Cu","via_type":"through","x":5_000_000,"y":2_000_000,
            "diameter":800_000,"drill":400_000}}}),
        json!({"method":"board.pour"}),
        json!({"method":"project.save","params":{"path":root.join("revised"),"all":true}}),
    ];
    batch(root, &rows);
    request
}

fn batch(root: &Path, rows: &[Value]) {
    let mut child = support::pcb(root)
        .args(["design", "--batch", "--fail-fast"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    for row in rows {
        writeln!(child.stdin.as_mut().unwrap(), "{row}").unwrap();
    }
    assert!(child.wait().unwrap().success());
}

#[test]
fn only_current_verified_evidence_can_publish() {
    let temp = tempdir().unwrap();
    let mut request = fixture(temp.path());
    let review = report(&invoke(temp.path(), "verify", &request), true);
    assert_eq!(review["status"], "PASS");
    assert_eq!(review["stages"]["layout_drc"], "PASS");
    assert_eq!(review["stages"]["routing_quality"], "PASS");
    assert_eq!(review["baseline"]["routing_quality"]["passed"], true);
    assert_eq!(review["stages"]["parts"], "PASS");
    assert_eq!(review["parts"]["sheet"]["counts"]["baseline"], 2);
    assert_eq!(
        review["parts"]["sheet"]["part_lock"],
        review["parts"]["board"]["part_lock"]
    );
    assert_eq!(review["plan_sha256"], request["expected_plan_sha256"]);
    let copper = &review["baseline"]["copper_pour"];
    assert_eq!(copper["stitching_vias"], 1);
    assert_eq!(copper["floating_islands"], 0);
    assert_eq!(review["baseline"]["simulation"]["counts"]["satisfied"], 4);
    // Another valid revision of the same design needs its own review.
    let mut revised = request.clone();
    revised["path"] = json!(temp.path().join("revised"));
    let updated = report(&invoke(temp.path(), "verify", &revised), true);
    assert_ne!(updated["fingerprint"], review["fingerprint"]);
    let dest = temp.path().join("release");
    revised["destination"] = json!(dest);
    revised["expected_fingerprint"] = review["fingerprint"].clone();
    assert!(!invoke(temp.path(), "publish", &revised).status.success());
    assert!(!dest.exists());
    request["destination"] = json!(dest);
    request["expected_fingerprint"] = json!("wrong");
    assert!(!invoke(temp.path(), "publish", &request).status.success());
    assert!(!dest.exists());
    request["expected_fingerprint"] = review["fingerprint"].clone();
    let released = report(&invoke(temp.path(), "publish", &request), true);
    assert_eq!(released["fingerprint"], review["fingerprint"]);
    assert!(dest.join("manifest.json").is_file());
}

#[test]
fn connected_board_with_overlapping_copper_cannot_be_delivered() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let mut request = fixture(root);
    let path = root.join("overlap");
    batch(
        root,
        &[
            json!({"method":"project.open","params":{"path":request["path"]}}),
            json!({"method":"object.add","params":{"object":{
                "type":"track","layer":"F.Cu","net":"TEST","x":-800_000,"y":0,
                "x2":-800_000,"y2":4_000_000,"width":500_000
            }}}),
            json!({"method":"board.pour"}),
            json!({"method":"project.save","params":{"path":path,"all":true}}),
        ],
    );
    request["path"] = json!(path);
    let review = report(&invoke(root, "verify", &request), false);
    assert_eq!(review["baseline"]["valid"], true);
    assert_eq!(
        review["baseline"]["routing_quality"]["by_code"]["TRACK_OVERLAP"],
        1
    );
    assert_eq!(review["stages"]["routing"], "PASS");
    assert_eq!(review["stages"]["routing_quality"], "HOLD");
    assert_eq!(review["stages"]["layout_drc"], "HOLD");
    assert_eq!(review["status"], "HOLD");
    assert_eq!(review["iteration"]["next"], "project.iterate");
    let mut automatic = request.clone();
    automatic["work_dir"] = json!(path.join("forbidden"));
    assert!(!invoke(root, "iterate", &automatic).status.success());
    assert!(!path.join("forbidden").exists());
    automatic["work_dir"] = json!(root.join("auto"));
    let first = report(&invoke(root, "iterate", &automatic), true);
    assert_eq!(first["stop"], "accepted");
    assert_eq!(first["history"][1]["kind"], "cleanup");
    assert_eq!(first["retained_round"], 1);
    assert!(!root.join("auto/trial-02").exists());
    let mut run = request.clone();
    run["work_dir"] = json!(root.join("repair"));
    run["attempts"] = json!([{"kind":"candidate","path":path},{"kind":"cleanup"}]);
    let fixed = report(&invoke(root, "iterate", &run), true);
    assert_eq!(fixed["history"][1]["decision"], "rollback");
    assert_eq!(fixed["history"][2]["decision"], "retain");
    assert_eq!(fixed["status"], "PASS");
    assert_eq!(fixed["iteration"]["requires_repair"], false);
    assert_eq!(fixed["retained_round"], 2);
    let mut readback = request.clone();
    readback["path"] = fixed["verified_path"].clone();
    assert_eq!(
        report(&invoke(root, "verify", &readback), true)["fingerprint"],
        fixed["fingerprint"]
    );
    let again = report(&invoke(root, "verify", &request), false);
    assert_eq!(again["fingerprint"], review["fingerprint"]);
    assert!(!invoke(root, "iterate", &run).status.success());
    run["work_dir"] = json!(root.join("no-progress"));
    run["attempts"] = json!([{"kind":"candidate","path":path}]);
    let held = report(&invoke(root, "iterate", &run), false);
    assert_eq!(held["status"], "HOLD");
    assert!(held["verified_path"].is_null());
    assert_eq!(held["iteration"]["next"], "project.iterate");
    request["expected_fingerprint"] = review["fingerprint"].clone();
    request["destination"] = json!(root.join("blocked"));
    assert!(!invoke(root, "publish", &request).status.success());
    assert!(!root.join("blocked").exists());
}

#[test]
fn connected_is_insufficient_when_copper_or_solver_evidence_is_missing() {
    let temp = tempdir().unwrap();
    let mut request = fixture(temp.path());
    let mut front = request.clone();
    front["path"] = json!(temp.path().join("front"));
    let review = report(&invoke(temp.path(), "verify", &front), false);
    assert_eq!(review["status"], "HOLD");
    assert_eq!(review["stages"]["routing"], "PASS");
    assert_eq!(review["stages"]["copper_pour"], "HOLD");
    assert_eq!(review["baseline"]["copper_pour"]["layers"][1]["zones"], 0);
    let dest = temp.path().join("denied");
    front["destination"] = json!(dest);
    front["expected_fingerprint"] = review["fingerprint"].clone();
    assert!(!invoke(temp.path(), "publish", &front).status.success());
    assert!(!dest.exists());

    // Retrospective audit with no frozen plan must report missing evidence.
    request
        .as_object_mut()
        .unwrap()
        .remove("expected_plan_sha256");
    let audit = report(&invoke(temp.path(), "verify", &request), false);
    assert_eq!(audit["stages"]["plan"], "HOLD");
    assert_eq!(audit["stages"]["acceptance"], "PASS");
    request["policy"]["simulations"] = json!([]);
    let audit = report(&invoke(temp.path(), "verify", &request), false);
    assert_eq!(audit["stages"]["copper_pour"], "PASS");
    for stage in ["si", "pi", "thermal", "emc"] {
        assert_eq!(audit["stages"][stage], "HOLD");
    }
}

#[test]
fn declared_pin_assignment_and_limits_are_checked_against_the_design() {
    let temp = tempdir().unwrap();
    let fixture = fixture(temp.path());
    let mut request = plan();
    request["required_pins"]["R1-1"] = json!("GND");
    request["policy"]["simulations"][0]["params"]["max_drop_mv"] = json!(0.01);
    let locked = report(&invoke(temp.path(), "plan", &request), true);
    request["expected_plan_sha256"] = locked["plan_sha256"].clone();
    request["path"] = fixture["path"].clone();
    let failed = report(&invoke(temp.path(), "verify", &request), false);
    assert_eq!(failed["stages"]["plan"], "PASS");
    assert_eq!(failed["stages"]["requirements"], "HOLD");
    assert_eq!(failed["stages"]["pi"], "HOLD");
    assert_eq!(failed["stages"]["si"], "PASS");
    assert_eq!(failed["stages"]["acceptance"], "HOLD");
}

#[test]
fn a_changed_rule_snapshot_holds_an_otherwise_clean_board() {
    let temp = tempdir().unwrap();
    let original = fixture(temp.path());
    let mut request = plan();
    request["routing_rules"] = json!({"avoid_right_angles":true,"clock_nets":["TEST"]});
    let locked = report(&invoke(temp.path(), "plan", &request), true);
    assert_ne!(original["expected_plan_sha256"], locked["plan_sha256"]);
    request["expected_plan_sha256"] = locked["plan_sha256"].clone();
    request["path"] = original["path"].clone();
    let evaluation = report(&invoke(temp.path(), "verify", &request), false);
    assert_eq!(evaluation["status"], "HOLD");
    assert_eq!(evaluation["rule_lock"]["status"], "HOLD");
    assert!(
        !evaluation["rule_lock"]["changes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn removed_catalog_blocks_reusing_an_old_verification() {
    let temp = tempdir().unwrap();
    let mut req = fixture(temp.path());
    let verified = report(&invoke(temp.path(), "verify", &req), true);
    let current = temp.path().join("parts-home");
    std::fs::rename(&current, temp.path().join("old-profile")).unwrap();
    let review = report(&invoke(temp.path(), "verify", &req), false);
    assert_eq!(review["stages"]["parts"], "HOLD");
    assert_eq!(review["stages"]["fabrication"], "HOLD");
    assert_eq!(review["parts"]["board"]["counts"]["unknown"], 2);
    assert_ne!(verified["fingerprint"], review["fingerprint"]);
    let dest = temp.path().join("release");
    req["destination"] = json!(dest);
    req["expected_fingerprint"] = verified["fingerprint"].clone();
    assert!(!invoke(temp.path(), "publish", &req).status.success());
    assert!(!dest.exists());
}

#[test]
fn optional_part_losses_are_reported_and_declared_heat_is_still_checked() {
    let temp = tempdir().unwrap();
    let original = fixture(temp.path());
    let verify = |mut input: Value, pass| {
        let frozen = report(&invoke(temp.path(), "plan", &input), true);
        input["expected_plan_sha256"] = frozen["plan_sha256"].clone();
        input["path"] = original["path"].clone();
        report(&invoke(temp.path(), "verify", &input), pass)
    };
    let mut input = plan();
    input["policy"]["simulations"][1]["params"]["heat_sources"] =
        json!([{"reference":"R1","watts":0.015}]);
    let audit = verify(input.clone(), true);
    assert_eq!(audit["stages"]["thermal"], "PASS");
    assert_eq!(
        audit["unmodeled_heat_sources"],
        json!([{"case":"Heat","references":["R2"]}])
    );
    input["policy"]["simulations"][1]["params"]["max_temp_c"] = json!(10.);
    let failed = verify(input.clone(), false);
    assert_eq!(failed["stages"]["thermal"], "HOLD");
    input["policy"]["simulations"][1]["params"] = json!({"mode":"thermal","net":"TEST","source":"R1-1","loads":[{"pad":"R2-1","current_a":0.1}],"max_temp_c":85});
    let copper = verify(input, true);
    assert_eq!(
        copper["unmodeled_heat_sources"][0]["references"],
        json!(["R1", "R2"])
    );
}

#[test]
fn manufacturing_profile_and_previous_release_are_pinned_across_cli_processes() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let saved = fixture(root);
    let mut p = plan();
    p["manufacturing"] = json!({"profile":"jlcpcb","assembly":{},"process":{"mask":"green"}});
    let lock = report(&invoke(root, "plan", &p), true);
    assert_ne!(lock["plan_sha256"], saved["expected_plan_sha256"]);
    p["expected_plan_sha256"] = lock["plan_sha256"].clone();
    p["path"] = saved["path"].clone();
    let audit = invoke(root, "verify", &p);
    let result = report(&audit, audit.status.success());
    assert_eq!(
        result["status"], "PASS",
        "{}",
        result["fabrication"]["inspection"]
    );
    let release = root.join("first");
    let mut publish = p.clone();
    publish["destination"] = json!(release);
    publish["expected_fingerprint"] = result["fingerprint"].clone();
    let mut changed = publish.clone();
    changed["manufacturing"]["process"]["mask"] = json!("blue");
    assert!(!invoke(root, "publish", &changed).status.success());
    assert!(!release.exists());
    let out = report(&invoke(root, "publish", &publish), true);
    assert_eq!(out["files"].as_array().unwrap().len(), 10);
    let manifest = release.join("manifest.json");
    assert!(manifest.exists());
    assert!(release.join("PCB/Board-JLCPCB-Gerber.zip").is_file());
    assert!(release.join("SMT/CPL.xlsx").is_file());
    p["previous_manifest"] = json!(manifest);
    p["path"] = json!(root.join("revised"));
    let res = report(&invoke(root, "verify", &p), true);
    assert_eq!(res["fabrication"]["comparison"]["board_changed"], true);
    assert!(
        res["fabrication"]["comparison"]["plots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["name"] == "Board-PTH.drl" && item["status"] == "modified")
    );
    p["destination"] = json!(root.join("second"));
    p["expected_fingerprint"] = res["fingerprint"].clone();
    let mut prior = std::fs::read(&manifest).unwrap();
    prior.push(b' ');
    std::fs::write(&manifest, prior).unwrap();
    assert!(!invoke(root, "publish", &p).status.success());
    assert!(!root.join("second").exists());
}

#[test]
fn malformed_or_unknown_manufacturing_options_never_fall_back_to_x2() {
    let temp = tempdir().unwrap();
    for value in [
        json!(null),
        json!({"profile":"jlc"}),
        json!({"profile":"jlcpcb","assembly":false}),
        json!({"profile":"jlcpcb","process":{"via_fill":"auto"}}),
        json!({"profile":"jlcpcb","assembly":{"require_lcsc":"true"}}),
        json!({"profile":"jlcpcb","assemby":{}}),
    ] {
        let mut p = plan();
        p["manufacturing"] = value;
        assert!(!invoke(temp.path(), "plan", &p).status.success(), "{p}");
    }
}

#[test]
fn jlc_preview_can_be_published_by_a_new_board_export_process() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    fixture(root);
    let board = root.join("both/Network.PcbDoc");
    let destination = root.join("standalone");
    let export = |args: &[&str]| {
        support::pcb(root)
            .args(["board", "export", "--open"])
            .arg(&board)
            .args([
                "--format",
                "release",
                "--block-warnings",
                "true",
                "--manufacturing",
                r#"{"profile":"jlcpcb","assembly":{}}"#,
            ])
            .args(args)
            .output()
            .unwrap()
    };
    let first = report(&export(&["--preview", "true"]), true);
    assert_eq!(first["ready"], true);
    let hash = first["preview_sha256"].as_str().unwrap();
    let result = report(
        &export(&[
            "--preview",
            "false",
            "--path",
            destination.to_str().unwrap(),
            "--expected-revision",
            &first["revision"].to_string(),
            "--preview-sha256",
            hash,
        ]),
        true,
    );
    assert_ne!(first["document_id"], result["document_id"]);
    assert_eq!(result["manifest"], first["manifest"]);
    assert_eq!(result["preview_sha256"], hash);
    assert!(destination.join("manifest.json").is_file());
}

fn antenna_request() -> Value {
    let mut request = plan();
    request["objective"] = json!("RF evaluation fixture");
    request["rf_cases"] = json!([{
        "name":"feed inspection", "net":"TEST", "signal_pad":"R1-1", "reference_pad":"R1-2",
        "start_mhz":2200.0, "stop_mhz":2700.0, "points":101, "target_mhz":2450.0,
        "band_start_mhz":2400.0, "band_stop_mhz":2485.0, "max_s11_db":-10.0,
        "reference_ohm":50.0, "port_width_mm":0.16, "loss_tangent":0.02, "mesh":"preview"
    }]);
    request
}

#[test]
fn rf_case_locks_the_physics_and_rejects_incomplete_bounds() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let input = antenna_request();
    let declared = report(&invoke(root, "plan", &input), true);
    assert_eq!(declared["obligations"]["antenna_required"], false);
    assert_eq!(declared["obligations"]["full_board_rf_required"], true);
    assert_eq!(declared["coverage"], "PLANNED");
    let mut changed = input.clone();
    changed["rf_cases"][0]["port_width_mm"] = json!(0.2);
    let other = report(&invoke(root, "plan", &changed), true);
    assert_ne!(declared["plan_sha256"], other["plan_sha256"]);
    for (key, value) in [
        ("band_start_mhz", json!(2401)),
        ("reference_pad", json!("R1-1")),
        ("net", json!("GND")),
        ("points", json!(0)),
        ("mesh", json!("quick")),
        ("solver_path", json!("/tmp/ignored")),
        ("passed", json!(true)),
        ("max_s11_db", json!(0)),
    ] {
        let mut bad = input.clone();
        bad["rf_cases"][0][key] = value;
        assert!(!invoke(root, "plan", &bad).status.success(), "{key}");
    }
    let mut duplicate = input.clone();
    duplicate["rf_cases"]
        .as_array_mut()
        .unwrap()
        .push(input["rf_cases"][0].clone());
    assert!(!invoke(root, "plan", &duplicate).status.success());
}

#[test]
fn missing_em_evidence_blocks_otherwise_valid_plans_and_publication() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let saved = fixture(root);
    let mut input = plan();
    input["objective"] = json!("2.4 GHz PCB 天线");
    let declared = report(&invoke(root, "plan", &input), true);
    assert_eq!(declared["coverage"], "INCOMPLETE");
    input["expected_plan_sha256"] = declared["plan_sha256"].clone();
    input["path"] = saved["path"].clone();
    let review = report(&invoke(root, "verify", &input), false);
    assert_eq!(review["antenna"]["status"], "MISSING_DESIGN");
    assert_eq!(review["rf"]["status"], "NOT_APPLICABLE");
    assert_eq!(review["stages"]["coverage"], "HOLD");
    assert_eq!(review["stages"]["antenna_design"], "HOLD");
    assert_eq!(review["stages"]["antenna_conditions"], "HOLD");
    assert_eq!(review["stages"]["si"], "PASS");
    let dest = root.join("should-not-exist");
    input["destination"] = json!(dest);
    input["expected_fingerprint"] = review["fingerprint"].clone();
    assert!(!invoke(root, "publish", &input).status.success());
    assert!(!dest.exists());
}

#[test]
fn no_solver_no_fake_pass_and_changed_board_invalidates_the_bundle() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let saved = fixture(root);
    let mut request = antenna_request();
    let declared = report(&invoke(root, "plan", &request), true);
    request["path"] = saved["path"].clone();
    request["expected_plan_sha256"] = declared["plan_sha256"].clone();
    let missing = report(&invoke(root, "verify", &request), false);
    assert_eq!(missing["rf"]["status"], "MISSING_EVIDENCE");
    let dir = root.join("rf");
    request["evidence_dir"] = json!(dir);
    let run = || {
        support::pcb(root)
            .env("EMCRAFT_BIN", root.join("unavailable"))
            .args(["project", "simulate", "--params", &request.to_string()])
            .output()
            .unwrap()
    };
    let run1 = report(&run(), false);
    assert_eq!(run1["recorded"], false);
    let index = dir.join("manifest.json");
    let original = std::fs::read(&index).unwrap();
    assert!(!run().status.success());
    assert_eq!(std::fs::read(&index).unwrap(), original);
    request["expected_evidence_sha256"] = run1["rf"]["evidence_sha256"].clone();
    let mut revised = request.clone();
    revised["path"] = json!(root.join("revised"));
    let stale = report(&invoke(root, "verify", &revised), false);
    assert_eq!(stale["rf"]["status"], "STALE_EVIDENCE");
    let mut fake: Value = serde_json::from_slice(&original).unwrap();
    fake["cases"][0]["recorded"] = json!(true);
    fake["cases"][0]["assessment"] = json!({"status":"PASS","screening_only":false});
    std::fs::write(&index, fake.to_string()).unwrap();
    let failed = report(&invoke(root, "verify", &request), false);
    assert_eq!(failed["rf"]["status"], "INVALID_EVIDENCE");
    assert_eq!(failed["stages"]["rf_validation"], "HOLD");
}

#[test]
fn comparison_rechecks_each_candidate_against_one_plan() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let mut input = fixture(root);
    input.as_object_mut().unwrap().remove("path");
    input["candidates"] = json!([
        {"name":"without back fill","path":root.join("front")},
        {"name":"refilled","path":root.join("both")}
    ]);
    let review = report(&invoke(root, "compare", &input), true);
    assert_eq!(review["recommended"], "refilled");
    assert_eq!(review["candidates"][0]["stages"]["copper_pour"], "HOLD");
    assert_eq!(review["retained_baseline"], false);
    input["candidates"][0]["passed"] = json!(true);
    assert!(!invoke(root, "compare", &input).status.success());
}

fn early_design() -> Value {
    json!({"name":"etched prototype","net":"TEST","ground_net":"GND",
        "board_mm":[40,30],"keepout_mm":[0,4,10,21],"port_mm":[12,10],
        "reference_layer":"B.Cu","reference_ohm":50,"port_width_mm":0.16,
        "layers":[{"name":"F.Cu","depth_mm":0,"er":4.2,"copper_um":35},
            {"name":"B.Cu","depth_mm":1.6,"er":4.2,"copper_um":35}],
        "mesh":"standard","loss_tangent":0.02,"start_mhz":2200,
        "stop_mhz":2700,"points":101,"target_mhz":2450,
        "band_start_mhz":2400,"band_stop_mhz":2485,"max_s11_db":-10,
        "candidates":[{"name":"first","tracks":[{"width_mm":0.4,"points_mm":[[12,10],[4,10],[4,17]]}]}]
    })
}

#[test]
fn standalone_antenna_study_needs_no_board_and_cannot_forge_approval() {
    let t = tempdir().unwrap();
    let root = t.path();
    let dir = root.join("early");
    let mut study = json!({"antenna_designs":[early_design()],"antenna_dir":dir});
    let run = support::pcb(root)
        .env("EMCRAFT_BIN", root.join("unavailable"))
        .args(["project", "antenna", "--params", &study.to_string()])
        .output()
        .unwrap();
    let record = report(&run, false);
    assert!(dir.join("case-1.emcraft").is_file());
    assert_eq!(record["ready_for_layout"], false);
    assert_eq!(record["status"], "INCOMPLETE");
    assert_eq!(record["layout"], json!([]));
    let sha = record["evidence_sha256"].clone();
    study["expected_antenna_sha256"] = sha.clone();
    study["antenna_designs"][0]["keepout_mm"][1] = json!(5);
    let reject = invoke(root, "antenna", &study);
    assert!(String::from_utf8_lossy(&reject.stderr).contains("STALE_EVIDENCE"));
    let mut req = plan();
    req["antenna_designs"] = json!([early_design()]);
    req["objective"] = json!("PCB 天线");
    let frozen = report(&invoke(root, "plan", &req), true);
    assert_eq!(frozen["coverage"], "PLANNED");
    assert_eq!(frozen["obligations"]["antenna_required"], true);
    assert_eq!(frozen["obligations"]["full_board_rf_required"], false);
    let saved = fixture(root);
    req["path"] = saved["path"].clone();
    req["expected_plan_sha256"] = frozen["plan_sha256"].clone();
    let missing = report(&invoke(root, "verify", &req), false);
    assert_eq!(missing["antenna"]["status"], "MISSING_EVIDENCE");
    assert_eq!(missing["rf"]["status"], "NOT_APPLICABLE");
    req["antenna_dir"] = json!(dir);
    req["expected_antenna_sha256"] = sha;
    let invalid = report(&invoke(root, "verify", &req), false);
    assert_ne!(invalid["antenna"]["status"], "PASS");
    assert_eq!(invalid["stages"]["antenna_design"], "HOLD");
    assert_eq!(invalid["release_scope"], "PROTOTYPE_ONLY");
}

#[test]
fn planned_design_is_frozen_and_requires_every_independent_antenna() {
    let t = tempdir().unwrap();
    let root = t.path();
    let mut req = plan();
    req["antenna_designs"] = json!([early_design()]);
    let before = report(&invoke(root, "plan", &req), true);
    req["antenna_designs"][0]["board_mm"][0] = json!(45);
    let changed = report(&invoke(root, "plan", &req), true);
    assert_ne!(before["plan_sha256"], changed["plan_sha256"]);
    req["required_nets"]
        .as_array_mut()
        .unwrap()
        .push(json!("PCB_ANT2"));
    let missing = report(&invoke(root, "plan", &req), true);
    assert_eq!(missing["missing_antenna_designs"], json!(["PCB_ANT2"]));
    for (field, value) in [
        ("eligible", json!(true)),
        ("max_s11_db", json!(4)),
        ("net", json!("UNKNOWN")),
        ("band_start_mhz", json!(2401)),
        ("points", json!(1)),
        ("candidates", json!([])),
    ] {
        let mut bad = req.clone();
        bad["antenna_designs"][0][field] = value;
        assert!(!invoke(root, "plan", &bad).status.success(), "{field}");
    }
}

#[test]
fn antenna_tip_sweeps_freeze_the_same_geometry_as_explicit_candidates() {
    let t = tempdir().unwrap();
    let root = t.path();
    let mut request = plan();
    request["antenna_designs"] = json!([early_design()]);
    request["antenna_designs"][0]["candidates"][0]["tip_offsets_mm"] = json!([0, 1.5, -1]);
    let a = report(&invoke(root, "plan", &request), true);
    let options = &a["plan"]["antenna_designs"][0]["candidates"];
    assert_eq!(options[0]["tracks"][0]["points_mm"][2], json!([4, 17]));
    assert_eq!(options[1]["tracks"][0]["points_mm"][2], json!([4.0, 18.5]));
    assert_eq!(options[2]["tracks"][0]["points_mm"][2], json!([4.0, 16.0]));
    let b = report(&invoke(root, "plan", &a["plan"]), true);
    assert_eq!(a["plan_sha256"], b["plan_sha256"]);
    for bad in [
        json!([]),
        json!([1, 1]),
        json!([-7]),
        json!([40]),
        json!("auto"),
    ] {
        request["antenna_designs"][0]["candidates"][0]["tip_offsets_mm"] = bad;
        assert!(!invoke(root, "plan", &request).status.success());
    }
}

#[test]
fn estimated_and_measured_sources_have_distinct_verdicts_for_the_same_waveform() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let saved = fixture(root);
    let verify = |mut req: Value, success| {
        let lock = report(&invoke(root, "plan", &req), true);
        req["expected_plan_sha256"] = lock["plan_sha256"].clone();
        req["path"] = saved["path"].clone();
        report(&invoke(root, "verify", &req), success)
    };
    let mut input = plan();
    let p = &mut input["policy"]["simulations"][3]["params"];
    p["max_overshoot_pct"] = json!(0.);
    p["load_ohm"] = json!(100_000);
    p["driver_model"]["rise_ns"] = json!(0.1);
    p["driver_model"]["points"][1]["voltage_v"] = json!(2.9);
    let action = verify(input.clone(), false);
    let c = &action["baseline"]["simulation"]["cases"][3];
    assert_eq!(c["verdict"]["level"], "WARNING", "{c}");
    assert_eq!(action["stages"]["si"], "HOLD");
    assert_eq!(action["stages"]["acceptance"], "HOLD");
    assert_eq!(action["simulation_warnings"][0]["action"], "optimize");
    let mut strict = input.clone();
    strict["policy"]["simulations"][3]["params"]["require_overshoot"] = json!(true);
    let error = verify(strict, false);
    assert_eq!(
        error["baseline"]["simulation"]["cases"][3]["verdict"]["action"],
        "block"
    );
    assert_eq!(error["stages"]["si"], "HOLD");
    let p = &mut input["policy"]["simulations"][3]["params"];
    p.as_object_mut().unwrap().remove("driver_model");
    p["rise_ns"] = json!(0.1);
    p["source_ohm"] = c["driver"]["source_ohm"].clone();
    p["step_v"] = json!(3.3);
    let warning = verify(input.clone(), false);
    assert_eq!(warning["simulation_warnings"][0]["action"], "review");
    let mut strict = input.clone();
    strict["policy"]["simulations"][3]["params"]["require_overshoot"] = json!(true);
    let missing = verify(strict, false);
    assert_eq!(missing["stages"]["si"], "HOLD");
    assert_eq!(
        missing["baseline"]["simulation"]["cases"][3]["decision"],
        "unknown"
    );
    assert_eq!(warning["status"], "HOLD");
    assert_eq!(warning["passed"], false);
    assert_eq!(warning["stages"]["si"], "HOLD");
    assert_eq!(warning["stages"]["acceptance"], "HOLD");
    assert_eq!(
        warning["simulation_warnings"][0]["nominal_status"],
        "failed"
    );
    assert_eq!(warning["simulation_warnings"][0]["metrics"], c["metrics"]);
    assert_ne!(warning["fingerprint"], error["fingerprint"]);
    let mut publish = input.clone();
    publish["path"] = saved["path"].clone();
    publish["expected_plan_sha256"] = warning["plan_sha256"].clone();
    publish["expected_fingerprint"] = warning["fingerprint"].clone();
    publish["destination"] = json!(root.join("unverified"));
    assert!(!invoke(root, "publish", &publish).status.success());
    assert!(!root.join("unverified").exists());

    // Even a nominally in-budget waveform needs a credible stimulus.
    let mut estimated = plan();
    let params = &mut estimated["policy"]["simulations"][3]["params"];
    params.as_object_mut().unwrap().remove("driver_model");
    params["source_ohm"] = json!(45.0);
    params["step_v"] = json!(3.3);
    params["rise_ns"] = json!(0.8);
    let nominal = verify(estimated, false);
    assert_eq!(
        nominal["simulation_warnings"][0]["nominal_status"],
        "satisfied"
    );
    assert_eq!(nominal["stages"]["si"], "HOLD");
    input["policy"]["simulations"][3]["params"]["to_pad"] = json!("missing");
    let unknown = verify(input, false);
    assert_eq!(unknown["stages"]["si"], "HOLD");
    assert_eq!(unknown["baseline"]["simulation"]["decision"], "unknown");
}

#[test]
fn receiver_screen_catches_an_early_sample_without_an_overshoot_miss() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let saved = fixture(root);
    let mut plan = plan();
    let p = &mut plan["policy"]["simulations"][3]["params"];
    p["receiver_model"] = json!({"role":"data","to_pad":"R2-1","device":"Synthetic receiver",
        "source_ref":"Fixture B","conditions":"bench waveform","vil_v":0.6,"vih_v":1.3,
        "sample_ns":0.1,"setup_ns":0.65,"hold_ns":0.2});
    let verify = |mut input: Value, success| {
        let lock = report(&invoke(root, "plan", &input), true);
        input["expected_plan_sha256"] = lock["plan_sha256"].clone();
        input["path"] = saved["path"].clone();
        report(&invoke(root, "verify", &input), success)
    };
    let early = verify(plan.clone(), false);
    let row = &early["baseline"]["simulation"]["cases"][3];
    assert_eq!(row["verdict"]["nominal_passed"], true);
    assert_eq!(row["verdict"]["receiver"]["status"], "ERROR", "{row}");
    assert_eq!(row["decision"], "failed");
    assert_eq!(early["stages"]["si"], "HOLD");
    assert_eq!(early["stages"]["acceptance"], "HOLD");
    plan["policy"]["simulations"][3]["params"]["receiver_model"]["sample_ns"] = json!(2.);
    let valid = verify(plan.clone(), true);
    assert_eq!(
        valid["baseline"]["simulation"]["cases"][3]["verdict"]["receiver"]["status"],
        "PASS"
    );
    plan["policy"]["simulations"][3]["params"]["receiver_model"]["sample_ns"] = json!(1_000.);
    let absent = verify(plan.clone(), false);
    assert_eq!(
        absent["baseline"]["simulation"]["cases"][3]["decision"],
        "unknown"
    );
    assert_eq!(absent["stages"]["si"], "HOLD");
    plan["policy"]["simulations"][3]["params"]["receiver_model"]["to_pad"] = json!("R3-1");
    assert!(!invoke(root, "plan", &plan).status.success());
}

#[test]
fn brief_intake_precedes_creation_and_does_not_guess_authorization() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let blank = report(&invoke(root, "requirements", &json!({})), true);
    assert_eq!(blank["questions"].as_array().unwrap().len(), 8);
    let mut draft = blank["brief"].clone();
    for entry in draft["items"].as_object_mut().unwrap().values_mut() {
        *entry = json!({"state":"unrestricted"});
    }
    draft["items"]["manufacturing"] = json!({"state":"required","layer_count":2});
    draft["items"]["mechanical"] =
        json!({"state":"required","width_mm":64.5,"height_mm":32,"thickness_mm":1.2});
    let inspect = |b: &Value| invoke(root, "requirements", &json!({"brief":b}));
    let preview = report(&inspect(&draft), true);
    assert_eq!(preview["status"], "DRAFT");
    draft["confirmed_sha256"] = preview["sha256"].clone();
    assert_eq!(report(&inspect(&draft), true)["confirmed"], true);
    let mut args = json!({"name":"Example","template":"multi_layer","brief":draft});
    let created = report(&invoke(root, "create", &args), true);
    let board = &created["documents"][1]["data"];
    assert_eq!(board["design_brief"], draft);
    assert_eq!(board["board_thickness_nm"], 1_200_000);
    assert_eq!(board["objects"][0]["w"], 64_500_000);
    assert_eq!(board["objects"][0]["h"], 32_000_000);
    assert_eq!(pcb_session::design::stackup::names(board).len(), 2);
    args["layer_count"] = json!(4);
    assert!(!invoke(root, "create", &args).status.success());
    draft["items"]["manufacturing"]["layer_count"] = json!(4);
    assert_eq!(report(&inspect(&draft), true)["stale"], true);
    for invalid in [
        json!({"state":"unrestricted","total":5}),
        json!({"state":"required","total":20}),
        json!({"state":"preferred"}),
        json!({"state":"required","quantity":5,"currency":"CNY","total":60.001}),
        json!({"state":"missing","currency":"CNY"}),
    ] {
        draft["items"]["cost"] = invalid;
        assert!(!inspect(&draft).status.success());
    }
}

#[test]
fn hard_budget_requires_the_same_design_quantity_currency_and_total() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let original = fixture(root);
    let mut input = plan();
    let mut brief = report(&invoke(root, "requirements", &json!({})), true)["brief"].clone();
    for item in brief["items"].as_object_mut().unwrap().values_mut() {
        *item = json!({"state":"unrestricted"});
    }
    brief["items"]["cost"] = json!({"state":"required","quantity":5,"currency":"CNY","total":60});
    brief["items"]["manufacturing"] = json!({"state":"required","layer_count":2,"min_via_mm":0.3});
    brief["items"]["mechanical"] = json!({"state":"required","width_mm":20,"height_mm":16});
    brief["items"]["electrical"] = json!({"state":"required","max_drop_mv":10});
    brief["items"]["environment"] = json!({"state":"required","max_temp_c":85});
    brief["items"]["function"] = json!({"state":"required","nets":["TEST","GND"]});
    input["policy"]["brief"] = brief.clone();
    let draft = report(&invoke(root, "plan", &input), true);
    assert_eq!(draft["status"], "DRAFT");
    let confirm = |b: &mut Value| {
        b.as_object_mut().unwrap().remove("confirmed_sha256");
        b["confirmed_sha256"] =
            report(&invoke(root, "requirements", &json!({"brief":b})), true)["sha256"].clone();
    };
    confirm(&mut input["policy"]["brief"]);
    let locked = report(&invoke(root, "plan", &input), true);
    assert_eq!(locked["status"], "PLANNED");
    let mut verify = input.clone();
    verify["path"] = original["path"].clone();
    verify["expected_plan_sha256"] = locked["plan_sha256"].clone();
    let missing = report(&invoke(root, "verify", &verify), false);
    assert_eq!(
        missing["requirement_review"]["pending"],
        json!(["cost.total"])
    );
    assert_eq!(missing["stages"]["design_requirements"], "HOLD");
    verify["requirement_evidence"] = json!({"plan_sha256":locked["plan_sha256"],"board_sha256":missing["inputs"]["board_sha256"],
        "quote":{"quantity":5,"currency":"CNY","total":60,"source":"test quotation 1"}});
    let passed = report(&invoke(root, "verify", &verify), true);
    assert_eq!(passed["stages"]["design_requirements"], "PASS");
    assert_ne!(passed["fingerprint"], missing["fingerprint"]);
    for (key, value) in [
        ("quantity", json!(1)),
        ("currency", json!("USD")),
        ("source", json!(" ")),
    ] {
        let mut other = verify.clone();
        other["requirement_evidence"]["quote"][key] = value;
        assert!(!invoke(root, "verify", &other).status.success());
    }
    let mut changed = verify.clone();
    changed["path"] = json!(root.join("revised"));
    assert!(!invoke(root, "verify", &changed).status.success());
    verify["requirement_evidence"]["quote"]["total"] = json!(60.01);
    let excess = report(&invoke(root, "verify", &verify), false);
    assert_eq!(
        excess["requirement_review"]["blockers"],
        json!(["cost.total"])
    );
    verify["expected_fingerprint"] = passed["fingerprint"].clone();
    verify["destination"] = json!(root.join("blocked"));
    assert!(!invoke(root, "publish", &verify).status.success());
    assert!(!root.join("blocked").exists());
    input["policy"]["brief"]["items"]["cost"]["state"] = json!("preference");
    assert!(!invoke(root, "plan", &input).status.success());
    confirm(&mut input["policy"]["brief"]);
    input["expected_plan_sha256"] =
        report(&invoke(root, "plan", &input), true)["plan_sha256"].clone();
    input["path"] = original["path"].clone();
    let soft = report(&invoke(root, "verify", &input), true);
    assert_eq!(soft["status"], "PASS");
    assert_eq!(soft["stages"]["design_requirements"], "PASS");
    assert_eq!(
        soft["requirement_review"]["warnings"],
        json!(["cost.total"])
    );
}

#[test]
fn advisory_thermal_and_estimated_envelope_are_plan_bound() {
    let temp = tempdir().unwrap();
    let root = temp.path();
    let original = fixture(root);
    let mut request = plan();
    let cases = request["policy"]["simulations"].as_array_mut().unwrap();
    let hot = cases
        .iter_mut()
        .find(|c| c["params"]["mode"] == "thermal")
        .unwrap();
    hot["params"]["max_temp_c"] = json!(1.);
    let source = &mut cases
        .iter_mut()
        .find(|c| c["params"]["mode"] == "si")
        .unwrap()["params"];
    source.as_object_mut().unwrap().remove("driver_model");
    source["rise_ns"] = json!(0.8);
    source["step_v"] = json!(3.3);
    source["source_ohm"] = json!(45.);
    request["policy"]["si_envelope"] = json!({"source_tolerance_pct":10,"load_tolerance_pct":20});
    request["policy"]["thermal_advisory"] = json!(true);
    let planned = report(&invoke(root, "plan", &request), true);
    request["path"] = original["path"].clone();
    request["expected_plan_sha256"] = original["expected_plan_sha256"].clone();
    assert!(!invoke(root, "verify", &request).status.success());
    request["expected_plan_sha256"] = planned["plan_sha256"].clone();
    request["work_dir"] = json!(root.join("evidence"));
    let reviewed = report(&invoke(root, "iterate", &request), true);
    assert_eq!(reviewed["retained_round"], 0);
    assert_eq!(reviewed["si_evidence"]["production_qualified"], false);
    assert_eq!(reviewed["release_scope"], "PROTOTYPE_ONLY");
    assert_eq!(reviewed["advisories"][0]["mode"], "thermal");
    assert_ne!(reviewed["advisories"][0]["decision"], "satisfied");
    request["policy"]["si_envelope"]["load_tolerance_pct"] = json!(5);
    assert!(!invoke(root, "verify", &request).status.success());
}
