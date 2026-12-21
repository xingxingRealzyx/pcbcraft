//! Optional import at the edge of the native catalogue. No executable or
//! external model references are resolved. Persist only the selected geometry.
use super::{
    Part,
    catalog::{self, land, pin, smd, symbol},
    pad_number, rows,
};
use crate::library::Fallible;
use pcb_io::sexp::{Spanned as Node, parse_spanned};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

pub(super) enum Loaded {
    Names(Vec<String>),
    Part(Box<Part>),
}
fn file(path: &str, ext: &str, input: &mut Value) -> Fallible<Node> {
    let path = Path::new(path);
    if !path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    {
        return Err(format!("请选择 .{ext} 文件"));
    }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 32 * 1024 * 1024 {
        return Err("需要不超过 32 MiB 的库文件".into());
    }
    let src = fs::read_to_string(path).map_err(|e| e.to_string())?;
    // Hash the exact bytes used by the parser, including any BOM. Never reopen
    // the file to record provenance, or store a workstation-specific path.
    input["source_file"] = json!(
        path.file_name()
            .and_then(|n| n.to_str())
            .ok_or("无效的库文件名")?
    );
    input["source_sha256"] = json!(format!(
        "{:x}",
        <sha2::Sha256 as sha2::Digest>::digest(src.as_bytes())
    ));
    parse_spanned(src.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())
}
fn word(n: &Node, i: usize) -> Fallible<&str> {
    n.word(i)
        .ok_or_else(|| format!("{} 字段不完整", n.word(0).unwrap_or("库")))
}
fn num(n: &Node, i: usize) -> Fallible<f64> {
    word(n, i)?
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 100_000.)
        .ok_or("无效的毫米数值或角度".into())
}
fn field<'a>(node: &'a Node, key: &str) -> Fallible<&'a Node> {
    node.field(key).ok_or_else(|| format!("库文件缺少 {key}"))
}
fn layers(p: &Node, pad: &mut Value, through: bool) -> Fallible<()> {
    let layers = field(p, "layers")?;
    let has = |key: &str| layers.items.iter().any(|k| k.text.as_deref() == Some(key));
    let is_bottom = has("B.Cu") && !has("F.Cu");
    if through && !(has("*.Cu") || has("F.Cu") && has("B.Cu"))
        || !through && has("F.Cu") == has("B.Cu")
    {
        return Err("只支持顶层或底层贴片焊盘与贯穿孔".into());
    }
    let both_mask = has("*.Mask") || has("F.Mask") && has("B.Mask");
    if through
        && (!both_mask && (has("F.Mask") || has("B.Mask"))
            || has("*.Paste")
            || has("F.Paste") && has("B.Paste"))
        || !through
            && (has("*.Paste")
                || has("*.Mask")
                || has(if is_bottom { "F.Paste" } else { "B.Paste" })
                || has(if is_bottom { "F.Mask" } else { "B.Mask" }))
    {
        return Err("原生焊盘不支持此阻焊或钢网层组合".into());
    }
    if is_bottom || through && has("B.Paste") {
        pad["layer"] = json!("bottom_copper");
    }
    pad["mask"] = json!(has("*.Mask") || has("F.Mask") || has("B.Mask"));
    pad["paste"] = json!(has("*.Paste") || has("F.Paste") || has("B.Paste"));
    Ok(())
}
fn read_pad(p: &Node, id: &str) -> Fallible<Value> {
    let (number, mount, shape) = (word(p, 1)?, word(p, 2)?, word(p, 3)?);
    if !matches!(mount, "smd" | "thru_hole" | "np_thru_hole")
        || !matches!(shape, "rect" | "roundrect" | "circle" | "oval")
        || p.field("padstack").is_some()
        || p.field("chamfer").is_some()
    {
        return Err(format!("不支持导入焊盘 {id} 的几何或安装方式"));
    }
    if number.is_empty() != (mount == "np_thru_hole") {
        return Err(format!("焊盘 {id} 编号与安装方式不匹配"));
    }
    let at = field(p, "at")?;
    let size = field(p, "size")?;
    let (w, h) = (num(size, 1)?, num(size, 2)?);
    if shape == "circle" && (w - h).abs() > 1e-9
        || p.field("net").is_some()
        || mount == "smd" && p.field("drill").is_some()
    {
        return Err(format!("焊盘 {id} 的几何、预设网络或孔信息不兼容"));
    }
    if w <= 0. || h <= 0. {
        return Err("焊盘尺寸必须为正".into());
    }
    let rotation = if at.word(3).is_some() {
        num(at, 3)?
    } else {
        0.
    };
    if rotation.fract() != 0. {
        return Err("原生焊盘只支持整数角度".into());
    }
    let mut pad = smd(id, num(at, 1)?, -num(at, 2)?, w, h);
    pad["number"] = json!(number);
    pad["shape"] = json!(shape);
    pad["mount"] = json!(mount);
    pad["rotation"] = json!(rotation as i64);
    layers(p, &mut pad, mount != "smd")?;
    if shape == "roundrect" {
        let ratio = num(field(p, "roundrect_rratio")?, 1)?;
        if !(0.0..=0.5).contains(&ratio) {
            return Err("圆角比例超出范围".into());
        }
        pad["roundrect_rratio"] = json!((ratio * 1e6).round() as i64);
    }
    if mount != "smd" {
        let hole = field(p, "drill")?;
        if hole.field("offset").is_some() {
            return Err(format!("焊盘 {id} 不支持偏心孔"));
        }
        let (dx, dy) = if hole.word(1) == Some("oval") {
            (num(hole, 2)?, num(hole, 3)?)
        } else {
            (num(hole, 1)?, num(hole, 1)?)
        };
        if dx <= 0. || dy <= 0. || dx > w || dy > h {
            return Err(format!("焊盘 {id} 的钻孔尺寸无效"));
        }
        pad["drill_x_mm"] = json!(dx);
        pad["drill_y_mm"] = json!(dy);
        pad["drill_mm"] = json!(dx.min(dy));
    }
    Ok(pad)
}
fn margins(root: &Node, p: &Node, pad: &mut Value) -> Fallible<()> {
    let inherited = |k: &str| p.field(k).or_else(|| root.field(k));
    for key in ["solder_paste_margin_ratio", "solder_paste_ratio"] {
        if let Some(n) = inherited(key)
            && num(n, 1)? != 0.
        {
            return Err("原生焊盘不支持按比例调整钢网开窗".into());
        }
    }
    for key in ["solder_mask_margin", "solder_paste_margin"] {
        if let Some(n) = inherited(key) {
            let delta = (num(n, 1)? * 1e6).round() as i64;
            for axis in 0..2 {
                if super::exchange::nm(&pad["size_mm"][axis])? + 2 * delta <= 0 {
                    return Err(format!("{key} 导致焊盘开窗消失"));
                }
            }
            pad[key] = json!(delta);
        }
    }
    Ok(())
}

