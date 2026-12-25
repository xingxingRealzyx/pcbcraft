//! Generated, synthetic divider fixture. No private parts or network calls.
use super::*;
use std::fs;

fn call(s: &mut DesignSession, m: &str, p: Value) -> Value {
    s.request(m, p).unwrap_or_else(|e| panic!("{m}: {e}"))
}
fn get(s: &mut DesignSession) -> Value {
    call(s, "document.get", json!({}))
}
fn fixture() -> (tempfile::TempDir, DesignSession, Value) {
    let dir = tempfile::tempdir().unwrap();
    let mut s = DesignSession::with_library_home(dir.path().to_owned());
    let lib = dir.path().join("Fixture.IntLib");
    let sym = dir.path().join("R.json");
    let source = json!({
      "tags":["Chip Resistor - Surface Mount"],
      "dataStr":{"head":{"docType":2,"x":50,"y":60,"c_para":{"pre":"R?","name":"TEST-10K","Value":"10k"}},"shape":[
       "P~show~1~1~30~55~180~p1^^30~55^^M30,55h10~#000^^1~43~55~0~A^^1~35~55~0~1^^0^^0",
       "P~show~1~2~70~65~0~p2^^70~65^^M60,65h10~#000^^1~56~65~0~B^^1~65~65~0~2^^0^^0"]},
      "packageDetail":{"dataStr":{"head":{"docType":4,"x":4000,"y":3000,"c_para":{"package":"TEST-0603"}},"shape":[
       "PAD~RECT~3995~3000~4~2~1~~1~0~~0~p1~0~~Y","PAD~RECT~4005~3000~4~2~1~~2~0~~0~p2~0~~Y"]}}
    });
    fs::write(&sym, source.to_string()).unwrap();
    let out = dir.path().join("U.json");
    let mut driver = source.clone();
    driver["tags"] = json!([]);
    driver["dataStr"]["head"]["c_para"] = json!({"pre":"U?", "name":"TEST-BUF"});
    for pin in driver["dataStr"]["shape"].as_array_mut().unwrap() {
        *pin = json!(
            pin.as_str()
                .unwrap()
                .replace("P~show~1~", "P~show~2~")
                .replace("~B^^", "~A^^")
        );
    }
    fs::write(&out, driver.to_string()).unwrap();
    let built = call(
        &mut s,
        "parts.build",
        json!({"library_id":"Fixtures","path":lib,"items":[
           {"part_id":"TEST-R","format":"easyeda","symbol_path":sym,"value":"10k","origin":{"library_id":"Fixtures","revision":"1","mpn":"TEST-10K"}},
           {"part_id":"TEST-BUF","format":"easyeda","symbol_path":out,"value":"BUF","origin":{"library_id":"Fixtures","revision":"1","mpn":"TEST-BUF"}}
        ]}),
    );
    call(
        &mut s,
        "parts.install",
        json!({"path":lib,"expected_current":"none","expected_sha256":built["sha256"],"preview":false}),
    );
    let t = json!({
       "id":"divider","title":"Divider","format":"pcbcraft.application/1","revision":1,"state":"reviewed",
       "inputs":{"vin":{"unit":"V","min":2,"default":5.0,"max":6}},
       "equations":[{"key":"rt","expr":"10000*(vin/2.5-1)","unit":"ohm","source":0}],
       "conditions":[{"left":"vin","op":">","right":"2.5","message":"headroom","level":"required","source":0}],
       "ports":["IN","GND"],
       "parts":[{"ref":"R1","role":"upper","select":{"target":"rt","tolerance":0.01,"choices":[
         {"part_id":"TEST-R","mpn":"TEST-10K","nominal":10000}]},"pins":{"1":"IN","2":"MID"},"sch_mm":[0,0],"pcb_mm":[0,0,0]},
        {"ref":"R2","role":"lower","part_id":"TEST-R","mpn":"TEST-10K","pins":{"1":"MID","2":"GND"},"sch_mm":[35,0],"pcb_mm":[6,0,0]}],
       "rules":[{"kind":"path_length","pins":["R1.2","R2.1"],"level":"required","source":0,"message":"path","max_mm":8},
                {"kind":"trace_width","nets":["MID"],"level":"advisory","source":0,"message":"width","min_mm":0.3}],
       "evidence":[{"url":"urn:test","label":"Divider","page":1,"sha256":"a".repeat(64)}]
    });
    (dir, s, t)
}

