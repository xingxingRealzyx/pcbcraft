//! Offline `EasyEDA` Standard JSON and Pro JSON Lines. Parse source bytes once. Neither imported
//! metadata nor SVG/model references can trigger file or network requests.
mod land;
mod pro;
pub(super) use pro::load_text;
#[cfg(test)]
mod tests;

use super::{Part, catalog, import::Loaded, origin, text};
use crate::library::Fallible;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::BTreeSet, fs::File, io::Read, path::Path};

const LIMIT: u64 = 32 * 1024 * 1024;
const MM: f64 = 0.254;
type Point = [f64; 2];

struct Source {
    doc: Value,
    metadata: Value,
}

fn source(path: &str, extension: &str, provenance: &str) -> Fallible<(String, Value)> {
    let path = Path::new(path);
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case(extension))
        || !path.is_file()
    {
        return Err(format!("请选择立创 EDA 器件 .{extension} 文件"));
    }
    let mut raw = String::new();
    let bytes = File::open(path)
        .and_then(|file| file.take(LIMIT + 1).read_to_string(&mut raw))
        .map_err(|e| format!("读取立创 EDA 文件失败：{e}"))?;
    if bytes as u64 > LIMIT {
        return Err("单个 EasyEDA 文件不能超过 32 MiB".into());
    }
    let file = path
        .file_name()
        .and_then(|s| s.to_str())
        .ok_or("库文件名无效")?;
    let metadata = json!({"source_file":file,"source_sha256":format!("{:x}",Sha256::digest(raw.as_bytes())),
        "provenance":provenance});
    Ok((raw, metadata))
}

fn read(path: &str) -> Fallible<Source> {
    let (raw, metadata) = source(path, "json", "EasyEDA Standard JSON")?;
    let mut doc: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("EasyEDA JSON 解析失败：{e}"))?;
    if doc.get("result").is_some() {
        doc = doc["result"].take();
    }
    if !doc.is_object() {
        return Err("请导入单个标准版器件，暂不支持工程或批量响应".into());
    }
    Ok(Source { doc, metadata })
}

fn decoded(value: &Value) -> Fallible<Cow<'_, Value>> {
    if let Some(raw) = value.as_str() {
        serde_json::from_str(raw.trim_start_matches('\u{feff}'))
            .map(Cow::Owned)
            .map_err(|e| format!("EasyEDA dataStr 无效：{e}"))
    } else {
        Ok(Cow::Borrowed(value))
    }
}

fn scalar(raw: &str) -> Fallible<f64> {
    raw.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite() && n.abs() <= 1e6)
        .ok_or("EasyEDA 坐标或尺寸无效".into())
}

fn origin_axis(raw: &Value) -> Fallible<f64> {
    if let Some(s) = raw.as_str() {
        return scalar(s);
    }
    raw.as_f64()
        .filter(|n| n.is_finite() && n.abs() <= 1e6)
        .ok_or("EasyEDA 缺少有效原点".into())
}

fn field<'a>(parts: &[&'a str], index: usize) -> Fallible<&'a str> {
    parts
        .get(index)
        .copied()
        .ok_or_else(|| format!("EasyEDA 缺少第 {} 项", index + 1))
}

fn string<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value[name]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

struct Geometry<'a> {
    data: Cow<'a, Value>,
    center: Point,
}

impl<'a> Geometry<'a> {
    fn new(wrapper: &'a Value, expected: &str) -> Fallible<Self> {
        let data = decoded(wrapper.get("dataStr").unwrap_or(wrapper))?;
        for doc in [wrapper, &*data] {
            if ["subparts", "subParts"].iter().any(|k| {
                let v = &doc[*k];
                !v.is_null() && !v.as_array().is_some_and(Vec::is_empty)
            }) {
                return Err("EasyEDA 暂不支持多单元符号，请拆分复核".into());
            }
        }
        let head = &data["head"];
        if !head.is_object() || !data["shape"].is_array() {
            return Err("需要 EasyEDA 标准版单个器件的 head 对象和 shape 数组".into());
        }
        for ty in [head.get("docType"), wrapper.get("docType")]
            .into_iter()
            .flatten()
        {
            if ty.as_str() != Some(expected) && ty.as_u64() != expected.parse::<u64>().ok() {
                return Err(format!(
                    "EasyEDA 需要标准版 docType={expected} 的单个库文档"
                ));
            }
        }
        let center = [origin_axis(&head["x"])?, origin_axis(&head["y"])?];
        Ok(Self { data, center })
    }

