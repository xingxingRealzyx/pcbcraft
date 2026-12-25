use super::*;

fn point(mhz: f64, reflection: f64) -> Value {
    json!({"mhz":mhz,"s11_re":reflection,"s11_im":0.,
        "s11_db":20.*reflection.log10(),"r_ohm":50.*(1.+reflection)/(1.-reflection),"x_ohm":0.})
}

fn fixture() -> (Value, Value) {
    let p = json!({"format":"emcraft/1","model":"pcb_fdtd","mesh":"preview","port_mm":[1.,2.],
        "z0_ohm":50.,"start_mhz":2400.,"stop_mhz":2500.,"target_mhz":2450.,"points":5,
        "substrate":{"er":4.2},"layers":[{"polygons":[{"outer":[[0.,0.],[2.,0.],[1.,2.]],"holes":[]}]}]});
    let raw = json!({
        "project":p,"solver":"yee-fdtd-metal-cpml","version":"0.7.0","grid":[80,90,40],"steps":4000,"step_ps":0.5,
        "geometry":{"pass":true,"shared_nodes":0,"missing":0,"disconnected":0,"unresolved_gaps":0},
        "tail_db":-54.,"converged":true,"discretization":{"port_edges":1,"unresolved_gaps":0},
        "samples":[point(2400.,0.9),point(2425.,0.2),point(2450.,0.1),point(2475.,0.4),point(2500.,0.95)],
        "target":point(2450.,0.1),
        "fields":{"mhz":2450.,"accepted_w":0.99,"radiated_w":0.495,"flux_w":0.495,
            "efficiency_pct":50.,"power_error_pct":0.,"reliable":true,"warnings":[],
            "theta_deg":[0.,180.],"phi_deg":[0.,180.],"gain_dbi":[1.,1.,1.,1.],
            "directivity_dbi":[4.,4.,4.,4.],"realized_gain_dbi":[0.9,0.9,0.9,0.9],
            "peak_gain_dbi":1.,"peak_directivity_dbi":4.,"peak_realized_gain_dbi":0.9}
    });
    let cfg = json!({"max_s11_db":-10.,"min_efficiency_pct":51.,"min_peak_gain_dbi":2.,
        "band_start_mhz":2425.,"band_stop_mhz":2475.,"reference_ohm":50.});
    (raw, cfg)
}

#[test]
fn worst_in_band_is_not_the_target_nor_the_sweep_minimum() {
    let (r, c) = fixture();
    let v = evaluate(&r, &c).unwrap();
    assert_eq!(v["metrics"]["worst_mhz"], 2475.);
    assert_eq!(v["metrics"]["band_points"], 3);
    assert_eq!(v["metrics"]["sweep_min_mhz"], 2450.);
    let reasons = v["blockers"].to_string();
    for message in ["辐射效率低于", "峰值增益低于", "S11 超出", "空间网格"] {
        assert!(reasons.contains(message), "{reasons}");
    }
    assert_eq!(v["status"], "HOLD");
    assert_eq!(v["screening_only"], true);
    assert!(v["metrics"]["mesh_convergence"].is_null());
    assert_eq!(v["guidance"]["action"], "check_convergence");
    assert_eq!(v["guidance"]["usable_for_tuning"], false);
    let mut broken = r;
    broken["geometry"]["shared_nodes"] = json!(1);
    let assessment = evaluate(&broken, &c).unwrap();
    assert_eq!(assessment["guidance"]["action"], "repair_mesh");
    assert_eq!(assessment["guidance"]["usable_for_tuning"], false);
}

#[test]
fn saved_report_must_match_model_including_port_material_and_geometry() {
    let (r, mut c) = fixture();
    let mut model = r["project"].clone();
    model["components"] = json!([]);
    model["layers"][0]["polygons"][0]
        .as_object_mut()
        .unwrap()
        .remove("holes");
    validate(&r, &model, &c).unwrap();
    for path in [
        "/port_mm/0",
        "/substrate/er",
        "/layers/0/polygons/0/outer/0/0",
    ] {
        let mut stale = model.clone();
        *stale.pointer_mut(path).unwrap() = json!(3.5);
        assert!(validate(&r, &stale, &c).is_err());
    }
    c["reference_ohm"] = json!(75.);
    assert!(validate(&r, &model, &c).is_err());
}

#[test]
fn corrupt_or_incomplete_evidence_is_not_trusted() {
    let (r, c) = fixture();
    for path in [
        "/version",
        "/samples/0/mhz",
        "/samples/4/s11_re",
        "/fields/peak_gain_dbi",
        "/fields/gain_dbi/2",
        "/grid/2",
        "/target/s11_im",
        "/discretization/port_edges",
    ] {
        let mut damaged = r.clone();
        *damaged.pointer_mut(path).unwrap() = Value::Null;
        assert!(evaluate(&damaged, &c).is_err(), "{path}");
    }
    let mut forged = r;
    forged["samples"][3]["s11_db"] = json!(-60.);
    assert!(evaluate(&forged, &c).is_err());
}