fn install(dir: &tempfile::TempDir, s: &DesignSession, t: &Value) {
    let lib = parts::library(s, false).unwrap();
    let home = dir.path().join("applications");
    fs::create_dir_all(&home).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&home, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let path = home.join(format!("{}.json", lib["sha256"].as_str().unwrap()));
    fs::write(path,json!({"format":"pcbcraft.applications/1","library_sha256":lib["sha256"],
    "items":[{"id":t["id"],"part_id":t["parts"][0]["part_id"].as_str().unwrap_or("TEST-R"),"title":t["title"],"revision":t["revision"],"template":t}]}).to_string()).unwrap();
}
fn apply(s: &mut DesignSession, kind: &str, mut p: Value) {
    let d = get(s);
    let r = call(s, "application.preview", p.clone());
    assert_eq!(d, get(s));
    assert_eq!(r["can_apply"], true, "{r}");
    p["expected_revision"] = d["revision"].clone();
    p["preview_key"] = r["preview_key"].clone();
    call(s, kind, p);
}
fn board(s: &mut DesignSession, t: &Value) {
    call(s, "document.new", json!({"kind":"sch"}));
    apply(
        s,
        "application.instantiate",
        json!({"template":t,"prefix":"A"}),
    );
    assert_eq!(call(s, "application.audit", json!({}))["status"], "PASS");
    call(s, "sheet.to_pcb", json!({"layer_count":2}));
    call(
        s,
        "board.outline",
        json!({"x":0,"y":0,"w":30_000_000,"h":30_000_000}),
    );
    apply(
        s,
        "application.layout",
        json!({"template":t,"prefix":"A","x":1_000_000,"y":-1_000_000,"rotation":90}),
    );
}
#[test]
fn requires_exact_approval_and_current_preview() {
    let (dir, mut session, template) = fixture();
    let req = json!({"template":template});
    assert_eq!(
        call(&mut session, "application.preview", req.clone())["status"],
        "HOLD"
    );
    install(&dir, &session, &template);
    call(&mut session, "document.new", json!({"kind":"sch"}));
    let d = get(&mut session);
    let mut q = req.clone();
    q["template"]["inputs"]["vin"]["default"] = json!(5);
    let r = call(&mut session, "application.preview", q.clone());
    assert_eq!(r["template_sha256"], parts::digest(&template));
    assert_eq!(r["approved"], true);
    assert_eq!(r["calculated"]["rt"], 10000.);
    q["template"]["parts"][0]["pins"]["3"] = json!("IN");
    assert_eq!(
        call(&mut session, "application.preview", q)["approved"],
        false
    );
    let missing = call(
        &mut session,
        "application.preview",
        json!({"template":template,"inputs":{"vin":4}}),
    );
    assert!(rows(&missing, "checks").any(|c| c["kind"] == "selection"));
    assert_eq!(missing["can_apply"], false);
    let invalid = json!({"template":template,"nets":{"IN":"S","GND":"S"}});
    assert!(session.request("application.preview", invalid).is_err());
    let mut stale = req.clone();
    stale["preview_key"] = r["preview_key"].clone();
    stale["expected_revision"] = d["revision"].clone();
    stale["prefix"] = json!("X");
    assert!(session.request("application.instantiate", stale).is_err());
    assert_eq!(get(&mut session), d);
    apply(&mut session, "application.instantiate", req);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(get(&mut session)["data"], d["data"]);
}

#[test]
fn route_audit_capture_and_undo_are_atomic() {
    let (dir, mut session, template) = fixture();
    install(&dir, &session, &template);
    board(&mut session, &template);
    let before = get(&mut session);
    let drc = call(&mut session, "board.drc", json!({}));
    assert!(
        rows(&drc, "diagnostics")
            .any(|v| v["code"] == "APPLICATION_RULE" && v["severity"] == "error")
    );
    let mut params = json!({"id":"divider","prefix":"A"});
    let r = call(&mut session, "application.route", params.clone());
    assert_eq!(r["can_apply"], true, "{r}");
    assert_eq!(get(&mut session), before);
    params["preview"] = json!(false);
    params["preview_key"] = r["preview_key"].clone();
    params["expected_revision"] = before["revision"].clone();
    call(&mut session, "application.route", params.clone());
    assert!(
        session
            .request("application.route", params.clone())
            .is_err()
    );
    let placed = get(&mut session);
    assert_eq!(placed["data"]["applications"][0]["rotation"], 90);
    assert!(
        rows(&placed["data"], "objects")
            .any(|obj| obj["type"] == "track" && obj["net"] == "AMID" && obj["width"] == 300_000)
    );
    let audit = call(&mut session, "application.audit", json!({}));
    assert_eq!(audit["status"], "PASS");
    let c = call(
        &mut session,
        "application.capture",
        json!({"id":"divider","prefix":"A"}),
    );
    assert_eq!(c, audit["items"][0]["candidate"]);
    assert_eq!(c["state"], "candidate");
    assert_eq!(
        c["metadata"]["capture"]["source_template_sha256"],
        parts::digest(&template)
    );
    assert!(rows(&c["metadata"]["capture"], "routes").next().is_some());
    let moved = call(
        &mut session,
        "application.preview",
        json!({"template":template,"prefix":"A","x":4_000_000}),
    );
    assert_eq!(moved["can_apply"], false);
    call(&mut session, "document.undo", json!({}));
    assert_eq!(get(&mut session)["data"], before["data"]);
    let mut data = before["data"].clone();
    data["applications"][0]["resolved"]["rules"] = json!([]);
    let mut issues = vec![];
    diagnostics(&data, &mut issues);
    assert_eq!(issues[0]["code"], "APPLICATION_BINDING");
}

