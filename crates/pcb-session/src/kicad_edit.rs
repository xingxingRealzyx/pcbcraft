//! Lossless edits to a `KiCad` board. Untouched entities, unknown fields, plot
//! settings and untouched filled polygons retain their original bytes.
mod zone_fills;
use crate::design::stackup;
use pcb_io::kicad::{decode_fixed, object_uuid};
use pcb_io::kicad_write::{deg, mm, quote};
use pcb_io::sexp::{Spanned, parse_spanned};
use pcb_ir::{Angle, Nm};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use uuid::Uuid;
pub(crate) use zone_fills::update_zone_fills;

type Result<T> = std::result::Result<T, String>;

fn syntax(source: &str) -> Result<Spanned> {
    let root = parse_spanned(source).map_err(|e| e.to_string())?;
    if root.word(0) != Some("kicad_pcb") {
        return Err("不是 KiCad 板文件".into());
    }
    Ok(root)
}

fn entities(root: &Spanned) -> impl Iterator<Item = &Spanned> {
    root.items
        .iter()
        .filter(|n| {
            matches!(
                n.word(0),
                Some("footprint" | "module" | "segment" | "arc" | "via")
            )
        })
        .flat_map(|e| std::iter::once(e).chain(e.items.iter().filter(|c| c.word(0) == Some("pad"))))
}

fn uuid(n: &Spanned) -> Option<Uuid> {
    let raw = n.field("uuid").or_else(|| n.field("tstamp"))?.word(1)?;
    object_uuid(raw)
}

fn version(root: &Spanned) -> u32 {
    root.field("version")
        .and_then(|n| n.word(1))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn id_field(root: &Spanned) -> &'static str {
    if version(root) < 20_240_108 {
        "tstamp"
    } else {
        "uuid"
    }
}

#[derive(Default)]
struct Edits(Vec<(Range<usize>, String)>);

impl Edits {
    fn replace(&mut self, n: &Spanned, replacement: String) {
        self.0.push((n.range.clone(), replacement));
    }
    fn insert(&mut self, at: usize, text: String) {
        self.0.push((at..at, text));
    }
    fn field(&mut self, n: &Spanned, key: &str, value: &str) {
        let expr = format!("({key} {value})");
        if let Some(old) = n.field(key) {
            self.replace(old, expr);
        } else {
            self.insert(n.range.end - 1, format!(" {expr}"));
        }
    }
    fn finish(mut self, src: &str) -> Result<String> {
        self.0.sort_by_key(|(r, _)| (r.start, r.end));
        let mut result = String::with_capacity(src.len());
        let mut end = 0;
        for (range, text) in self.0 {
            result.push_str(src.get(end..range.start).ok_or("KiCad 编辑字段重叠")?);
            result.push_str(&text);
            end = range.end;
        }
        result.push_str(&src[end..]);
        Ok(result)
    }
}

/// Materialize missing IDs only in the working copy, so a second parse after
/// moving a different entity cannot change the identity of a pad or trace.
pub(crate) fn prepare(source: &str) -> Result<String> {
    let root = syntax(source)?;
    let mut edits = Edits::default();
    let mut used = HashSet::new();
    for e in entities(&root) {
        if let Some(id) = uuid(e) {
            if !used.insert(id) {
                return Err(format!("KiCad 板中有重复的对象标识 {id}"));
            }
        } else {
            let key = id_field(&root);
            let id = Uuid::now_v7();
            if e.field("uuid").is_some() || e.field("tstamp").is_some() {
                // Old timestamps may also appear in groups or other references.
                // They cannot simply be replaced with a fresh UUID.
                return Err(format!(
                    "KiCad {} 的对象标识不是有效 UUID",
                    e.word(0).unwrap_or("对象")
                ));
            }
            edits.field(e, key, &quote(&id.to_string()));
        }
    }
    edits.finish(source)
}

pub(crate) fn locked_ids(source: &str) -> Result<HashSet<Uuid>> {
    if !source.contains("(locked") && !source.contains(" locked") {
        return Ok(HashSet::new());
    }
    let root = syntax(source)?;
    Ok(entities(&root)
        .filter(|n| {
            n.field("locked").is_some_and(|a| a.word(1) != Some("no"))
                || n.items.iter().any(|a| {
                    a.text.as_deref() == Some("locked") && source.as_bytes()[a.range.start] != b'"'
                })
        })
        .filter_map(uuid)
        .collect())
}

