//! Standalone `EasyEDA` Pro v2 JSON Lines, not the project/archive or v3 format.
mod footprint;
#[cfg(test)]
mod tests;

use super::{
    Fallible, Loaded, MM, Part, Point, Value, catalog, finish_symbol, json, land, origin, source,
    string, text,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

const MIL: f64 = 0.0254;

fn read(raw: &str, extension: &str, expected: &str) -> Fallible<Vec<Value>> {
    let mut rows = vec![];
    let mut ids = BTreeSet::new();
    let mut header = false;
    for (i, line) in raw.trim_start_matches('\u{feff}').lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let row: Value = serde_json::from_str(line)
            .map_err(|e| format!("EasyEDA .{extension} 第 {} 行解析失败：{e}", i + 1))?;
        if row.as_array().is_some_and(Vec::is_empty) {
            continue;
        }
        let tag = word(&row, 0)?;
        if tag == "DOCTYPE" {
            if header || row[1] != expected || !word(&row, 2)?.starts_with("1.") {
                return Err(format!("请只选择一个 EasyEDA Pro {expected} 1.x 文档"));
            }
            header = true;
            continue;
        }
        if !header {
            return Err(format!("EasyEDA .{extension} 缺少 DOCTYPE"));
        }
        if matches!(tag, "PIN" | "PAD" | "ATTR") && !ids.insert(word(&row, 1)?.to_owned()) {
            return Err(format!("EasyEDA .{extension} 第 {} 行对象编号重复", i + 1));
        }
        if rows.len() >= 100_000 {
            return Err("EasyEDA 器件行数过多".into());
        }
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(format!("EasyEDA .{extension} 文件为空"));
    }
    Ok(rows)
}

fn word(row: &Value, i: usize) -> Fallible<&str> {
    row[i]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("EasyEDA Pro 第 {} 项缺少有效文本", i + 1))
}

fn number(v: &Value) -> Fallible<f64> {
    v.as_f64()
        .filter(|n| n.is_finite() && n.abs() <= 1e6)
        .ok_or_else(|| "EasyEDA Pro 数值缺失或超限".into())
}

fn optional(v: &Value) -> Fallible<f64> {
    if v.is_null() { Ok(0.) } else { number(v) }
}

fn local(raw: Point, origin: Point, unit: f64) -> Fallible<Point> {
    let result = [(raw[0] - origin[0]) * unit, (raw[1] - origin[1]) * unit];
    if result.iter().any(|n| n.abs() > 2000.) {
        return Err("EasyEDA Pro 坐标超出范围".into());
    }
    Ok(result)
}

fn unique<'a>(rows: &'a [Value], key: &str) -> Fallible<&'a Value> {
    let mut found = rows.iter().filter(|r| r[0] == key);
    let first = found
        .next()
        .ok_or_else(|| format!("EasyEDA Pro 缺少 {key}"))?;
    if found.next().is_some() {
        return Err(format!("EasyEDA Pro 仅支持单个 {key}"));
    }
    Ok(first)
}

type Attrs<'a> = BTreeMap<&'a str, &'a str>;

fn attributes(rows: &[Value]) -> Fallible<BTreeMap<&str, Attrs<'_>>> {
    let mut result = BTreeMap::<_, Attrs<'_>>::new();
    for row in rows {
        match word(row, 0)? {
            "ATTR" => {
                let parent = row[2].as_str().ok_or("EasyEDA Pro ATTR 父对象无效")?;
                let key = match word(row, 3)? {
                    "Pin Name" => "NAME",
                    "Pin Number" => "NUMBER",
                    s => s,
                };
                if !matches!(
                    key,
                    "Symbol"
                        | "Designator"
                        | "PREFIX"
                        | "NAME"
                        | "NUMBER"
                        | "Pin Type"
                        | "NO_CONNECT"
                ) {
                    continue;
                }
                let value = row[4].as_str().ok_or("EasyEDA Pro ATTR 值应为文本")?.trim();
                if result
                    .entry(parent)
                    .or_default()
                    .insert(key, value)
                    .is_some()
                {
                    return Err(format!("EasyEDA Pro 重复属性 {parent} {key}"));
                }
            }
            "HEAD" | "PART" | "PIN" | "FONTSTYLE" | "LINESTYLE" | "POLY" | "RECT" | "CIRCLE"
            | "ELLIPSE" | "ARC" | "TEXT" | "OBJ" | "BEZIER" | "PIE" | "LINE" => {}
            tag => return Err(format!("不支持的 EasyEDA Pro 符号图元 {tag}")),
        }
    }
    Ok(result)
}