#[test]
fn reference_replay_transforms_geometry_and_rejects_partial_imports() {
    let (dir, mut session, mut template) = fixture();
    let straight = |layer, x1, x2| json!({"net":"MID","layer":layer,"width_mm":0.3,"points_mm":[[x1,0],[x2,0]],"curve_deg":0});
    let via =
        |x| json!({"net":"MID","extent":"1-16","diameter_mm":0.6,"drill_mm":0.3,"xy_mm":[x,0]});
    template["metadata"] = json!({"import":{"kind":"eagle","unresolved":[],"routes":[straight(1,1.27,2.3),straight(16,2.3,3.7),straight(1,3.7,4.73)],"vias":[via(2.3),via(3.7)]}});
    install(&dir, &session, &template);
    board(&mut session, &template);
    let args = json!({"id":"divider","prefix":"A","mode":"reference"});
    let plan = call(&mut session, "application.route", args.clone());
    assert_eq!(plan["can_apply"], true, "{plan}");
    assert_eq!(plan["added"], json!({"tracks":3,"vias":2}));
    for kind in [
        "curve",
        "pour",
        "missing",
        "omitted",
        "wrong_layer",
        "external",
    ] {
        let mut unsupported = template.clone();
        let meta = &mut unsupported["metadata"]["import"];
        match kind {
            "curve" => meta["routes"][0]["curve_deg"] = json!(90),
            "pour" => meta["pours"] = json!([{"net":"MID"}]),
            "missing" => meta["vias"][0]["diameter_mm"] = Value::Null,
            "omitted" => meta["omitted_nets"] = json!(["MID"]),
            "wrong_layer" => meta["routes"][0]["layer"] = json!(2),
            _ => meta["routes"][0]["net"] = json!("UNKNOWN"),
        }
        let (home, mut trial, _) = fixture();
        install(&home, &trial, &unsupported);
        board(&mut trial, &unsupported);
        let before = get(&mut trial);
        let rejected = call(&mut trial, "application.route", args.clone());
        assert_eq!(rejected["can_apply"], false, "{kind}");
        assert_eq!(get(&mut trial), before);
    }
}

fn parallel_driver() -> Value {
    json!({
        "format": FORMAT, "id":"buffer", "title":"Buffer", "revision":1, "state":"reviewed",
        "inputs":{},"ports":["OUT"],
        "parts":[{"ref":"U1","role":"driver","part_id":"TEST-BUF","mpn":"TEST-BUF",
                  "pins":{"1":"OUT","2":"OUT"},"sch_mm":[0,0],"pcb_mm":[0,0,0]}],
        "metadata":{"output_groups":[["U1.1","U1.2"]]},
        "evidence":[{"url":"urn:test","label":"Buffer","page":1,"sha256":"a".repeat(64)}]
    })
}
fn driver_conflict(s: &mut DesignSession) -> bool {
    let erc = call(s, "sheet.erc", json!({}));
    rows(&erc, "diagnostics").any(|d| d["code"] == "DRIVER_CONFLICT")
}