fn footprint(path: &str, input: &mut Value) -> Fallible<Value> {
    let root = file(path, "kicad_mod", input)?;
    if !matches!(root.word(0), Some("footprint" | "module")) {
        return Err("无效的封装库".into());
    }
    let name = word(&root, 1)?;
    for item in &root.items {
        if item.word(0) == Some("zone")
            || item.word(0).is_some_and(|t| t.starts_with("fp_"))
                && item
                    .field("layer")
                    .and_then(|l| l.word(1))
                    .is_some_and(|k| {
                        [".Cu", ".Paste", ".Mask"]
                            .iter()
                            .any(|layer| k.ends_with(layer))
                            || k == "Edge.Cuts"
                    })
        {
            return Err("封装包含独立铜、阻焊、钢网、开槽或区域图形，需在原生库中复核".into());
        }
    }
    let mut used = BTreeSet::new();
    let mut counts = BTreeMap::new();
    let mut pads = vec![];
    let (mut width, mut height) = (0_f64, 0_f64);
    for p in root.items.iter().filter(|p| p.word(0) == Some("pad")) {
        let number = word(p, 1)?;
        let count = counts.entry(number).or_insert(0);
        *count += 1;
        let id = if number.is_empty() {
            format!("@npth{count}")
        } else if *count == 1 {
            number.to_owned()
        } else {
            format!("{number}@{count}")
        };
        if !used.insert(id.clone()) {
            return Err(format!("焊盘物理标识冲突 {id}"));
        }
        let mut pad = read_pad(p, &id)?;
        margins(&root, p, &mut pad)?;
        let x = pad["xy_mm"][0].as_f64().unwrap_or(0.);
        let y = pad["xy_mm"][1].as_f64().unwrap_or(0.);
        let w = pad["size_mm"][0].as_f64().unwrap_or(0.);
        let h = pad["size_mm"][1].as_f64().unwrap_or(0.);
        let angle = pad["rotation"].as_f64().unwrap_or(0.).to_radians();
        let (sin, cos) = angle.sin_cos();
        width = width.max(x.abs() * 2. + w * cos.abs() + h * sin.abs());
        height = height.max(y.abs() * 2. + h * cos.abs() + w * sin.abs());
        pads.push(pad);
    }
    if pads.iter().all(|p| pad_number(p).is_empty()) {
        return Err("封装没有电气焊盘".into());
    }
    let mut footprint = land(name, [width, height], pads);
    let first = rows(&footprint, "pads")
        .find(|pad| pad_number(pad) == "1")
        .map(|pad| pad["id"].clone());
    if let Some(pin1) = first {
        footprint["pin1_pad"] = pin1;
    }
    Ok(footprint)
}

