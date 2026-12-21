use super::{Loaded, digest, load};
use crate::design::parts::{builder, native};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const SYMBOL: &str = r#"["DOCTYPE","SYMBOL","1.1"]
["HEAD",{"symbolType":2}]
["PART","Port.1",{"BBOX":[-10,10,10,-10]}]
["PIN","pin",1,1,-20,0,10,0,null,0,0]
["ATTR","name","pin","NAME","A"]
["ATTR","id","pin","NUMBER","1"]
"#;
const LAND: &str = r#"["DOCTYPE","FOOTPRINT","1.8"]
["LAYER",1,"TOP"]
["CANVAS",0,0,"mm"]
["PAD","a",0,"",1,"1",0,0,0,null,["RECT",40,40,0],[],0,0,0,1,0,null,null,null,null,0]
"#;

fn zip(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    writer
        .add_directory("SYMBOL/", SimpleFileOptions::default())
        .unwrap();
    for (name, data) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(data.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn args(file: &Path, raw: &[u8]) -> Value {
    fs::write(file, raw).unwrap();
    json!({"format":"easyeda","symbol_path":file,"part_id":"Lab"})
}

fn manifest() -> Value {
    json!({
        "devices":{"dev":{"title":"lab","display_title":"Lab Port","symbol":{"uuid":"S"},"footprint":{"uuid":"F"},
            "attributes":{"Symbol":"S","Footprint":"F","3D Model":"ignored"}}},
        "symbols":{"S":{"docType":2}},
        "footprints":{"F":{"docType":4}}
    })
}

fn pair(device: &str) -> Vec<u8> {
    zip(&[
        ("SYMBOL/S.esym", SYMBOL),
        ("FOOTPRINT/F.efoo", LAND),
        ("device.json", device),
    ])
}

#[test]
fn device_archive_survives_native_part_and_library_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("input.ELIBZ");
    let raw = pair(&manifest().to_string());
    let mut spec = args(&file, &raw);
    let mut p = spec.clone();
    p["preview"] = json!(true);
    let preview = builder::preview(&p).unwrap();
    assert_eq!(preview["name"], "Lab Port");
    assert_eq!(preview["origin"]["source_format"], "easyeda-pro");
    assert_eq!(
        preview["origin"]["facets"]["symbol"]["member_path"],
        "SYMBOL/S.esym"
    );
    spec["expected_model_key"] = preview["model_key"].clone();
    let single = dir.path().join("Lab.PcbPart");
    let library = dir.path().join("Lab.IntLib");
    let build = json!({"library_id":"Test","items":[spec],"path":single});
    let mut altered = manifest();
    altered["devices"]["dev"]["title"] = json!("other");
    fs::write(&file, pair(&altered.to_string())).unwrap();
    assert!(builder::build(&build).is_err());
    assert!(!single.exists());
    fs::write(&file, &raw).unwrap();
    builder::build(&build).unwrap();
    fs::remove_file(&file).unwrap();
    builder::build(&json!({"library_id":"Test","items":[{"format":"pcbcraft","path":single,"part_id":"Lab"}],"path":library})).unwrap();
    fs::remove_file(single).unwrap();
    let reread =
        native::load(&json!({"format":"pcbcraft","path":library,"part_id":"Lab"})).unwrap();
    native::validate(&reread, "Lab").unwrap();
    let origin = &reread["manifest"]["part"]["origin"]["previous"];
    assert_eq!(origin["format"], "easyeda-pro");
    for (key, path, content) in [
        ("symbol", "SYMBOL/S.esym", SYMBOL),
        ("land", "FOOTPRINT/F.efoo", LAND),
    ] {
        let meta = &origin["inputs"][key];
        assert_eq!(meta["device_id"], "dev");
        assert_eq!(meta["source_file"], "input.ELIBZ");
        assert_eq!(meta["source_sha256"], digest(&raw));
        assert_eq!(meta["member_path"], path);
        assert_eq!(meta["member_sha256"], digest(content.as_bytes()));
    }
}

#[test]
fn multi_device_selection_uses_the_device_relationship_not_member_order() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Library.elibz");
    let mut model = manifest();
    model["footprints"]["other"] = json!({});
    model["devices"]["a"] = json!({"title":"Alt","attributes":{"Symbol":"S","Footprint":"other"}});
    let packed = |m: &Value| {
        zip(&[
            ("SYMBOL/S.esym", SYMBOL),
            ("FOOTPRINT/F.efoo", LAND),
            ("device.json", &m.to_string()),
            ("FOOTPRINT/other.efoo", &LAND.replace("40,40", "60,30")),
        ])
    };
    let mut params = args(&file, &packed(&model));
    let Loaded::Names(names) = load(&params).unwrap() else {
        panic!()
    };
    assert_eq!(names, ["Alt", "Lab Port"]);
    assert!(builder::candidate(&params).is_err());
    params["symbol_name"] = json!("unknown");
    assert!(load(&params).is_err());
    params["symbol_name"] = json!("Alt");
    let Loaded::Part(part) = load(&params).unwrap() else {
        panic!()
    };
    assert_eq!(part.name, "Alt");
    assert_eq!(
        part.origin.unwrap()["inputs"]["land"]["member_path"],
        "FOOTPRINT/other.efoo"
    );
    model["devices"]["a"]["title"] = json!("Lab Port");
    let mut params = args(&file, &packed(&model));
    let Loaded::Names(names) = load(&params).unwrap() else {
        panic!()
    };
    assert_eq!(names, ["a", "dev"]);
    params["symbol_name"] = json!("Lab Port");
    assert!(load(&params).is_err());
    params["symbol_name"] = json!("dev");
    assert!(matches!(load(&params), Ok(Loaded::Part(_))));
}