fn integer(obj: &Value, key: &str) -> Result<i64> {
    obj[key]
        .as_i64()
        .ok_or_else(|| format!("{key} 需要纳米整数"))
}
fn xy(obj: &Value, x: &str, y: &str) -> Result<(i64, i64)> {
    Ok((integer(obj, x)?, integer(obj, y)?))
}
fn coords((x, y): (i64, i64)) -> Result<String> {
    Ok(format!(
        "{} {}",
        mm(Nm(x)),
        mm(Nm(y.checked_neg().ok_or("Y 坐标超出范围")?))
    ))
}
fn milli(angle: &str) -> Result<i32> {
    let v = decode_fixed(angle, 3).map_err(|e| e.to_string())?;
    i32::try_from(v).map_err(|_| "角度超出范围".into())
}

fn object_id(o: &Value) -> Result<Uuid> {
    o["id"]
        .as_str()
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(|| "KiCad 对象标识需要 UUID".into())
}

fn only_changed(before: &Value, after: &Value, allowed: &[&str]) -> Result<()> {
    let fields = after.as_object().ok_or("图元应为对象")?;
    for (key, value) in fields {
        if before.get(key) != Some(value) && !allowed.contains(&key.as_str()) {
            return Err(format!("此 KiCad 图元不支持修改 {key}"));
        }
    }
    Ok(())
}

fn angle_at(at: &Spanned) -> Result<i32> {
    at.word(3).filter(|v| *v != "unlocked").map_or(Ok(0), milli)
}

fn set_angle(edits: &mut Edits, at: &Spanned, value: i32) {
    let angle = deg(Angle(value));
    if at.word(3).is_some_and(|v| v != "unlocked") {
        edits.replace(&at.items[3], angle);
    } else if let Some(flag) = at.items.get(3) {
        edits.insert(flag.range.start, format!("{angle} "));
    } else {
        edits.insert(at.range.end - 1, format!(" {angle}"));
    }
}

fn footprint(edits: &mut Edits, node: &Spanned, before: &Value, after: &Value) -> Result<()> {
    only_changed(before, after, &["x", "y", "rotation"])?;
    let pos = xy(after, "x", "y")?;
    let next = milli(&after["rotation"].to_string())?;
    let previous = milli(&before["rotation"].to_string())?;
    let delta = i64::from(next) - i64::from(previous);
    if let Some(at) = node.field("at") {
        if before["x"] != after["x"] {
            edits.replace(at.items.get(1).ok_or("缺少封装 X")?, mm(Nm(pos.0)));
        }
        if before["y"] != after["y"] {
            edits.replace(
                at.items.get(2).ok_or("缺少封装 Y")?,
                mm(Nm(pos.1.checked_neg().ok_or("Y 坐标超出范围")?)),
            );
        }
        if delta != 0 {
            set_angle(edits, at, next);
        }
    } else {
        edits.field(
            node,
            "at",
            &format!("{} {}", coords(pos)?, deg(Angle(next))),
        );
    }
    if delta != 0 {
        // These angles are absolute board angles even though their XY origins
        // are footprint-local. Local graphic vertices and 3D models stay put.
        for item in node
            .items
            .iter()
            .filter(|n| matches!(n.word(0), Some("property" | "fp_text" | "pad")))
        {
            let at = item.field("at");
            let relative = at.map(angle_at).transpose()?.unwrap_or(0);
            let angle = (i64::from(relative) + delta + 180_000).rem_euclid(360_000) - 180_000;
            let angle = i32::try_from(angle).map_err(|_| "角度超出范围")?;
            if let Some(at) = at {
                set_angle(edits, at, angle);
            } else if item.word(0) == Some("pad") {
                edits.field(item, "at", &format!("0 0 {}", deg(Angle(angle))));
            }
        }
    }
    Ok(())
}

struct Nets {
    numbered: bool,
    codes: HashMap<String, u32>,
    max_code: u32,
    insertion: usize,
}

