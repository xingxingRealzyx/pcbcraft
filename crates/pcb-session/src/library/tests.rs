use super::{component, geometry, package, request, validation};
use crate::design::{read_design, write_design};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, tempdir};

struct Example {
    temp: TempDir,
    paths: Value,
}
impl Example {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        let paths = package::example(dir.path()).unwrap();
        Self { temp: dir, paths }
    }
    fn path(&self, key: &str) -> PathBuf {
        PathBuf::from(self.paths[key].as_str().unwrap())
    }
    fn dir(&self) -> &Path {
        self.temp.path()
    }
}
#[test]
fn example_matches_saved_centered_edit_geometry_and_curves() {
    let ex = Example::new();
    let file = ex.path("manifest_path");
    let b = component::load(&file).unwrap();
    assert_eq!(
        validation::report(&b)["complete"],
        true,
        "{}",
        validation::report(&b)
    );
    for (path, facet) in [("symbol_path", "symbol"), ("footprint_path", "land")] {
        let f = read_design(&ex.path(path)).unwrap();
        let loaded = geometry::source_bundle(&f.kind, &f.data, Some(&ex.path(path))).unwrap();
        assert_eq!(
            component::contents(&loaded, facet).unwrap(),
            component::contents(&b, facet).unwrap()
        );
        let p = &f.data["objects"][1];
        if facet == "land" {
            assert_eq!(p["x"], -2_700_000);
            assert_eq!(p["y"], 1_905_000);
            assert_eq!(f.data["objects"][0]["x"], 0);
        }
    }
    let query = |facet: &str, at: f64| {
        request(
            "component.sample",
            &json!({"manifest_path":file,"facet":facet,"at":at}),
            "",
            &Value::Null,
            None,
        )
        .unwrap()
        .value
    };
    let f = query("freq", 1_000_000.);
    assert_eq!(f["sample"]["units"]["magnitude_ohm"], "Ohm");
    assert!(
        (f["sample"]["values"]["magnitude_ohm"].as_f64().unwrap() - 20.963_740_544).abs() < 1e-6
    );
    let t = query("time", 0.2);
    assert_eq!(t["sample"]["values"]["out_v"], 5.);
    assert_eq!(t["sample"]["edge_policy"], "post_edge_last_record");
    assert_eq!(query("freq", 50.)["error"]["code"], "OUT_OF_RANGE");
}
#[test]
fn compiled_library_survives_removing_original_sources_and_recompiles_after_extraction() {
    let ex = Example::new();
    let file = ex.path("project_path");
    let p = read_design(&file).unwrap();
    let index = package::resolve(&p.data, Some(&file), &read_design)
        .unwrap()
        .index;
    assert_eq!(index["can_compile"], true, "{}", index["diagnostics"]);
    assert_eq!(index["components"][0]["ready_count"], 5);
    let out = ex.dir().join("timer.IntLib");
    let compile = || {
        request(
            "library.compile",
            &json!({"path":out}),
            "libpkg",
            &p.data,
            Some(&file),
        )
        .unwrap()
        .value
    };
    assert_eq!(compile()["path"], json!(out));
    assert_eq!(compile()["path"], json!(out));
    fs::remove_dir_all(ex.path("directory")).unwrap();
    let compiled = read_design(&out).unwrap();
    let step = request(
        "component.get",
        &json!({"facet":"body"}),
        "intlib",
        &compiled.data,
        Some(&out),
    )
    .unwrap()
    .value;
    assert!(
        step["step"]
            .as_str()
            .unwrap()
            .contains("MANIFOLD_SOLID_BREP")
    );
    let model = request(
        "component.sample",
        &json!({"facet":"freq","at":1000}),
        "intlib",
        &compiled.data,
        Some(&out),
    )
    .unwrap()
    .value;
    assert_eq!(model["complete"], true);
    let extract = package::extract(&compiled.data, ex.dir()).unwrap();
    assert!(package::extract(&compiled.data, ex.dir()).is_err());
    let extracted = PathBuf::from(extract["project_path"].as_str().unwrap());
    let restored = read_design(&extracted).unwrap();
    assert_eq!(
        package::resolve(&restored.data, Some(&extracted), &read_design)
            .unwrap()
            .index["can_compile"],
        true
    );
    assert_eq!(
        fs::read_to_string(extracted.parent().unwrap().join("resources/SOIC-8.step")).unwrap(),
        step["step"].as_str().unwrap()
    );
}
#[test]
fn broken_mapping_or_missing_source_cannot_replace_a_good_build() {
    let ex = Example::new();
    let file = ex.path("project_path");
    let mut p = read_design(&file).unwrap();
    let out = ex.dir().join("test.IntLib");
    let compile = |d: &Value| {
        request(
            "library.compile",
            &json!({"path":out}),
            "libpkg",
            d,
            Some(&file),
        )
        .unwrap()
        .value
    };
    assert_eq!(compile(&p.data)["can_compile"], true);
    let good = fs::read(&out).unwrap();
    p.data["mappings"][0]["mapping"][0]["land_pad"] = json!("19");
    let broken = compile(&p.data);
    assert!(
        broken["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "PIN_PAD_MAPPING")
    );
    assert!(broken["path"].is_null());
    assert_eq!(fs::read(&out).unwrap(), good);
    let fixed = request(
        "library.map",
        &json!({"symbol":"NE555","footprint":"SOIC-8_3.9x4.9_P1.27"}),
        "libpkg",
        &p.data,
        Some(&file),
    )
    .unwrap()
    .updated_data
    .unwrap();
    assert_eq!(compile(&fixed)["can_compile"], true);
    fs::remove_file(ex.path("symbol_path")).unwrap();
    let missing = compile(&fixed);
    assert!(
        missing["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "SOURCE_UNAVAILABLE")
    );
    assert!(missing["path"].is_null());
}
#[test]
fn binding_and_component_validation_distinguish_missing_tampered_and_incomplete() {
    let ex = Example::new();
    let manifest = ex.path("manifest_path");
    let f = read_design(&ex.path("symbol_path")).unwrap();
    let detached = request(
        "component.unbind",
        &json!({"facet":"freq"}),
        "schlib",
        &f.data,
        None,
    )
    .unwrap()
    .updated_data
    .unwrap();
    assert_eq!(
        request("component.validate", &json!({}), "schlib", &detached, None)
            .unwrap()
            .value["ready_count"],
        4
    );
    let restored = request(
        "component.bind",
        &json!({"manifest_path":manifest}),
        "schlib",
        &detached,
        None,
    )
    .unwrap()
    .updated_data
    .unwrap();
    assert_eq!(
        request("component.validate", &json!({}), "schlib", &restored, None)
            .unwrap()
            .value["ready_count"],
        5
    );
    let freq = ex.path("directory").join("resources/NE555-zout.csv");
    fs::write(&freq, "altered").unwrap();
    let validate = || {
        request(
            "component.validate",
            &json!({"manifest_path":manifest}),
            "",
            &Value::Null,
            None,
        )
        .unwrap()
        .value
    };
    assert!(
        validate()["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "HASH_MISMATCH")
    );
    fs::remove_file(&freq).unwrap();
    assert!(
        validate()["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "RESOURCE_UNREADABLE")
    );
    let mut m: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    m["facets"]["freq"]["source"]["path"] = json!("../escape.csv");
    fs::write(&manifest, serde_json::to_vec(&m).unwrap()).unwrap();
    assert!(component::load(&manifest).is_err());
    let file = ex.path("symbol_path");
    let old = fs::read(&file).unwrap();
    write_design(&file, "schlib", "NE555", &detached, Some(&old)).unwrap();
    let pkg = ex.path("project_path");
    let index = package::resolve(&read_design(&pkg).unwrap().data, Some(&pkg), &read_design)
        .unwrap()
        .index;
    assert_eq!(index["can_compile"], true);
    assert_eq!(index["components"][0]["complete"], false);
    assert!(
        index["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "FACET_MISSING" && d["severity"] == "warning")
    );
}

#[test]
fn new_package_adds_saved_libraries_maps_ports_and_detects_changed_compiled_models() {
    let ex = Example::new();
    let project = ex.dir().join("Assembly.LibPkg");
    let mut data = json!({"objects":[],"sources":[]});
    for path in ["symbol_path", "footprint_path"] {
        let edit = request(
            "library.add_source",
            &json!({"path":ex.path(path)}),
            "libpkg",
            &data,
            Some(&project),
        )
        .unwrap();
        data = edit.updated_data.unwrap();
    }
    assert!(!Path::new(data["sources"][0]["path"].as_str().unwrap()).is_absolute());
    let added_again = request(
        "library.add_source",
        &json!({"path":ex.path("symbol_path")}),
        "libpkg",
        &data,
        Some(&project),
    );
    assert!(added_again.is_err());
    let edit = request(
        "library.map",
        &json!({"symbol":"NE555","footprint":"SOIC-8_3.9x4.9_P1.27"}),
        "libpkg",
        &data,
        Some(&project),
    )
    .unwrap();
    assert_eq!(
        edit.value["mappings"][0]["mapping"]
            .as_array()
            .unwrap()
            .len(),
        8
    );
    let out = ex.dir().join("Assembly.IntLib");
    let data = edit.updated_data.unwrap();
    super::package::handle(
        "library.compile",
        &json!({"path":out}),
        &data,
        Some(&project),
        &read_design,
    )
    .unwrap();
    let mut compiled = read_design(&out).unwrap();
    compiled.data["bundles"][0]["resources"]["resources/NE555-zout.csv"] =
        json!("unexpected bytes");
    let result = request(
        "library.inspect",
        &json!({}),
        "intlib",
        &compiled.data,
        None,
    )
    .unwrap()
    .value;
    assert_eq!(result["can_compile"], false);
    assert!(
        result["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "HASH_MISMATCH")
    );
    assert!(package::extract(&compiled.data, ex.dir()).is_err());
    let symbol = data["sources"][0]["path"].clone();
    let removed = request(
        "library.remove_source",
        &json!({"path":symbol}),
        "libpkg",
        &data,
        Some(&project),
    )
    .unwrap();
    assert_eq!(removed.value["can_compile"], false);
}
#[test]
fn placed_instance_queries_follow_the_model_key_and_step_lookup_uses_preceding_sample() {
    let ex = Example::new();
    let bundle = component::load(&ex.path("manifest_path")).unwrap();
    let data = json!({"objects":[{"id":"slot-7","model_key":"timer"}],"models":{"timer":bundle}});
    for kind in ["sch", "pcb"] {
        let r = request(
            "component.sample",
            &json!({"instance_id":"slot-7","facet":"time","at":0.19}),
            kind,
            &data,
            None,
        )
        .unwrap()
        .value;
        assert_eq!(r["complete"], true);
        assert_eq!(r["sample"]["match"], "preceding_step");
        assert_eq!(r["sample"]["values"]["out_v"], 0.);
        assert!(
            request(
                "component.get",
                &json!({"instance_id":"unknown"}),
                kind,
                &data,
                None
            )
            .is_err()
        );
    }
}
fn edited_assets(
    sess: &mut crate::design::DesignSession,
    file: &Path,
    asset_name: &str,
    objects: &Value,
) {
    sess.request("document.open", json!({"path":file})).unwrap();
    let old = sess.request("library.assets", json!({})).unwrap()["active_id"].clone();
    let new = sess
        .request("library.asset_add", json!({"name":"Draft"}))
        .unwrap()["active_id"]
        .clone();
    sess.request("object.add_many", json!({"objects":objects}))
        .unwrap();
    sess.request(
        "library.asset_rename",
        json!({"asset_id":new,"new_name":asset_name}),
    )
    .unwrap();
    sess.request("library.asset_select", json!({"asset_id":old}))
        .unwrap();
    assert_eq!(
        sess.request("object.list", json!({})).unwrap()["objects"]
            .as_array()
            .unwrap()
            .len(),
        9
    );
    sess.request("library.asset_remove", json!({"asset_id":new}))
        .unwrap();
    assert_eq!(
        sess.request("library.assets", json!({})).unwrap()["assets"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    sess.request("document.undo", json!({})).unwrap();
    sess.request("library.asset_select", json!({"asset_id":new}))
        .unwrap();
    assert_eq!(
        sess.request("object.list", json!({})).unwrap()["objects"],
        *objects
    );
    sess.request("document.save", json!({})).unwrap();
    sess.request("document.close", json!({})).unwrap();
}
#[test]
fn multiple_assets_share_a_saved_source_and_survive_package_extraction() {
    let ex = Example::new();
    let mut session = crate::design::DesignSession::default();
    let pins = json!([
        {"id":"body","type":"body","x":0,"y":0,"w":2_000_000,"h":2_000_000},
        {"id":"one","type":"pin","name":"SIG","number":"1","x":-2_000_000,"y":0,"x2":-1_000_000,"y2":0}
    ]);
    let pads = json!([
        {"id":"pad","type":"pad","name":"1","number":"P","x":0,"y":0,"w":1_000_000,"h":1_000_000}
    ]);
    edited_assets(&mut session, &ex.path("symbol_path"), "Probe", &pins);
    edited_assets(&mut session, &ex.path("footprint_path"), "ProbeLand", &pads);
    session
        .request("document.open", json!({"path":ex.path("project_path")}))
        .unwrap();
    let indexed = session.request("library.inspect", json!({})).unwrap();
    assert_eq!(indexed["sources"].as_array().unwrap().len(), 2);
    assert_eq!(indexed["symbols"].as_array().unwrap().len(), 2);
    assert_eq!(indexed["footprints"].as_array().unwrap().len(), 2);
    assert_eq!(indexed["can_compile"], false);
    let map=session.request("library.map",json!({"symbol":"Probe","footprint":"ProbeLand","mapping":[{"symbol_pin":"1","land_pad":"P"}]})).unwrap();
    assert_eq!(map["can_compile"], true, "{}", map["diagnostics"]);
    let dest = ex.dir().join("Parts.IntLib");
    let compiled = session
        .request("library.compile", json!({"path":dest}))
        .unwrap();
    assert_eq!(compiled["components"].as_array().unwrap().len(), 2);
    session
        .request("document.open", json!({"path":dest}))
        .unwrap();
    let geo = session
        .request(
            "component.get",
            json!({"component_id":"Probe","facet":"land"}),
        )
        .unwrap();
    assert_eq!(geo["geometry"]["pads"][0]["id"], "P");
    let copied = session
        .request("library.extract", json!({"path":ex.dir()}))
        .unwrap();
    session
        .request("document.open", json!({"path":copied["project_path"]}))
        .unwrap();
    let rebuilt = session
        .request(
            "library.compile",
            json!({"path":ex.dir().join("Rebuilt.IntLib")}),
        )
        .unwrap();
    assert_eq!(rebuilt["can_compile"], true);
    assert_eq!(rebuilt["components"], compiled["components"]);
}

fn assert_extracted_workspace_edits(
    session: &mut crate::design::DesignSession,
    destination: &Path,
) {
    let extracted = session
        .request("library.extract", json!({"path":destination}))
        .unwrap();
    let restored = Path::new(extracted["directory"].as_str().unwrap());
    assert_eq!(
        read_design(&restored.join("Timers.SchLib")).unwrap().data["objects"][1]["name"],
        "Ground_current"
    );
    assert_eq!(
        read_design(&restored.join("SOIC.PcbLib")).unwrap().data["objects"][1]["w"],
        2_250_000
    );
}

#[test]
fn package_build_reads_dirty_symbol_and_footprint_without_saving_source_files() {
    let ex = Example::new();
    let mut session = crate::design::DesignSession::default();
    let sym_path = ex.path("symbol_path");
    let land_path = ex.path("footprint_path");
    let symbol_bytes = fs::read(&sym_path).unwrap();
    let land_bytes = fs::read(&land_path).unwrap();
    let mut open = |path: &Path| {
        session
            .request("document.open", json!({"path":path}))
            .unwrap()["active"]
            .clone()
    };
    let symbol = open(&sym_path);
    let land = open(&land_path);
    let project = open(&ex.path("project_path"));
    session
        .request(
            "object.update",
            json!({"document_id":symbol,"id":"pin-1","changes":{"name":"Ground_current"}}),
        )
        .unwrap();
    session
        .request(
            "object.update",
            json!({"document_id":land,"id":"pad-1","changes":{"w":2_250_000}}),
        )
        .unwrap();
    let index = session
        .request("library.inspect", json!({"document_id":project}))
        .unwrap();
    assert_eq!(index["symbols"][0]["pins"][0]["name"], "Ground_current");
    let model = session
        .request(
            "component.get",
            json!({"document_id":project,"facet":"land"}),
        )
        .unwrap();
    assert_eq!(model["geometry"]["pads"][0]["size_mm"][0], 2.25);
    let out = ex.dir().join("Live.IntLib");
    assert_eq!(
        session
            .request("library.compile", json!({"document_id":project,"path":out}))
            .unwrap()["path"],
        json!(out)
    );
    session
        .request("document.open", json!({"path":out}))
        .unwrap();
    let surface = session
        .request("component.get", json!({"facet":"symbol"}))
        .unwrap();
    assert_eq!(surface["geometry"]["pins"][0]["name"], "Ground_current");
    let footprint = session
        .request("component.get", json!({"facet":"land"}))
        .unwrap();
    assert_eq!(footprint["geometry"]["pads"][0]["size_mm"][0], 2.25);
    assert_extracted_workspace_edits(&mut session, ex.dir());

    // An invalid unsaved edit must stop a rebuild just as a saved invalid edit would.
    let good = fs::read(&out).unwrap();
    session
        .request(
            "object.update",
            json!({"document_id":symbol,"id":"pin-1","changes":{"number":"unknown"}}),
        )
        .unwrap();
    let validation = session
        .request("document.validate", json!({"document_id":project}))
        .unwrap();
    assert_eq!(validation["valid"], false);
    let fail = session
        .request("library.compile", json!({"document_id":project,"path":out}))
        .unwrap();
    assert!(fail["path"].is_null());
    assert!(
        fail["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "PIN_PAD_MAPPING")
    );
    assert_eq!(fs::read(&out).unwrap(), good);
    assert_eq!(fs::read(&sym_path).unwrap(), symbol_bytes);
    assert_eq!(fs::read(&land_path).unwrap(), land_bytes);
    for id in [symbol, land] {
        assert_eq!(
            session
                .request("document.get", json!({"document_id":id}))
                .unwrap()["dirty"],
            true
        );
    }
}