#[test]
fn even_two_matching_meshes_are_only_screening_evidence() {
    let (mut r, _) = fixture();
    let c = json!({"max_s11_db":-0.1,"min_efficiency_pct":40.});
    r["project"]["mesh"] = json!("standard");
    assert!(evaluate(&r, &c).is_err());
    r["convergence"] = json!({"fine_mesh":"standard","coarse_mesh":"preview","adaptive":false,
        "coarse_samples":r["samples"],"coarse_grid":[40,50,20],"coarse_steps":3000,
        "coarse_tail_db":-44.,"coarse_converged":true,"interior_minima":true,
        "coarse_geometry":r["geometry"],"max_delta_db":0.,"max_complex_delta":0.,
        "spatial_ok":true,"temporal_ok":true,"passed":true});
    let v = evaluate(&r, &c).unwrap();
    assert_eq!(v["blockers"], json!([]));
    assert_eq!(v["advisories"].as_array().unwrap().len(), 1);
    assert_eq!(v["status"], "DESIGN_PASS");
    assert_eq!(v["screening_only"], true);
    assert_eq!(v["guidance"]["action"], "physical_review");
    assert_eq!(v["design_passed"], true);
    assert_eq!(v["physical_validation"], "UNMEASURED");
    assert_eq!(v["dual_grid"]["passed"], true);
    let mut non_converged = r.clone();
    non_converged["convergence"]["passed"] = json!(false);
    non_converged["convergence"]["spatial_ok"] = json!(false);
    let screen = evaluate(&non_converged, &c).unwrap();
    assert_eq!(screen["design_passed"], false);
    assert_eq!(screen["dual_grid"]["passed"], true);
    assert_eq!(screen["dual_grid"]["production_qualified"], false);
    let strict = json!({"max_s11_db": -10.0});
    let failed = evaluate(&r, &strict).unwrap();
    assert_eq!(failed["guidance"]["action"], "compare_candidates");
    assert_eq!(failed["design_passed"], false);
    assert_eq!(failed["dual_grid"]["passed"], false);
    assert_eq!(failed["guidance"]["usable_for_tuning"], true);
    r["convergence"]["coarse_tail_db"] = json!(-30.);
    assert_ne!(evaluate(&r, &c).unwrap()["dual_grid"]["passed"], true);
    assert!(
        evaluate(&r, &c).unwrap()["blockers"]
            .to_string()
            .contains("收敛")
    );
    assert_eq!(
        evaluate(&r, &c).unwrap()["metrics"]["mesh_convergence"],
        false
    );
    r["convergence"]["coarse_samples"][2] = point(2450., 0.5);
    assert!(evaluate(&r, &c).is_err());
}

#[cfg(unix)]
#[test]
fn invocation_stops_on_timeout_and_reports_solver_errors() {
    let out = tempfile::tempdir().unwrap();
    let file = out.path().join("output.json");
    let script = out.path().join("solver script");
    let execute = |body: &str, seconds| {
        fs::write(&script, body).unwrap();
        invoke(
            Path::new("/bin/sh"),
            script.to_str().unwrap(),
            &[],
            &file,
            Duration::from_secs(seconds),
        )
    };
    assert!(execute("exec sleep 2", 0).unwrap_err().contains("超时"));
    assert!(
        execute("echo 'invalid port' >&2; exit 1", 5)
            .unwrap_err()
            .contains("invalid port")
    );
}

#[test]
fn target_probe_is_also_checked_between_sweep_samples() {
    let (mut r, c) = fixture();
    r["project"]["target_mhz"] = json!(2460.);
    r["target"] = point(2460., 0.5);
    let f = &mut r["fields"];
    f["mhz"] = json!(2460.);
    f["accepted_w"] = json!(0.75);
    f["radiated_w"] = json!(0.375);
    f["flux_w"] = json!(0.375);
    let v = evaluate(&r, &c).unwrap();
    assert_eq!(v["metrics"]["worst_mhz"], 2460.);
    r["geometry"]["disconnected"] = json!(1);
    assert_eq!(
        evaluate(&r, &c).unwrap()["metrics"]["field_reliable"],
        false
    );
}

#[cfg(unix)]
#[test]
fn archive_before_validation_and_keep_diagnostics_separate() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("solver for CLI tests");
    fs::write(
        &exe,
        r#"#!/bin/sh
test -s "$2" || exit 3
case "$1" in
  fields) echo '{"solver":"test only","grid":[9,8,7]}' ;;
  mesh)   echo '{"grid":[9,8,7],"geometry":{"pass":false}}' ;;
  *)      exit 4 ;;
esac
"#,
    )
    .unwrap();
    fs::set_permissions(&exe, fs::Permissions::from_mode(0o700)).unwrap();
    let (r, c) = fixture();
    let model = &r["project"];
    let result = run(&exe, model, &c).unwrap();
    assert_eq!(result["solver"], "test only");
    assert!(validate(&result, model, &c).is_err());
    let diagnostics = diagnose(&exe, model).unwrap();
    assert_eq!(diagnostics["geometry"]["pass"], false);
    assert!(evaluate(&diagnostics, &c).is_err());
}