impl Nets {
    fn new(root: &Spanned) -> Self {
        let mut codes = HashMap::new();
        let mut insertion = root
            .items
            .iter()
            .find(|n| {
                matches!(
                    n.word(0),
                    Some("footprint" | "module" | "segment" | "arc" | "via" | "zone")
                )
            })
            .map_or(root.range.end - 1, |n| n.range.start);
        for net in root.items.iter().filter(|n| n.word(0) == Some("net")) {
            if let (Some(code), Some(name)) =
                (net.word(1).and_then(|s| s.parse().ok()), net.word(2))
            {
                codes.insert(name.to_owned(), code);
                insertion = net.range.end;
            }
        }
        let numbered = !codes.is_empty() || version(root) < 20_260_206;
        Self {
            numbered,
            max_code: codes.values().copied().max().unwrap_or(0),
            codes,
            insertion,
        }
    }
    fn reference(&mut self, name: &str, edits: &mut Edits, pad: bool) -> Result<String> {
        if !self.numbered {
            return Ok(quote(name));
        }
        let code = if name.is_empty() {
            0
        } else if let Some(&n) = self.codes.get(name) {
            n
        } else {
            self.max_code = self.max_code.checked_add(1).ok_or("网络编号已耗尽")?;
            self.codes.insert(name.to_owned(), self.max_code);
            edits.insert(
                self.insertion,
                format!("\n\t(net {} {})\n\t", self.max_code, quote(name)),
            );
            self.max_code
        };
        Ok(if pad {
            format!("{code} {}", quote(name))
        } else {
            code.to_string()
        })
    }
}

fn validate_track(obj: &Value, copper: &HashSet<&str>) -> Result<()> {
    let layer = obj["layer"].as_str().ok_or("走线缺少铜层")?;
    if !copper.contains(layer) {
        return Err(format!("走线必须在板子的铜层上：{layer}"));
    }
    if integer(obj, "width")? <= 0 {
        return Err("走线宽度必须大于零".into());
    }
    let (ax, ay) = xy(obj, "x", "y")?;
    let (bx, by) = xy(obj, "x2", "y2")?;
    if (ax, ay) == (bx, by) {
        return Err("走线的两端不能重合".into());
    }
    if obj.get("mid_x").is_some() || obj.get("mid_y").is_some() {
        let (mx, my) = xy(obj, "mid_x", "mid_y")?;
        let dx = i128::from(bx) - i128::from(ax);
        let dy = i128::from(by) - i128::from(ay);
        let x = i128::from(mx) - i128::from(ax);
        let y = i128::from(my) - i128::from(ay);
        let lhs = dx.checked_mul(y).ok_or("弧坐标超出范围")?;
        let rhs = dy.checked_mul(x).ok_or("弧坐标超出范围")?;
        if lhs == rhs {
            return Err("圆弧的三个点不能共线".into());
        }
    }
    Ok(())
}

fn track(
    edits: &mut Edits,
    node: &Spanned,
    before: &Value,
    after: &Value,
    copper: &HashSet<&str>,
    nets: &mut Nets,
) -> Result<()> {
    let mut obj = after.clone();
    let arc = node.word(0) == Some("arc");
    let mut allowed = vec!["x", "y", "x2", "y2", "width", "layer", "net"];
    if arc {
        allowed.extend(["mid_x", "mid_y"]);
        let delta = |a: &str| -> Result<i128> {
            Ok(i128::from(integer(after, a)?) - i128::from(integer(before, a)?))
        };
        let (dx, dy) = (delta("x")?, delta("y")?);
        if (dx, dy) == (delta("x2")?, delta("y2")?)
            && before["mid_x"] == after["mid_x"]
            && before["mid_y"] == after["mid_y"]
        {
            for (mid, offset) in [("mid_x", dx), ("mid_y", dy)] {
                obj[mid] = json!(
                    i64::try_from(i128::from(integer(before, mid)?) + offset)
                        .map_err(|_| "弧坐标超出范围")?
                );
            }
        }
    }
    only_changed(before, after, &allowed)?;
    validate_track(&obj, copper)?;
    for (key, x, y) in [
        ("start", "x", "y"),
        ("end", "x2", "y2"),
        ("mid", "mid_x", "mid_y"),
    ] {
        if before[x] != obj[x] || before[y] != obj[y] {
            edits.field(node, key, &coords(xy(&obj, x, y)?)?);
        }
    }
    if before["width"] != obj["width"] {
        edits.field(node, "width", &mm(Nm(integer(&obj, "width")?)));
    }
    if before["layer"] != obj["layer"] {
        edits.field(
            node,
            "layer",
            &quote(obj["layer"].as_str().ok_or("无效的铜层")?),
        );
    }
    if before["net"] != obj["net"] {
        let net = nets.reference(obj["net"].as_str().ok_or("网络名应为字符串")?, edits, false)?;
        edits.field(node, "net", &net);
    }
    Ok(())
}