fn pin_list(root: &Node, name: &str) -> Fallible<Vec<Value>> {
    let mut seen = BTreeSet::new();
    let mut base = name;
    let mut node;
    loop {
        if !seen.insert(base) {
            return Err("符号继承形成循环".into());
        }
        node = root
            .items
            .iter()
            .find(|n| n.word(0) == Some("symbol") && n.word(1) == Some(base))
            .ok_or_else(|| format!("找不到符号 {base}"))?;
        if let Some(parent) = node.field("extends") {
            base = word(parent, 1)?;
        } else {
            break;
        }
    }
    let mut pins = vec![];
    let mut numbers = BTreeSet::new();
    for unit in
        std::iter::once(node).chain(node.items.iter().filter(|n| n.word(0) == Some("symbol")))
    {
        if !std::ptr::eq(unit, node) && unit.word(1).is_some_and(|id| id.ends_with("_2")) {
            continue;
        }
        for p in unit.items.iter().filter(|p| p.word(0) == Some("pin")) {
            let number = word(field(p, "number")?, 1)?;
            let name = word(field(p, "name")?, 1)?;
            if number.is_empty() || !numbers.insert(number) {
                return Err(format!("符号引脚编号为空或重复 {number}"));
            }
            let kind = word(p, 1)?;
            if !matches!(
                kind,
                "input"
                    | "output"
                    | "bidirectional"
                    | "tri_state"
                    | "passive"
                    | "free"
                    | "unspecified"
                    | "power_in"
                    | "power_out"
                    | "open_collector"
                    | "open_emitter"
                    | "no_connect"
            ) {
                return Err(format!("无法解析引脚电气类型 {kind}"));
            }
            pins.push(pin(
                number,
                if matches!(name, "" | "~") {
                    number
                } else {
                    name
                },
                kind,
            ));
        }
    }
    if pins.is_empty() {
        return Err("符号中没有引脚".into());
    }
    Ok(pins)
}