fn electrical(code: &Value, attrs: &Attrs<'_>) -> Fallible<&'static str> {
    if attrs.contains_key("NO_CONNECT") {
        return Ok("no_connect");
    }
    let kind = match code.as_u64() {
        None if code.is_null() => "unspecified",
        Some(0) => "unspecified",
        Some(1) => "input",
        Some(2) => "output",
        Some(3) => "bidirectional",
        _ => return Err("EasyEDA Pro PIN 电气类型无效".into()),
    };
    let named = match attrs.get("Pin Type").copied().unwrap_or("") {
        "" | "Undefined" | "UNKNOWN" => return Ok(kind),
        "IN" => "input",
        "OUT" => "output",
        "BI" => "bidirectional",
        "Passive" | "PASSIVE" => "passive",
        "Power" | "POWER" => "power_in",
        ty => return Err(format!("未知 EasyEDA Pro 引脚电气类型 {ty}")),
    };
    if kind != "unspecified" && kind != named {
        return Err("EasyEDA Pro 引脚电气类型冲突".into());
    }
    Ok(named)
}

fn pin(row: &Value, attrs: &Attrs<'_>, center: Point) -> Fallible<Value> {
    let id = attrs
        .get("NUMBER")
        .copied()
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .ok_or("EasyEDA Pro 引脚缺少 NUMBER")?;
    let name = attrs
        .get("NAME")
        .copied()
        .ok_or("EasyEDA Pro 引脚缺少 NAME")?;
    let xy = [number(&row[4])?, number(&row[5])?];
    let length = number(&row[6])?;
    if length < 0. || length * MM > 2000. {
        return Err("EasyEDA Pro 引脚长度无效".into());
    }
    let angle = number(&row[7])?;
    if angle % 90. != 0. {
        return Err("EasyEDA Pro 引脚只支持正交角度".into());
    }
    let end = match (angle as i64).rem_euclid(360) {
        0 => [xy[0] + length, xy[1]],
        90 => [xy[0], xy[1] + length],
        180 => [xy[0] - length, xy[1]],
        _ => [xy[0], xy[1] - length],
    };
    let mut item = catalog::pin(
        id,
        if name.is_empty() { id } else { name },
        electrical(&row[3], attrs)?,
    );
    item["connection_xy"] = json!(local(xy, center, MM)?);
    item["body_xy"] = json!(local(end, center, MM)?);
    let style = row[9]
        .as_u64()
        .filter(|s| *s <= 3)
        .ok_or("EasyEDA Pro 引脚样式无效")?;
    if style & 1 != 0 {
        item["clock"] = json!(true);
    }
    if style & 2 != 0 {
        item["inverted"] = json!(true);
    }
    Ok(item)
}

fn bounds(part: &Value, center: Point) -> Fallible<Option<(f64, [f64; 4])>> {
    let rect = &part[2]["BBOX"];
    if rect.is_null() {
        return Ok(None);
    }
    let a = local([number(&rect[0])?, number(&rect[1])?], center, MM)?;
    let b = local([number(&rect[2])?, number(&rect[3])?], center, MM)?;
    let area = (a[0] - b[0]).abs() * (a[1] - b[1]).abs();
    Ok((area > 0.).then_some((
        area,
        [
            a[0].min(b[0]),
            a[1].min(b[1]),
            a[0].max(b[0]),
            a[1].max(b[1]),
        ],
    )))
}

pub(super) fn load(p: &Value) -> Fallible<Loaded> {
    let symbol_path = text(p, "symbol_path")?;
    let (symbol, sym_meta) = source(symbol_path, "esym", "EasyEDA Pro JSON Lines")?;
    let (footprint, fp_meta) =
        source(text(p, "footprint_path")?, "efoo", "EasyEDA Pro JSON Lines")?;
    super::load_text(p, &symbol, &footprint, sym_meta, fp_meta)
}

pub(in super::super) fn load_text(
    p: &Value,
    symbol: &str,
    footprint: &str,
    sym_meta: Value,
    fp_meta: Value,
) -> Fallible<Loaded> {
    let rows = read(symbol, "esym", "SYMBOL")?;
    let pads = read(footprint, "efoo", "FOOTPRINT")?;
    let head = &unique(&rows, "HEAD")?[1];
    if !head.is_object() || head.get("symbolType").is_some_and(|v| v != 2) {
        return Err("仅支持通用器件符号，请勿选择电源标志、图框或网络端口".into());
    }
    let center = [optional(&head["originX"])?, optional(&head["originY"])?];
    let part = unique(&rows, "PART")?;
    let mut attrs = attributes(&rows)?;
    let root = attrs.remove("").unwrap_or_default();
    let label = root
        .get("Symbol")
        .copied()
        .filter(|s| !s.is_empty())
        .or_else(|| {
            part[1]
                .as_str()
                .map(|s| s.strip_suffix(".1").unwrap_or(s))
                .filter(|s| !s.is_empty())
        })
        .or_else(|| {
            Path::new(string(&sym_meta, "source_file")?)
                .file_stem()?
                .to_str()
        })
        .ok_or("缺少 EasyEDA Pro 符号名")?;
    if p.get("symbol_name").is_some() && text(p, "symbol_name")? != label {
        return Err(format!("EasyEDA Pro 文件仅含符号 {label}"));
    }
    let prefix = root
        .get("Designator")
        .or_else(|| root.get("PREFIX"))
        .map(|s| s.trim_end_matches('?'))
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphabetic()))
        .unwrap_or("U");
    let mut pins = vec![];
    for row in rows.iter().filter(|r| r[0] == "PIN") {
        let id = word(row, 1)?;
        let data = attrs
            .remove(id)
            .ok_or_else(|| format!("EasyEDA Pro 引脚 {id} 缺少属性"))?;
        pins.push(pin(row, &data, center).map_err(|e| format!("PIN {id}：{e}"))?);
    }
    if !attrs.is_empty() {
        return Err("EasyEDA Pro 含未关联的引脚属性".into());
    }
    let mut notes=vec![
        "符号按矩形简化，保留引脚端点，反相、时钟及隐藏标记需复核。封装外框按焊盘范围估算，省略丝印、装配及三维模型。".into(),
    ];
    if sym_meta.get("member_path").is_none() {
        notes.push(
            "EasyEDA 专业版独立文件。请核实符号和封装的型号及映射，未从工程读取器件关系。".into(),
        );
    }
    let symbol = finish_symbol(label, prefix, &pins, bounds(part, center)?, &mut notes)?;
    let land = footprint::convert(&pads, label)?;
    let name = string(p, "name").unwrap_or(label).to_owned();
    let mut origin = origin::declaration(p)?;
    origin["format"] = json!("easyeda-pro");
    origin["inputs"]["symbol"] = sym_meta;
    origin["inputs"]["land"] = fp_meta;
    Ok(Loaded::Part(Box::new(Part {
        id: "custom:".into(),
        prefix: prefix.to_owned(),
        name: name.clone(),
        value: name,
        symbol,
        land,
        notes,
        origin: Some(origin),
    })))
}