fn new_track(
    root: &Spanned,
    obj: &Value,
    copper: &HashSet<&str>,
    nets: &mut Nets,
    edits: &mut Edits,
) -> Result<()> {
    only_changed(
        &Value::Null,
        obj,
        &[
            "type", "id", "x", "y", "x2", "y2", "width", "layer", "net", "mid_x", "mid_y",
        ],
    )?;
    validate_track(obj, copper)?;
    let (kind, mid) = if obj.get("mid_x").is_some() {
        (
            "arc",
            format!(" (mid {})", coords(xy(obj, "mid_x", "mid_y")?)?),
        )
    } else {
        ("segment", String::new())
    };
    let start = coords(xy(obj, "x", "y")?)?;
    let end = coords(xy(obj, "x2", "y2")?)?;
    let width = mm(Nm(integer(obj, "width")?));
    let layer = quote(obj["layer"].as_str().ok_or("无效的铜层")?);
    let net = nets.reference(obj["net"].as_str().unwrap_or(""), edits, false)?;
    let id = object_id(obj)?;
    edits.insert(root.range.end-1,format!("\n\t({kind} (start {start}){mid} (end {end}) (width {width}) (layer {layer}) (net {net}) ({} \"{id}\"))\n",id_field(root)));
    Ok(())
}

fn new_via(
    root: &Spanned,
    obj: &Value,
    copper: &HashSet<&str>,
    nets: &mut Nets,
    edits: &mut Edits,
) -> Result<()> {
    only_changed(
        &Value::Null,
        obj,
        &[
            "type",
            "id",
            "x",
            "y",
            "diameter",
            "drill",
            "layer",
            "end_layer",
            "layers",
            "via_type",
            "net",
        ],
    )?;
    let mut layers: Vec<_> = copper.iter().map(|s| (*s).to_owned()).collect();
    layers.sort_by_key(|s| stackup::ordinal(s));
    let start = obj["layer"].as_str().ok_or("缺少过孔起始层")?;
    let end = obj["end_layer"].as_str().ok_or("缺少过孔终止层")?;
    let (a, b) = stackup::span(obj, &layers).ok_or("过孔引用无效层")?;
    if obj["layers"] != json!(layers[a..=b]) || !copper.contains(start) || !copper.contains(end) {
        return Err("过孔层序与起止层不一致".into());
    }
    stackup::check_via(obj, &layers)?;
    let kind = match obj["via_type"].as_str().unwrap_or("through") {
        "through" if a == 0 && b + 1 == layers.len() => "",
        "blind" => " blind",
        // Older board formats used the same token for both mechanical types.
        "buried" if version(root) < 20_260_206 => " blind",
        "buried" => " buried",
        "micro" => " micro",
        _ => return Err("非通孔必须明确指定过孔类型".into()),
    };
    let (start, end) = (quote(start), quote(end));
    let diameter = integer(obj, "diameter")?;
    let drill = integer(obj, "drill")?;
    if drill <= 0 || diameter <= drill {
        return Err("过孔孔径必须大于零且小于外径".into());
    }
    let at = coords(xy(obj, "x", "y")?)?;
    let size = mm(Nm(diameter));
    let hole = mm(Nm(drill));
    let net = nets.reference(obj["net"].as_str().unwrap_or(""), edits, false)?;
    let id = object_id(obj)?;
    edits.insert(root.range.end - 1, format!(
        "\n\t(via{kind} (at {at}) (size {size}) (drill {hole}) (layers {start} {end}) (net {net}) ({} \"{id}\"))\n",
        id_field(root)
    ));
    Ok(())
}