fn prefix(node: &Node) -> String {
    node.items
        .iter()
        .find(|n| n.word(0) == Some("property") && n.word(1) == Some("Reference"))
        .and_then(|n| n.word(2))
        .filter(|v| !v.is_empty() && v.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or("U")
        .to_owned()
}
fn generic_pins(land: &Value) -> Vec<Value> {
    let mut used = BTreeSet::new();
    rows(land, "pads")
        .map(pad_number)
        .filter(|n| !n.is_empty() && used.insert(*n))
        .map(|n| pin(n, n, "passive"))
        .collect()
}
pub(super) fn load(p: &Value) -> Fallible<Loaded> {
    if (p.get("prefix").is_some() || p.get("value").is_some())
        && (p.get("format").is_some_and(|s| s != "easyeda")
            || !["symbol_path", "footprint_path"]
                .iter()
                .filter_map(|key| p[*key].as_str())
                .all(|path| {
                    Path::new(path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                }))
    {
        return Err("仅立创 EDA 标准版 JSON 支持指定默认位号前缀和数值".into());
    }
    if p["symbol_path"].as_str().is_some_and(|s| {
        Path::new(s)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("elibz"))
    }) && p.get("format").is_none_or(|format| format == "easyeda")
    {
        return super::archive::load(p);
    }
    let easy = ["symbol_path", "footprint_path"]
        .iter()
        .filter_map(|k| p[*k].as_str())
        .any(|s| {
            Path::new(s).extension().is_some_and(|ext| {
                ["json", "esym", "efoo"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
        });
    match p.get("format").map(Value::as_str) {
        Some(Some("easyeda")) => return super::easyeda::load(p),
        None if easy => return super::easyeda::load(p),
        None | Some(Some("kicad")) => (),
        _ => return Err("器件来源格式应为 easyeda、kicad 或 pcbcraft".into()),
    }
    let mut origin = super::origin::declaration(p)?;
    origin["format"] = json!("kicad");
    let mut notes = vec![];
    let mut prefix_str = "U".to_owned();
    let mut pins = vec![];
    let mut source_name = "";
    if let Some(path) = p["symbol_path"].as_str() {
        let root = file(path, "kicad_sym", &mut origin["inputs"]["symbol"])?;
        if root.word(0) != Some("kicad_symbol_lib") {
            return Err("无效的符号库".into());
        }
        let symbols: Vec<_> = root
            .items
            .iter()
            .filter(|n| n.word(0) == Some("symbol"))
            .collect();
        let mut labels = BTreeSet::new();
        for symbol in &symbols {
            let label = word(symbol, 1)?;
            if label.trim().is_empty() || !labels.insert(label) {
                return Err(format!("符号名为空或重复 {label}"));
            }
        }
        let selected = if let Some(name) = p["symbol_name"].as_str() {
            symbols
                .iter()
                .find(|s| s.word(1) == Some(name))
                .copied()
                .ok_or("库中找不到此符号")?
        } else if symbols.len() == 1 {
            symbols[0]
        } else if symbols.is_empty() {
            return Err("库中没有符号".into());
        } else {
            let names = symbols
                .iter()
                .filter_map(|n| n.word(1).map(String::from))
                .collect();
            return Ok(Loaded::Names(names));
        };
        source_name = word(selected, 1)?;
        prefix_str = prefix(selected);
        pins = pin_list(&root, source_name)?;
        notes.push(
            "已保留引脚编号、名称和电气类型，按原生单元重排，图形与备选引脚功能未导入。".into(),
        );
        return load_land(p, notes, prefix_str, pins, source_name, origin);
    }
    if p.get("footprint_path").is_none() {
        return Err("请选择符号库或封装文件".into());
    }
    load_land(p, notes, prefix_str, pins, source_name, origin)
}
fn load_land(
    p: &Value,
    mut notes: Vec<String>,
    prefix: String,
    mut pins: Vec<Value>,
    symbol_id: &str,
    mut origin: Value,
) -> Fallible<Loaded> {
    let land = if let Some(path) = p["footprint_path"].as_str() {
        if p.get("footprint_part_id").is_some() {
            return Err("只能指定一个封装来源".into());
        }
        notes.push(
            "按焊盘范围估算外框。保留焊盘、层、孔和绝对开窗余量，省略丝印、局部间距规则与三维引用。"
                .into(),
        );
        footprint(path, &mut origin["inputs"]["land"])?
    } else {
        let id = p["footprint_part_id"]
            .as_str()
            .ok_or("请指定内置封装或封装文件")?;
        let part = catalog::find(id).ok_or("找不到内置封装")?;
        origin["inputs"]["land"] = json!({"provenance":format!("PCBCraft built-in land pattern · {id}"),"builtin_id":id,"source_sha256":super::digest(&part.land)});
        part.land.clone()
    };
    if pins.is_empty() {
        origin["inputs"]["symbol"] = origin["inputs"]["land"].clone();
        origin["inputs"]["symbol"]["provenance"] = json!("Passive pins generated from pad numbers");
        pins = generic_pins(&land);
        notes.push("已按焊盘号生成无源引脚，请核对引脚电气类型。".into());
    }
    let kind = match (prefix.as_str(), pins.len()) {
        ("R", 2) => "resistor",
        ("C", 2) => "capacitor",
        ("D", 2) => "diode",
        ("L", 2) => "inductor",
        ("SW", 2) => "switch",
        ("J", _) => "connector",
        _ => "ic",
    };
    let label = if symbol_id.is_empty() {
        land["footprint_id"].as_str().unwrap_or("Custom")
    } else {
        symbol_id
    };
    let name = p["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .unwrap_or(label)
        .to_owned();
    Ok(Loaded::Part(Box::new(Part {
        id: "custom:".into(),
        origin: Some(origin),
        value: name.clone(),
        name,
        prefix,
        symbol: symbol(label, kind, pins),
        land,
        notes,
    })))
}