#[test]
fn reviewed_parallel_outputs_share_one_driver_but_not_across_instances() {
    let (dir, mut s, _) = fixture();
    let t = parallel_driver();
    install(&dir, &s, &t);
    call(&mut s, "document.new", json!({"kind":"sch"}));
    let params = json!({"template":t,"prefix":"A","nets":{"OUT":"SHARED"}});
    apply(&mut s, "application.instantiate", params);
    let original = s.docs[0].file.data.clone();
    assert_eq!(
        original["applications"][0]["resolved"]["output_groups"],
        json!([["AU1.1", "AU1.2"]])
    );
    assert!(call(&mut s, "sheet.erc", json!({}))["valid"] == true);
    let dest = dir.path().join("erc.json");
    call(&mut s, "sheet.export", json!({"format":"erc","path":dest}));
    let exported: Value = serde_json::from_slice(&fs::read(dest).unwrap()).unwrap();
    assert_eq!(exported["valid"], true);

    // The document's own checksum is not proof that the catalog authorized a group.
    let entry = &mut s.docs[0].file.data["applications"][0];
    entry["resolved"]["output_groups"] = json!([["AU1.2", "AU1.1"]]);
    entry["resolved_sha256"] = json!(parts::digest(&entry["resolved"]));
    assert!(driver_conflict(&mut s));
    s.docs[0].file.data = original.clone();
    s.docs[0].file.data["applications"][0]["template"]["title"] = json!("changed");
    assert!(driver_conflict(&mut s));
    s.docs[0].file.data = original.clone();
    s.docs[0].file.data["objects"][0]["pins"][0]["name"] = json!("changed");
    assert!(driver_conflict(&mut s));
    s.docs[0].file.data = original.clone();
    let key = original["objects"][0]["model_key"].as_str().unwrap();
    s.docs[0].file.data["models"][key]["manifest"]["name"] = json!("changed");
    assert!(driver_conflict(&mut s));
    s.docs[0].file.data = original;
    apply(
        &mut s,
        "application.instantiate",
        json!({
            "template":t,"prefix":"B","nets":{"OUT":"SHARED"},"x":40_000_000
        }),
    );
    assert!(driver_conflict(&mut s));
    let erc = call(&mut s, "sheet.erc", json!({}));
    assert!(rows(&erc, "diagnostics").any(|d| d["message"] == "SHARED 有 2 个输出驱动"));
}

#[test]
fn parallel_groups_reject_untrusted_non_outputs_and_invalid_membership() {
    let (dir, mut s, divider) = fixture();
    let mut t = parallel_driver();
    let unapproved = call(&mut s, "application.preview", json!({"template":t}));
    assert_eq!(unapproved["approved"], false);
    assert!(unapproved.get("output_groups").is_none());
    let mut second = t["parts"][0].clone();
    second["ref"] = json!("U2");
    t["parts"].as_array_mut().unwrap().push(second);
    t["parts"][1]["pins"]["2"] = json!("OTHER");
    for bad in [
        json!([["U1.1"]]),
        json!([["U1.1", "U1.1"]]),
        json!([["U1.1", "U2.1"]]),
        json!([["U1.1", "U1.9"]]),
        json!([["U2.1", "U2.2"]]),
        json!([["U1.1", "U1.2"], ["U1.2", "U1.1"]]),
    ] {
        t["metadata"]["output_groups"] = bad;
        install(&dir, &s, &t);
        assert!(
            s.request("application.preview", json!({"template":t}))
                .is_err()
        );
    }
    let mut passive = divider;
    passive["parts"][1]["pins"]["1"] = json!("GND");
    passive["metadata"] = json!({"output_groups":[["R2.1","R2.2"]]});
    install(&dir, &s, &passive);
    assert!(
        s.request("application.preview", json!({"template":passive}))
            .is_err()
    );

    let mut old = parallel_driver();
    old.as_object_mut().unwrap().remove("metadata");
    install(&dir, &s, &old);
    call(&mut s, "document.new", json!({"kind":"sch"}));
    apply(&mut s, "application.instantiate", json!({"template":old}));
    assert!(
        s.docs[0].file.data["applications"][0]["resolved"]
            .get("output_groups")
            .is_none()
    );
    assert!(driver_conflict(&mut s));
}

#[test]
fn standalone_terminal_alias_requires_exact_catalog_model_and_pins() {
    let (dir, mut s, _) = fixture();
    let t = parallel_driver();
    install(&dir, &s, &t);
    call(&mut s, "document.new", json!({"kind":"sch"}));
    apply(
        &mut s,
        "application.instantiate",
        json!({"template":t,"prefix":"A","nets":{"OUT":"SHARED"}}),
    );
    s.docs[0]
        .file
        .data
        .as_object_mut()
        .unwrap()
        .remove("applications");
    assert!(driver_conflict(&mut s));
    let source = json!({"id":"buffer","ref":"U1","revision":1,"pins":["1","2"]});
    s.docs[0].file.data["objects"][0]["output_group_source"] = source;
    assert!(!driver_conflict(&mut s));
    let good = s.docs[0].file.data.clone();
    for (key, val) in [
        ("pins", json!(["1"])),
        ("ref", json!("U2")),
        ("revision", json!(2)),
        ("id", json!("other")),
    ] {
        s.docs[0].file.data = good.clone();
        s.docs[0].file.data["objects"][0]["output_group_source"][key] = val;
        assert!(driver_conflict(&mut s));
    }
    s.docs[0].file.data = good;
    s.docs[0].file.data["objects"][0]["pins"][0]["name"] = json!("different");
    assert!(driver_conflict(&mut s));
}
