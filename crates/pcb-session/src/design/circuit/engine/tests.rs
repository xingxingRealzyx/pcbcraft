use super::{Analysis, Sha256, Value, json, validate};
use sha2::Digest;

const DECK: &str = "probe\nVDRIVE n1 0 AC 1\nR1 n1 0 1k\n.ac dec 2 10 100\n.end\n";

fn report(run: &Value) -> Value {
    json!({"format":"circuitcraft.result/1","version":"0.1.0",
        "input_sha256":format!("{:x}", Sha256::digest(DECK.as_bytes())),"analyses":[run]})
}

#[test]
fn matrix_matches_nominal_size_and_auto_backend_but_allows_small_legacy_reports() {
    let report = |n: usize, backend: &str| json!({"matrix":{"unknowns":n,"backend":backend}});
    assert_eq!(super::matrix(&json!({}), Some(256)).unwrap(), None);
    assert!(super::matrix(&json!({}), Some(257)).is_err());
    for (n, backend) in [(256, "dense"), (257, "sparse"), (8192, "sparse")] {
        let value = report(n, backend);
        let info = super::matrix(&value, Some(n)).unwrap().unwrap();
        assert_eq!(json!(info), value["matrix"]);
        assert!(super::matrix(&value, Some(n - 1)).is_err());
    }
    for bad in [
        report(0, "dense"),
        report(256, "sparse"),
        report(257, "dense"),
        report(8193, "sparse"),
        report(257, "auto"),
        json!({"matrix":{"unknowns":257}}),
        json!({"matrix":{"unknowns":257.1,"backend":"sparse"}}),
        json!({"matrix":null}),
    ] {
        assert!(super::matrix(&bad, None).is_err(), "{bad}");
    }
}

#[test]
fn ac_preserves_complex_samples_and_checks_identity_and_full_axis() {
    let analysis = Analysis::Ac {
        bias_v: 0.,
        amplitude_v: 1.,
        start_hz: 10.,
        stop_hz: 100.,
        points_per_decade: 2,
    };
    let r = report(
        &json!({"kind":"ac","frequency_hz":[10.,31.622_776_601_683_793,100.],
        "voltages_v":{"n1":[[1.,0.],[1.,0.],[1.,0.]]},
        "currents_a":{"VDRIVE":[[-0.001,0.],[-0.001,0.],[-0.001,0.]],
                       "R1":[[0.001,0.],[0.001,0.],[0.001,0.]]}}),
    );
    let probe = |value: &Value| validate(value, DECK, &analysis, Some("0"), Some("R1"));
    let result = probe(&r).unwrap();
    assert_eq!(result["voltage"], json!([[0., 0.], [0., 0.], [0., 0.]]));
    assert_eq!(result["current"], r["analyses"][0]["currents_a"]["R1"]);
    assert!(validate(&r, DECK, &analysis, Some("missing"), None).is_err());
    assert!(validate(&r, DECK, &analysis, None, Some("missing")).is_err());
    assert!(validate(&r, "stale", &analysis, None, Some("R1")).is_err());
    for (path, change) in [
        ("/format", json!("other/1")),
        ("/version", json!("")),
        ("/analyses/0/kind", json!("dc")),
        ("/analyses/0/frequency_hz/1", json!(32.)),
        ("/analyses/0/voltages_v/n1/0", json!([1.])),
        ("/analyses/0/currents_a/R1/0/1", Value::Null),
        ("/analyses/0/currents_a/VDRIVE", json!([])),
        ("/analyses", json!([r["analyses"][0], r["analyses"][0]])),
    ] {
        let mut bad = r.clone();
        *bad.pointer_mut(path).unwrap() = change;
        assert!(probe(&bad).is_err(), "{path}");
    }
}

#[test]
fn real_traces_require_every_source_breakpoint_and_the_stop_time() {
    let run = report(&json!({"kind":"tran","time_s":[0.,0.1,0.3,0.6,0.9,1.],
        "voltages_v":{"n1":[0.,1.,1.,1.,1.,1.]},"currents_a":{"VDRIVE":[0.,-1.,-1.,-1.,-1.,-1.]}}));
    let analysis = Analysis::Tran {
        voltage_v: 1.,
        rise_s: 0.1,
        step_s: 0.3,
        stop_s: 1.,
    };
    let probe = |value: &Value| validate(value, DECK, &analysis, Some("n1"), None);
    let result = probe(&run).unwrap();
    assert!(result.get("current").is_none());
    assert_eq!(result["voltage"][5], 1.);
    assert_eq!(result["axis"][1], 0.1);
    for key in ["time_s", "voltages_v/n1", "currents_a/VDRIVE"] {
        let mut bad = run.clone();
        bad.pointer_mut(&format!("/analyses/0/{key}"))
            .unwrap()
            .as_array_mut()
            .unwrap()
            .remove(1);
        assert!(probe(&bad).is_err());
    }
}