#[test]
fn only_one_pair_can_be_combined_without_a_manifest() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("one.elibz");
    let mut params = args(&file, &zip(&[("one.esym", SYMBOL), ("part.efoo", LAND)]));
    params.as_object_mut().unwrap().remove("format");
    let part = builder::candidate(&params).unwrap();
    assert!(
        part["manifest"]["part"]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v.as_str().unwrap().contains("缺少 device.json"))
    );
    params["footprint_path"] = json!("other.efoo");
    assert!(load(&params).is_err());
    for other in [
        "other.efoo",
        "other.esym",
        "A/one.esym",
        "ONE.esym",
        "project.json",
        "../unrelated",
        "a/../x",
        "C:/bad",
        "/abs",
        "a\\x",
    ] {
        let raw = zip(&[("one.esym", SYMBOL), ("part.efoo", LAND), (other, "unused")]);
        assert!(load(&args(&file, &raw)).is_err(), "{other}");
    }
}

#[test]
fn invalid_directory_or_manifest_does_not_fall_back_to_one_pair() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.elibz");
    for doc in [
        "{}",
        r#"{"devices":{"d":{"attributes":{"Symbol":"S","Footprint":"F"},"symbol":{"uuid":"other"}}}}"#,
        r#"{"devices":{"d":{"attributes":{"Symbol":"S","Footprint":"F"}},"d":{"attributes":{"Symbol":"S","Footprint":"F"}}}}"#,
        r#"{"devices":{"d":{"attributes":{"Symbol":"S","Symbol":"S","Footprint":"F"}}}}"#,
        r#"{"devices":{"d":{"attributes":{"Symbol":"S","Footprint":"missing"}}}}"#,
    ] {
        assert!(load(&args(&file, &pair(doc))).is_err(), "{doc}");
    }
    let source = pair(&manifest().to_string());
    let header = source.windows(4).position(|r| r == b"PK\x01\x02").unwrap();
    let mut changed = source.clone();
    changed[header + 24..header + 28].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(load(&args(&file, &changed)).is_err());
    let mut zip = super::open(&source).unwrap();
    let symbol = zip.by_name("SYMBOL/S.esym").unwrap();
    let offset = usize::try_from(symbol.central_header_start()).unwrap();
    let local = usize::try_from(symbol.header_start()).unwrap();
    for at in [offset + 16, offset + 24, local + 30] {
        let mut changed = source.clone();
        changed[at] ^= 1;
        assert!(load(&args(&file, &changed)).is_err());
    }
}

#[test]
fn reject_symlinks_and_exact_duplicates_even_when_the_zip_index_hides_them() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.elibz");
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    writer.start_file("s.esym", options).unwrap();
    writer.write_all(SYMBOL.as_bytes()).unwrap();
    writer.start_file("f.efoo", options).unwrap();
    writer.write_all(LAND.as_bytes()).unwrap();
    writer.add_symlink("extra", "s.esym", options).unwrap();
    let raw = writer.finish().unwrap().into_inner();
    assert!(load(&args(&file, &raw)).is_err());

    let mut raw = zip(&[("a.esym", SYMBOL), ("b.esym", SYMBOL), ("f.efoo", LAND)]);
    for offset in 0..raw.len() - 6 {
        if &raw[offset..offset + 6] == b"b.esym" {
            raw[offset] = b'a';
        }
    }
    assert!(super::open(&raw).is_err());
}