    fn shapes(&self) -> impl Iterator<Item = Fallible<&str>> {
        self.data["shape"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.contains("#@$"))
                    .ok_or_else(|| "不支持整页、整板或嵌套库对象".to_owned())
            })
    }

    fn local(&self, xy: Point) -> Fallible<Point> {
        let result = [(xy[0] - self.center[0]) * MM, (self.center[1] - xy[1]) * MM];
        if result.iter().any(|n| n.abs() > 2000.) {
            return Err("EasyEDA 器件超出坐标范围".into());
        }
        Ok(result)
    }
}

// A pin's electrical connection is the gray dot. The first segment of its
// SVG path may start at the other end; don't infer it from the label angle.
fn pin_body(raw: &str, dot: Point) -> Fallible<Point> {
    let mut path = String::new();
    for ch in raw.chars() {
        match ch {
            'M' | 'H' | 'V' | 'L' | 'h' | 'v' | 'l' => {
                path.push(' ');
                path.push(ch);
                path.push(' ');
            }
            ',' => path.push(' '),
            _ => path.push(ch),
        }
    }
    let tokens = path.split_whitespace().collect::<Vec<_>>();
    let ["M", x, y, dir, rest @ ..] = tokens.as_slice() else {
        return Err("EasyEDA 引脚路径需要直线".into());
    };
    let start = [scalar(x)?, scalar(y)?];
    let end = match (*dir, rest) {
        ("h", [n]) => [start[0] + scalar(n)?, start[1]],
        ("v", [n]) => [start[0], start[1] + scalar(n)?],
        ("H", [n]) => [scalar(n)?, start[1]],
        ("V", [n]) => [start[0], scalar(n)?],
        ("l", [a, b]) => [start[0] + scalar(a)?, start[1] + scalar(b)?],
        ("L", [a, b]) => [scalar(a)?, scalar(b)?],
        _ => return Err("不支持此 EasyEDA 引脚折线或曲线".into()),
    };
    let near = |p: Point| (p[0] - dot[0]).abs() < 1e-5 && (p[1] - dot[1]).abs() < 1e-5;
    if near(start) {
        Ok(end)
    } else if near(end) {
        Ok(start)
    } else {
        Err("引脚连接点与路径端点不一致".into())
    }
}

fn pin(shape: &str, geo: &Geometry<'_>) -> Fallible<Value> {
    let groups: Vec<Vec<_>> = shape.split("^^").map(|g| g.split('~').collect()).collect();
    let [header, dot, path, name, number, ..] = groups.as_slice() else {
        return Err("EasyEDA 引脚字段不完整".into());
    };
    let id = field(number, 4)?.trim();
    if id.is_empty() || id.chars().any(char::is_control) {
        return Err("EasyEDA 缺少有效引脚编号".into());
    }
    let label = field(name, 4)?.trim();
    let code = field(header, 2)?;
    let electrical = match code {
        "" | "0" => "unspecified",
        "1" => "input",
        "2" => "output",
        "3" => "bidirectional",
        "4" => "power_in",
        _ => return Err(format!("未知 EasyEDA 引脚电气类型 {code}")),
    };
    let xy = [scalar(field(dot, 0)?)?, scalar(field(dot, 1)?)?];
    let end = pin_body(field(path, 0)?, xy)?;
    let mut out = catalog::pin(id, if label.is_empty() { id } else { label }, electrical);
    out["connection_xy"] = json!(geo.local(xy)?);
    out["body_xy"] = json!(geo.local(end)?);
    // These markers are meaningful even though the renderer currently only
    // displays the terminal name and number.
    for (index, key) in [(5, "inverted"), (6, "clock")] {
        if groups.get(index).and_then(|v| v.first()).copied() == Some("1") {
            out[key] = json!(true);
        }
    }
    Ok(out)
}

