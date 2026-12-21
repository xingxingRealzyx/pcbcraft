//! Rebuild the open release with native symbol, package and sealing primitives.
//! This code runs only in tests. The product uses the immutable `IntLib` bytes.
use super::{Part, Value, catalog, json, managed, mapping, origin};
use crate::design::DesignFile;
use serde::Deserialize;
use std::{fs, path::PathBuf};

const INPUT: &[u8] = include_bytes!("../../../../../library/open/recipe.json");
const NAME: &str = "OpenBasics";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    revision: u64,
    chips: Vec<Chip>,
    resistors: Vec<String>,
    capacitors: Vec<String>,
    inductors: Vec<String>,
    headers: Headers,
    test_pad_diameters_mm: Vec<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Chip {
    size: String,
    body_mm: [f64; 2],
    pad_mm: [f64; 2],
    pitch_mm: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Headers {
    pitch_mm: f64,
    pad_mm: f64,
    drill_mm: f64,
    rows_by_columns: Vec<[u32; 2]>,
}

fn seal(mut part: Part, recipe: &Recipe, category: &str) -> Value {
    let mut claim = origin::declaration(&json!({"origin":{
        "kind":"generated","library_id":NAME,"revision":recipe.revision.to_string(),
        "category":category,
        "evidence":"PCBCraft library/open/recipe.json · GPL-3.0-only",
        "notes":"通用自研尺寸，未绑定订货号。请按实际器件复核焊盘与极性。"
    }}))
    .unwrap();
    for facet in ["symbol", "land"] {
        let input = &mut claim["inputs"][facet];
        input["source_file"] = json!("recipe.json");
        input["source_sha256"] = json!(managed::sha(INPUT));
    }
    if part.prefix == "D" {
        claim["assembly"] = json!({"polarity_pad":"1"});
    }
    if part.prefix == "TP" {
        claim["assembly"] = json!({"mount":"exclude"});
    }
    part.origin = Some(claim);
    part.seal(&mapping(&part, None).unwrap()).unwrap()
}

fn chip_components(recipe: &Recipe) -> Vec<Value> {
    use catalog::{land, pin, smd, symbol};
    let mut out = Vec::new();
    for chip in &recipe.chips {
        let size = &chip.size;
        let [w, h] = chip.pad_mm;
        let x = chip.pitch_mm / 2.;
        let leds = ["LED".to_string()];
        for (prefix, kind, label, category, values) in [
            (
                "R",
                "resistor",
                "电阻",
                "无源器件/贴片电阻",
                recipe.resistors.as_slice(),
            ),
            (
                "C",
                "capacitor",
                "电容",
                "无源器件/贴片电容",
                &recipe.capacitors,
            ),
            (
                "L",
                "inductor",
                "电感",
                "无源器件/贴片电感",
                &recipe.inductors,
            ),
            ("D", "led", "发光二极管", "光电器件/贴片LED", &leds),
        ] {
            let led = kind == "led";
            let names = if led { ["K", "A"] } else { ["1", "2"] };
            for value in values {
                let package = format!("{}_{size}", if led { "LED" } else { prefix });
                let id = if led {
                    format!("{package}_K1")
                } else {
                    format!("{package}_{}", value.to_ascii_uppercase().replace('.', "P"))
                };
                let part = Part {
                    name: format!("{label} {kind} · {value} · {size}"),
                    prefix: prefix.into(),
                    value: value.clone(),
                    symbol: symbol(
                        &id,
                        kind,
                        vec![pin(1, names[0], "passive"), pin(2, names[1], "passive")],
                    ),
                    land: land(
                        &package,
                        chip.body_mm,
                        vec![smd(1, -x, 0., w, h), smd(2, x, 0., w, h)],
                    ),
                    notes: if led {
                        vec!["1 = K (cathode), 2 = A (anode)".into()]
                    } else {
                        vec![]
                    },
                    id,
                    origin: None,
                };
                out.push(seal(part, recipe, &format!("{category}/{size}")));
            }
        }
    }
    out
}

fn components(recipe: &Recipe) -> Vec<Value> {
    use catalog::{land, pin, smd, symbol};
    let mut out = chip_components(recipe);
    let h = &recipe.headers;
    for &[rows, cols] in &h.rows_by_columns {
        let id = format!("HEADER_{rows}x{cols:02}_P254");
        let mut pins = Vec::new();
        let mut pads = Vec::new();
        // Top view, +Y up. Column-major numbering, 1 at top left.
        for x in 0..cols {
            for y in 0..rows {
                let n = x * rows + y + 1;
                pins.push(pin(n, &n.to_string(), "passive"));
                let dx = (f64::from(x) - f64::from(cols - 1) * 0.5) * h.pitch_mm;
                let dy = (f64::from(rows - 1) * 0.5 - f64::from(y)) * h.pitch_mm;
                let mut pad = smd(n, dx, dy, h.pad_mm, h.pad_mm);
                pad["mount"] = json!("thru_hole");
                pad["drill_mm"] = json!(h.drill_mm);
                pad["paste"] = json!(false);
                if n != 1 {
                    pad["shape"] = json!("circle");
                }
                pads.push(pad);
            }
        }
        let part = Part {
            name: format!("排针 Pin header {rows}×{cols} · 2.54 mm"),
            prefix: "J".into(),
            value: format!("{rows}x{cols}"),
            symbol: symbol(&id, "connector", pins),
            land: land(
                &id,
                [f64::from(cols) * h.pitch_mm, f64::from(rows) * h.pitch_mm],
                pads,
            ),
            notes: vec!["顶视图从左上角 1 脚开始，逐列向下编号。".into()],
            id,
            origin: None,
        };
        out.push(seal(part, recipe, "连接器/直插排针/2.54mm"));
    }
    for &d in &recipe.test_pad_diameters_mm {
        let id = format!("TP_{:.0}UM", d * 1000.);
        let mut pad = smd(1, 0., 0., d, d);
        pad["shape"] = json!("circle");
        pad["paste"] = json!(false);
        let part = Part {
            name: format!("测试点 Test point · {d} mm"),
            prefix: "TP".into(),
            value: "TP".into(),
            symbol: symbol(&id, "testpoint", vec![pin(1, "TP", "passive")]),
            land: land(&id, [d, d], vec![pad]),
            notes: vec!["仅露铜，不开钢网。".into()],
            id,
            origin: None,
        };
        out.push(seal(part, recipe, "测试与调试/表贴测试点"));
    }
    out
}

#[test]
fn open_library_is_reproducible() {
    let recipe: Recipe = serde_json::from_slice(INPUT).unwrap();
    let bundles = components(&recipe);
    let data = json!({"objects":[],"format":"pcbcraft.integrated-library/1","index":{},
                    "bundles":bundles,"project":{"name":NAME}});
    managed::validation(&data).unwrap();
    let file = DesignFile::new("intlib", "PCBCraft.IntLib".into(), data);
    file.check().unwrap();
    let mut bytes = serde_json::to_vec(&file).unwrap();
    bytes.push(b'\n');
    let mut manifest = serde_json::to_vec_pretty(&json!({"format":"pcbcraft.library-release/1",
            "revision":recipe.revision,"file":"PCBCraft.IntLib","sha256":managed::sha(&bytes)}))
    .unwrap();
    manifest.push(b'\n');
    let release = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../library/open");
    for (name, contents) in [("PCBCraft.IntLib", bytes), ("manifest.json", manifest)] {
        if let Some(dir) = std::env::var_os("PCBCRAFT_OPEN_OUTPUT") {
            let path = PathBuf::from(dir).join(name);
            std::io::Write::write_all(&mut fs::File::create_new(path).unwrap(), &contents).unwrap();
        } else {
            assert_eq!(
                managed::sha(&contents),
                managed::sha(&fs::read(release.join(name)).unwrap()),
                "{name} changed"
            );
        }
    }
}

// Check the actual release in micrometres, independently from the floating
// point placement formula. These are project conventions, not vendor limits.
fn um(value: &Value) -> i64 {
    let n = value.as_f64().unwrap() * 1000.;
    assert!((n - n.round()).abs() < 1e-6);
    n.round() as i64
}

fn pair(v: &Value) -> [i64; 2] {
    [um(&v[0]), um(&v[1])]
}

fn check_header(id: &str, pads: &[Value]) {
    let (rows, columns) = id
        .strip_prefix("HEADER_")
        .unwrap()
        .strip_suffix("_P254")
        .unwrap()
        .split_once('x')
        .unwrap();
    let rows = rows.parse::<i64>().unwrap();
    let columns = columns.parse::<i64>().unwrap();
    assert!(matches!(rows, 1 | 2));
    assert_eq!(pads.len(), (rows * columns) as usize);
    for (index, pad) in pads.iter().enumerate() {
        let i = i64::try_from(index).unwrap();
        let x = 2540 * (i / rows) - 1270 * (columns - 1);
        let y = 1270 * (rows - 1) - 2540 * (i % rows);
        assert_eq!(pair(&pad["xy_mm"]), [x, y]);
        assert_eq!(pad["mount"], "thru_hole");
        assert_eq!(pad["shape"], if index == 0 { "rect" } else { "circle" });
        assert_eq!(pair(&pad["size_mm"]), [1700, 1700]);
        assert_eq!(um(&pad["drill_mm"]), 1000);
        assert_eq!(pad["paste"], false);
    }
}

fn check_chip(land: &Value, pads: &[Value]) {
    let [left, right] = pads else {
        panic!("expected two pads")
    };
    let [w, h] = pair(&left["size_mm"]);
    let [x, y] = pair(&right["xy_mm"]);
    assert_eq!(y, 0);
    assert_eq!(pair(&left["xy_mm"]), [-x, 0]);
    assert_eq!(pair(&right["size_mm"]), [w, h]);
    let [body_w, body_h] = pair(&land["outline_size_mm"]);
    let gap = 2 * x - w;
    assert!(gap >= 400 && gap < body_w);
    assert!(2 * x + w > body_w && h >= body_h);
    for pad in pads {
        assert_eq!(pad["shape"], "rect");
        assert_eq!(pad["mount"], "smd");
        assert_ne!(pad["paste"], false);
    }
}

#[test]
fn release_geometry_polarity_and_sources_follow_open_conventions() {
    let bytes = include_bytes!("../../../../../library/open/PCBCraft.IntLib");
    let file: Value = serde_json::from_slice(bytes).unwrap();
    let digest = managed::sha(INPUT);
    for bundle in file["data"]["bundles"].as_array().unwrap() {
        let manifest = &bundle["manifest"];
        let part = &manifest["part"];
        let origin = &part["origin"];
        let id = manifest["id"].as_str().unwrap();
        assert_eq!(origin["kind"], "generated");
        assert_eq!(origin["library_id"], NAME);
        for key in ["manufacturer", "mpn", "lcsc", "review"] {
            assert!(origin.get(key).is_none());
        }
        for facet in ["symbol", "land"] {
            assert_eq!(origin["inputs"][facet]["source_sha256"], digest);
        }
        let resource = |name: &str| {
            serde_json::from_str::<Value>(bundle["resources"][name].as_str().unwrap()).unwrap()
        };
        let symbol = resource("resources/symbol.json");
        let land = resource("resources/footprint.json");
        let pads = land["pads"].as_array().unwrap();
        let pins = symbol["pins"].as_array().unwrap();
        let pairs = manifest["facets"]["land"]["pin_pad_map"]
            .as_array()
            .unwrap();
        assert_eq!(land["pin1_pad"], "1");
        assert_eq!(pins.len(), pads.len());
        assert_eq!(pairs.len(), pads.len());
        for (index, pad) in pads.iter().enumerate() {
            let n = (index + 1).to_string();
            assert_eq!(pins[index]["id"], n);
            assert_eq!(pins[index]["electrical_type"], "passive");
            assert_eq!(pad["id"], n);
            assert_eq!(pad["layer"], "top_copper");
            assert!(
                pairs
                    .iter()
                    .any(|p| p["symbol_pin"] == n && p["land_pad"] == n)
            );
        }
        match part["prefix"].as_str().unwrap() {
            "J" => check_header(id, pads),
            "TP" => {
                let diameter = id
                    .strip_prefix("TP_")
                    .unwrap()
                    .strip_suffix("UM")
                    .unwrap()
                    .parse::<i64>()
                    .unwrap();
                assert_eq!(pads.len(), 1);
                assert_eq!(pair(&pads[0]["size_mm"]), [diameter, diameter]);
                assert_eq!(pads[0]["shape"], "circle");
                assert_eq!(pads[0]["paste"], false);
                assert_eq!(origin["assembly"]["mount"], "exclude");
            }
            "D" => {
                check_chip(&land, pads);
                assert_eq!(pins[0]["name"], "K");
                assert_eq!(pins[1]["name"], "A");
                assert_eq!(origin["assembly"]["polarity_pad"], "1");
            }
            "R" | "C" | "L" => check_chip(&land, pads),
            _ => panic!("unexpected part {id}"),
        }
    }
}