/// Apply the candidate object changes to the exact source used for the current
/// projection. All validation precedes publication of the new board.
pub(crate) fn apply(source: &str, before: &Value, candidate: &Value) -> Result<String> {
    // Display settings and synthetic objects are not native board fields. A
    // successful command must never silently discard an unsupported change.
    let fields = candidate.as_object().ok_or("无效的 KiCad 板数据")?;
    if let Some((name, _)) = fields
        .iter()
        .find(|(name, value)| name.as_str() != "objects" && before.get(*name) != Some(*value))
    {
        return Err(format!("KiCad 板不支持修改此文档设置：{name}"));
    }
    for (key, value) in candidate.as_object().ok_or("无效板文档")? {
        if key != "objects" && before.get(key) != Some(value) {
            return Err(format!("KiCad 板编辑不支持更改文档设置 {key}"));
        }
    }
    let root = syntax(source)?;
    let mut edits = Edits::default();
    let mut nets = Nets::new(&root);
    let copper: HashSet<_> = root
        .field("layers")
        .into_iter()
        .flat_map(|l| &l.items)
        .filter_map(|l| l.word(1))
        .filter(|s| s.ends_with(".Cu"))
        .collect();
    let nodes: HashMap<_, _> = entities(&root)
        .filter_map(|n| uuid(n).map(|id| (id, n)))
        .collect();
    let old = before["objects"].as_array().ok_or("无效板对象")?;
    let new = candidate["objects"].as_array().ok_or("无效板对象")?;
    let previous: HashMap<_, _> = old
        .iter()
        .map(|o| Ok((object_id(o)?, o)))
        .collect::<Result<_>>()?;
    let mut keep = HashSet::new();
    for obj in new {
        let id = object_id(obj)?;
        if !keep.insert(id) {
            return Err(format!("重复的图元 ID {id}"));
        }
        let Some(&former) = previous.get(&id) else {
            match obj["type"].as_str() {
                Some("track") => new_track(&root, obj, &copper, &mut nets, &mut edits)?,
                Some("via") => new_via(&root, obj, &copper, &mut nets, &mut edits)?,
                _ => return Err("KiCad 板当前仅支持新增走线与过孔".into()),
            }
            continue;
        };
        if obj == former {
            continue;
        }
        let n = nodes
            .get(&id)
            .ok_or_else(|| format!("源文件中找不到图元 {id}"))?;
        match n.word(0) {
            Some("footprint" | "module") => footprint(&mut edits, n, former, obj)?,
            Some("arc" | "segment") => track(&mut edits, n, former, obj, &copper, &mut nets)?,
            Some("pad" | "via") => {
                only_changed(former, obj, &["net"])?;
                let net = nets.reference(
                    obj["net"].as_str().ok_or("无效的网络名")?,
                    &mut edits,
                    n.word(0) == Some("pad"),
                )?;
                edits.field(n, "net", &net);
            }
            _ => return Err("不支持此 KiCad 图元的编辑".into()),
        }
    }
    let mut removed = HashSet::new();
    for (id, obj) in previous {
        if !keep.contains(&id) {
            if obj["type"] != "track" && obj["type"] != "via" {
                return Err("KiCad 板当前仅支持删除走线与过孔".into());
            }
            let node = nodes.get(&id).ok_or("找不到原始走线")?;
            edits.replace(node, String::new());
            removed.insert(id);
        }
    }
    if !removed.is_empty() {
        for group in root
            .items
            .iter()
            .filter(|n| matches!(n.word(0), Some("group" | "generated")))
        {
            if let Some(members) = group.field("members") {
                for member in members.items.iter().skip(1) {
                    if member
                        .text
                        .as_deref()
                        .and_then(object_uuid)
                        .is_some_and(|id| removed.contains(&id))
                    {
                        edits.replace(member, String::new());
                    }
                }
            }
        }
    }
    edits.finish(source)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    const BOARD: &str = r#"(kicad_pcb
(version 20241229) (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (37 "F.SilkS" user))
(net 0 "") (net 1 "CLK")
(footprint "lib:B" (layer "F.Cu") (uuid "00000000-0000-0000-0000-000000000001")
  (at 10 20 45.125)
  (property "Reference" "U1" (at 0 1 45.125) (layer "F.SilkS") (effects (font (size 1 1))))
  (fp_text user "legend" (at 1 1 90 unlocked) (layer "F.SilkS") (effects (font (size 1 1))))
  (pad "1" smd rect (at 1 0 75.125) (size 1.5 .6) (layers "F.Cu") (net 1 "CLK")
    (uuid "00000000-0000-0000-0000-000000000002"))
  (model "${KICAD}/board(1).step" (offset (xyz 1.0 2 3)) (scale (xyz 1 1 1)) (rotate (xyz 0 0 0))))
(segment (start 1 2) (end 2 4) (width .15) (layer "F.Cu") (net 1) (tstamp "0010ABCD"))
(arc (start 0 0) (mid 1 -1) (end 2 0) (width 0.2) (layer "B.Cu") (net 1)
     (uuid "00000000-0000-0000-0000-000000000003"))
(group "" (uuid "00000000-0000-0000-0000-000000000005") (members "0010ABCD"))
(embedded_fonts no)
)"#;

    fn project(source: &str) -> Value {
        crate::kicad_design::read(Path::new("geometry.kicad_pcb"), source).unwrap()["data"].clone()
    }

    #[test]
    fn new_through_vias_preserve_legacy_and_modern_source_and_reject_missing_layers() {
        for version in ["20221018", "20241229"] {
            let original = BOARD.replace("20241229", version);
            let before = project(&original);
            let mut after = before.clone();
            let via = json!({"type":"via","id":"00000000-0000-4000-8000-000000000099",
                "x":1_234_567,"y":-9_876_543,"diameter":700_000,"drill":300_000,"layer":"F.Cu","end_layer":"B.Cu",
                "layers":["F.Cu","B.Cu"],"net":"ADDED"});
            after["objects"].as_array_mut().unwrap().push(via.clone());
            let edited = apply(&original, &before, &after).unwrap();
            let projected = project(&edited);
            let saved = projected["objects"]
                .as_array()
                .unwrap()
                .iter()
                .find(|o| o["id"] == via["id"])
                .unwrap();
            for field in [
                "x",
                "y",
                "diameter",
                "drill",
                "layer",
                "end_layer",
                "layers",
                "net",
            ] {
                assert_eq!(saved[field], via[field], "{version}: {field}");
            }
            assert!(edited.contains("(embedded_fonts no)"));
            assert!(edited.contains("(model \"${KICAD}/board(1).step\""));
            let key = if version == "20221018" {
                "tstamp"
            } else {
                "uuid"
            };
            assert!(edited.contains(&format!("({key} \"00000000-0000-4000-8000-000000000099\")")));
            let mut invalid = after;
            invalid["objects"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap()["end_layer"] = json!("In1.Cu");
            assert!(apply(&original, &before, &invalid).is_err());
        }
    }
    fn named<'a>(data: &'a mut Value, ty: &str) -> &'a mut Value {
        data["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o["type"] == ty)
            .unwrap()
    }
    fn arc(data: &mut Value) -> &mut Value {
        data["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|o| o.get("mid_x").is_some())
            .unwrap()
    }

    #[test]
    fn legacy_module_keeps_its_timestamps_when_moved() {
        let source = r"(kicad_pcb (version 20171130) (layers (0 F.Cu signal))
            (module Lib:R (layer F.Cu) (tstamp A1234567) (at 10 20)
              (pad 1 smd rect (at 1 2) (size 1 1) (layers F.Cu) (tstamp A1234568))))";
        let working = prepare(source).unwrap();
        assert_eq!(working, source);
        let before = project(&working);
        let mut next = before.clone();
        named(&mut next, "footprint")["x"] = json!(11_000_000);
        let moved = apply(&working, &before, &next).unwrap();
        assert_eq!(moved, source.replace("(at 10 20)", "(at 11 20)"));
        assert_eq!(named(&mut project(&moved), "pad")["x"], 12_000_000);
    }

    #[test]
    fn edit_footprint_position_and_absolute_child_angles_losslessly() {
        assert_eq!(prepare(BOARD).unwrap(), BOARD);
        let before = project(BOARD);
        let mut next = before.clone();
        let f = named(&mut next, "footprint");
        f["x"] = json!(12_345_678);
        f["y"] = json!(-28_000_000);
        f["rotation"] = json!(75.375);
        let source = apply(BOARD, &before, &next).unwrap();
        let expected = BOARD
            .replace("(at 10 20 45.125)", "(at 12.345678 28 75.375)")
            .replace("(at 0 1 45.125)", "(at 0 1 75.375)")
            .replace("(at 1 1 90 unlocked)", "(at 1 1 120.25 unlocked)")
            .replace("(at 1 0 75.125)", "(at 1 0 105.375)");
        assert_eq!(source, expected);
        let mut after = project(&source);
        let pad = named(&mut after, "pad");
        assert_eq!(pad["rotation"], json!(105.375));
        assert_ne!(pad["contours"], before["objects"][1]["contours"]);
    }

    #[test]
    fn arcs_translate_and_reshape_with_existing_nodes_intact() {
        let before = project(BOARD);
        let mut next = before.clone();
        let t = arc(&mut next);
        for (key, delta) in [
            ("x", 500_000),
            ("y", 250_000),
            ("x2", 500_000),
            ("y2", 250_000),
        ] {
            t[key] = json!(t[key].as_i64().unwrap() + delta);
        }
        t["layer"] = json!("F.Cu");
        t["width"] = json!(350_000);
        let source = apply(BOARD, &before, &next).unwrap();
        assert!(source.contains(
            "(arc (start 0.5 -0.25) (mid 1.5 -1.25) (end 2.5 -0.25) (width 0.35) (layer \"F.Cu\")"
        ));
        let before = project(&source);
        let mut next = before.clone();
        arc(&mut next)["mid_y"] = json!(2_000_000);
        assert!(
            apply(&source, &before, &next)
                .unwrap()
                .contains("(mid 1.5 -2)")
        );
        arc(&mut next)["mid_y"] = json!(250_000);
        assert!(apply(&source, &before, &next).unwrap_err().contains("共线"));
    }

    #[test]
    fn create_nets_tracks_and_remove_grouped_legacy_tracks() {
        let before = project(BOARD);
        let mut next = before.clone();
        let pad = named(&mut next, "pad");
        pad["net"] = json!("D\"A");
        let tracks = next["objects"].as_array_mut().unwrap();
        tracks.retain(|o| o["id"] != "00000000-0000-0000-0000-00000010abcd");
        tracks.push(
            json!({"id":"00000000-0000-0000-0000-000000000004","type":"track","x":0,"y":0,
            "x2":4_000_000,"y2":2_000_000,"width":225_000,"layer":"B.Cu","net":"D\"A"}),
        );
        let source = apply(BOARD, &before, &next).unwrap();
        assert!(source.contains(r#"(net 2 "D\"A")"#));
        assert!(source.contains("(members )"));
        assert!(!source.contains("0010ABCD"));
        let data = project(&source);
        assert!(
            data["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["net"] == "D\"A" && o["width"] == 225_000)
        );
        assert!(
            data["objects"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["type"] == "pad" && o["net"] == "D\"A")
        );
    }

    #[test]
    fn idless_board_gains_stable_object_ids_and_uses_named_nets() {
        let raw = r#"(kicad_pcb (version 20260206) (layers (0 "F.Cu" signal))
            (segment (start 0 0) (end 1 0) (width .15) (layer "F.Cu") (net "N")))"#;
        let source = prepare(raw).unwrap();
        assert_eq!(prepare(&source).unwrap(), source);
        let before = project(&source);
        let mut next = before.clone();
        named(&mut next, "track")["net"] = json!("123");
        let changed = apply(&source, &before, &next).unwrap();
        let mut reloaded = project(&changed);
        let t = named(&mut reloaded, "track");
        assert_eq!(t["net"], "123");
        assert_eq!(t["id"], before["objects"][0]["id"]);
        assert!(changed.contains("(net \"123\")"));
        assert!(!changed.contains("(net 1 "));
    }
}