fn schematic(
    geo: &Geometry<'_>,
    label: &str,
    prefix: &str,
    notes: &mut Vec<String>,
) -> Fallible<Value> {
    let mut pins = vec![];
    let mut bounds = None;
    for shape in geo.shapes() {
        let shape = shape?;
        if shape.starts_with("P~") {
            let item = pin(shape, geo)?;
            pins.push(item);
        } else if shape.starts_with("R~") {
            let parts: Vec<_> = shape.split('~').collect();
            let [x, y] = geo.local([scalar(field(&parts, 1)?)?, scalar(field(&parts, 2)?)?])?;
            let w = scalar(field(&parts, 5)?)? * MM;
            let h = scalar(field(&parts, 6)?)? * MM;
            if w > 0.
                && h > 0.
                && w <= 2000.
                && h <= 2000.
                && bounds.is_none_or(|(area, _)| w * h > area)
            {
                bounds = Some((w * h, [x, y - h, x + w, y]));
            }
        } else if !matches!(
            shape.split('~').next(),
            Some("A" | "E" | "PL" | "PG" | "PT" | "T" | "I" | "AR" | "B")
        ) {
            return Err("不支持的符号图元或整页原理图".into());
        }
    }
    finish_symbol(label, prefix, &pins, bounds, notes)
}

fn finish_symbol(
    label: &str,
    prefix: &str,
    pins: &[Value],
    bounds: Option<(f64, [f64; 4])>,
    notes: &mut Vec<String>,
) -> Fallible<Value> {
    let mut seen = BTreeSet::new();
    let mut extent = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for item in pins {
        let id = text(item, "id")?;
        if !seen.insert(id.to_string()) {
            return Err(format!("EasyEDA 符号引脚重复 {id}"));
        }
        for axis in 0..2 {
            let v = item["body_xy"][axis].as_f64().ok_or("引脚坐标无效")?;
            extent[axis] = extent[axis].min(v);
            extent[axis + 2] = extent[axis + 2].max(v);
        }
    }
    if pins.is_empty() {
        return Err("EasyEDA 符号中没有引脚".into());
    }
    if pins.iter().any(|p| p["electrical_type"] == "power_in") {
        notes.push("EasyEDA 的 Power 未区分输入输出，按 power_in 导入，请复核电源输出脚。".into());
    }
    let body = bounds.map_or_else(
        || {
            for axis in 0..2 {
                if extent[axis + 2] - extent[axis] < 1e-6 {
                    extent[axis] -= 1.27;
                    extent[axis + 2] += 1.27;
                }
            }
            extent
        },
        |(_, rect)| rect,
    );
    let kind = match (prefix, pins.len()) {
        ("R", 2) => "resistor",
        ("C", 2) => "capacitor",
        ("D", 2) => "diode",
        ("L", 2) => "inductor",
        ("SW", 2) => "switch",
        ("J", _) => "connector",
        _ => "ic",
    };
    Ok(
        json!({"format":"pcbcraft.symbol/1","unit":"mm","frame":"+X right, +Y up","symbol_id":label,
        "kind":kind,"body":{"shape":"rectangle","bounds_xy":body},"pins":pins}),
    )
}

fn path<'a>(p: &'a Value, key: &str) -> Fallible<Option<&'a str>> {
    p.get(key).map(|_| text(p, key)).transpose()
}

// Standard symbols often encode both passive terminals as Input or Undefined.
// Require independent source evidence: a designator or import override alone is
// not sufficient. Keep named pins, signal markers and conflicting types intact.
fn standard_passive(tags: &Value, attrs: &Value, symbol: &Value, land: &Value) -> bool {
    let Some([tag]) = tags.as_array().map(Vec::as_slice) else {
        return false;
    };
    let unit = match (symbol["kind"].as_str(), tag.as_str()) {
        (Some("resistor"), Some("Chip Resistor - Surface Mount")) => 'Ω',
        (Some("capacitor"), Some("Multilayer Ceramic Capacitors MLCC - SMD/SMT")) => 'F',
        (Some("inductor"), Some("Power Inductors" | "Inductors/Coils/Transformers")) => 'H',
        _ => return false,
    };
    let Some(value) = string(attrs, "Value").and_then(|s| s.strip_suffix(unit)) else {
        return false;
    };
    let number = value
        .strip_suffix(['p', 'n', 'u', 'µ', 'μ', 'm', 'k', 'K', 'M'])
        .unwrap_or(value);
    let pins = &symbol["pins"];
    let pads = &land["pads"];
    number
        .trim()
        .parse::<f64>()
        .is_ok_and(|v| v.is_finite() && v >= 0.)
        && pins.as_array().is_some_and(|p| p.len() == 2)
        && pads.as_array().is_some_and(|p| p.len() == 2)
        && pins[0]["electrical_type"] == pins[1]["electrical_type"]
        && matches!(
            pins[0]["electrical_type"].as_str(),
            Some("input" | "unspecified")
        )
        && ["1", "2"].iter().all(|&id| {
            super::rows(symbol, "pins").any(|p| {
                p["id"] == id && p["name"] == id && p["inverted"] != true && p["clock"] != true
            }) && super::rows(land, "pads").any(|p| p["number"] == id && p["mount"] == "smd")
        })
}