#[test]
fn reverse_dc_and_op_have_distinct_axes() {
    let dc = Analysis::Dc {
        start_v: 1.,
        stop_v: 0.,
        step_v: -0.75,
    };
    let mut r = report(
        &json!({"kind":"dc","unit":"V","source":"VDRIVE","values":[1.,0.25],
        "voltages_v":{"in":[1.,0.25]},"currents_a":{"VDRIVE":[-1.,-0.25]}}),
    );
    let result = validate(&r, DECK, &dc, None, Some("VDRIVE")).unwrap();
    assert_eq!(result["axis"], json!([1., 0.25]));
    assert!(result.get("voltage").is_none());
    r["analyses"][0]["unit"] = json!("A");
    assert!(validate(&r, DECK, &dc, None, Some("VDRIVE")).is_err());
    let op = Analysis::Op { voltage_v: 1. };
    let r = report(&json!({"kind":"op","voltages_v":{"in":[1.]},"currents_a":{"VDRIVE":[-1.]}}));
    let result = validate(&r, DECK, &op, Some("0"), None).unwrap();
    assert_eq!(result["axis"], json!([0.]));
    assert_eq!(result["voltage"], json!([0.]));
}

#[cfg(unix)]
#[test]
fn child_timeout_failure_and_output_limits_are_enforced() {
    use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fake solver");
    let check = |body: &str, timeout, expected: &str| {
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        let error = super::invoke(&file, "solve", DECK, timeout).unwrap_err();
        assert!(error.contains(expected), "{error}");
    };
    check("exec /bin/sleep 5", Duration::from_millis(50), "超时");
    check(
        r#"echo '{"error":"singular"}' >&2; exit 1"#,
        Duration::from_secs(3),
        "singular",
    );
    check(
        "exec /bin/dd if=/dev/zero bs=65536 count=17 >&2",
        Duration::from_secs(3),
        "限制",
    );
}

#[test]
fn noise_and_ac_share_the_grid_but_only_noise_closes_the_band() {
    let noise = Analysis::Noise {
        bias_v: 0.,
        start_hz: 20.,
        stop_hz: 22050.,
        points_per_decade: 1,
    };
    let ac = Analysis::Ac {
        bias_v: 0.,
        amplitude_v: 1.,
        start_hz: 20.,
        stop_hz: 22050.,
        points_per_decade: 1,
    };
    let (kind, name, axis) = super::grid(&noise).unwrap();
    assert_eq!((kind, name), ("noise", "frequency_hz"));
    assert_eq!(axis.len(), 5);
    assert_eq!(axis.last(), Some(&22050.));
    assert_eq!(&axis[..4], &super::grid(&ac).unwrap().2[..]);
    assert!(super::check_budget(&noise, 400_000).is_ok());
    assert!(super::check_budget(&noise, 400_001).is_err());
    let mut run = json!({"kind":"noise","frequency_hz":axis});
    assert!(super::axis(&noise, &run).is_ok());
    run["frequency_hz"].as_array_mut().unwrap().pop();
    assert!(super::axis(&noise, &run).is_err());
}

#[test]
fn noise_rejects_stale_ports_wrong_units_and_inconsistent_contributions() {
    use std::collections::BTreeMap;
    let sources = BTreeMap::from([("R1".to_string(), "R7"), ("D:X2:D0".to_string(), "U3")]);
    let probe = |run: &Value| super::noise::validate("0.6.0", run, &[100., 101.], "N2", &sources);
    let mut run = json!({"output":"N2","reference":"0","source":"VDRIVE","input_unit":"V",
        "gain":[2.,2.],"output_v_per_sqrt_hz":[5e-9,5e-9],
        "input_per_sqrt_hz":[2.5e-9,2.5e-9],"output_rms_v":5e-9,"input_rms":2.5e-9,
        "contributions":[{"element":"D:X2:D0","mechanism":"shot","output_rms_v":4e-9},
            {"element":"R1","mechanism":"thermal","output_rms_v":3e-9}],
        "warnings":[]});
    let result = probe(&run).unwrap();
    assert_eq!(result["contributions"][0]["reference"], "U3");
    assert_eq!(result["contributions"][1]["reference"], "R7");
    for (key, value) in [
        ("/output", json!("N1")),
        ("/reference", json!("N2")),
        ("/source", json!("VBIAS")),
        ("/input_unit", json!("A")),
        ("/gain", json!([2.])),
        ("/input_per_sqrt_hz/1", json!(null)),
        ("/input_per_sqrt_hz/1", json!(3e-9)),
        ("/output_v_per_sqrt_hz/1", json!(-1e-9)),
        ("/output_rms_v", json!(7e-9)),
        ("/input_rms", json!(5e-9)),
        ("/warnings", json!(["zero_gain"])),
        ("/warnings", json!(["single_point"])),
        ("/contributions/0/element", json!("D:X3:D0")),
        ("/contributions/0/mechanism", json!("channel_thermal")),
        ("/contributions/1", run["contributions"][0].clone()),
    ] {
        let mut broken = run.clone();
        *broken.pointer_mut(key).unwrap() = value;
        assert!(probe(&broken).is_err(), "{key}");
    }
    run["gain"][1] = json!(1e-15);
    run["warnings"] = json!(["zero_gain"]);
    run["input_per_sqrt_hz"][1] = Value::Null;
    assert!(probe(&run).is_err());
    run["input_rms"] = Value::Null;
    assert!(probe(&run).is_ok());
    run["input_per_sqrt_hz"][1] = json!(0.);
    assert!(probe(&run).is_err());
}