pub(super) fn load(p: &Value) -> Fallible<Loaded> {
    if p.get("footprint_part_id").is_some() {
        return Err("EasyEDA 需要同源符号与封装 JSON，不支持混用模板".into());
    }
    let symbol_path = path(p, "symbol_path")?;
    let land_path = path(p, "footprint_path")?;
    if [symbol_path, land_path].into_iter().flatten().any(|s| {
        Path::new(s)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("esym") || ext.eq_ignore_ascii_case("efoo"))
    }) {
        return pro::load(p);
    }
    let first = symbol_path
        .or(land_path)
        .ok_or("请选择 EasyEDA 器件 JSON")?;
    let src = read(first)?;
    let extra = land_path.filter(|f| *f != first).map(read).transpose()?;
    let fp = extra.as_ref().unwrap_or(&src);
    let wrapper = decoded(fp.doc.get("packageDetail").unwrap_or(&fp.doc))?;
    let sym = Geometry::new(&src.doc, "2")?;
    let package = Geometry::new(&wrapper, "4")?;
    let head = &sym.data["head"];
    if let (Some(a), Some(b)) = (
        string(head, "puuid"),
        string(&wrapper, "uuid").or_else(|| string(&package.data["head"], "uuid")),
    ) && a != b
    {
        return Err("EasyEDA 符号关联的封装 UUID 与所选文件不符".into());
    }
    let attrs = &head["c_para"];
    let label = string(attrs, "name")
        .or_else(|| string(&src.doc, "title"))
        .or_else(|| string(p, "name"))
        .or_else(|| string(p, "part_id"))
        .or_else(|| Path::new(first).file_stem()?.to_str())
        .ok_or("EasyEDA 缺少符号名")?;
    if p.get("symbol_name").is_some() && text(p, "symbol_name")? != label {
        return Err(format!("EasyEDA 文件仅包含符号 {label}"));
    }
    let name = string(p, "name").unwrap_or(label).to_owned();
    let prefix = string(attrs, "pre")
        .map(|s| s.trim_end_matches('?'))
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or("U");
    // A supplier's suggested designator can be unrelated to the component
    // (e.g. a power inductor labelled USB?). Keep the original input intact.
    let prefix = path(p, "prefix")?.unwrap_or(prefix);
    if !prefix.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err("位号前缀只能包含英文字母".into());
    }
    let value = path(p, "value")?.unwrap_or(&name);
    if value.chars().any(char::is_control) {
        return Err("器件数值需要单行文字".into());
    }
    let package_id = string(&package.data["head"]["c_para"], "package")
        .or_else(|| string(&wrapper, "title"))
        .or_else(|| string(attrs, "package"))
        .unwrap_or(label);
    let mut origin = origin::declaration(p)?;
    origin["format"] = json!("easyeda");
    origin["inputs"]["symbol"].clone_from(&src.metadata);
    origin["inputs"]["land"].clone_from(&fp.metadata);
    let mut notes = vec![
        "EasyEDA 标准版。保留引脚位置和直线端点，符号以矩形简化。图形、反相和时钟标记需复核。"
            .into(),
        "封装外框按焊盘范围估算。省略丝印、装配图形及三维引用，请核对器件本体和方向。".into(),
    ];
    let mut symbol = schematic(&sym, label, prefix, &mut notes)?;
    let land = land::convert(&package, package_id)?;
    if standard_passive(&src.doc["tags"], attrs, &symbol, &land) {
        symbol["pins"][0]["electrical_type"] = json!("passive");
        symbol["pins"][1]["electrical_type"] = json!("passive");
        notes.push("已依据源分类、标称值和两端结构将引脚按无源导入，请复核电气类型。".into());
    }
    Ok(Loaded::Part(Box::new(Part {
        id: "custom:".into(),
        prefix: prefix.to_string(),
        value: value.to_owned(),
        name,
        symbol,
        land,
        notes,
        origin: Some(origin),
    })))
}
