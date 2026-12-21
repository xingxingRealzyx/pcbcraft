//! Physical copper order. File and UI layer IDs are never used as z indices.
use super::{Document, geometry};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;
pub const MAX_COPPER: usize = 64;

/// Stable names independent of the display order, including an empty inner plane.
pub fn canonical(count: usize) -> Vec<String> {
    if !(1..=MAX_COPPER).contains(&count) {
        return Vec::new();
    }
    let mut names = vec!["F.Cu".into()];
    if count > 1 {
        names.extend((1..count - 1).map(|i| format!("In{i}.Cu")));
        names.push("B.Cu".into());
    }
    names
}

/// Physical sort key. The bottom is always last, regardless of the inner count.
pub fn ordinal(name: &str) -> Option<usize> {
    match geometry::layer_name(name) {
        "F.Cu" => Some(0),
        "B.Cu" => Some(MAX_COPPER - 1),
        other => {
            let n = other.strip_prefix("In")?.strip_suffix(".Cu")?;
            if n.starts_with('0') || !n.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            n.parse().ok().filter(|n| (1..MAX_COPPER - 1).contains(n))
        }
    }
}

pub fn is_copper(name: &str) -> bool {
    ordinal(name).is_some()
}

fn name(v: &Value) -> Option<&str> {
    v.as_str().or_else(|| v["name"].as_str())
}

fn declared(data: &Value) -> impl Iterator<Item = &Value> {
    data["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| name(v).is_some_and(|s| geometry::layer_name(s).ends_with(".Cu")))
}

pub fn names(data: &Value) -> Vec<String> {
    let mut layers: Vec<_> = declared(data)
        .filter_map(name)
        .map(|s| geometry::layer_name(s).to_owned())
        .collect();
    if layers.is_empty() && data["imported_kicad"] != true {
        return canonical(2);
    }
    if data["imported_kicad"] == true {
        layers.sort_by_key(|s| ordinal(s).unwrap_or(MAX_COPPER));
    }
    layers
}

pub fn index(name: &str, layers: &[String]) -> Option<usize> {
    let key = geometry::layer_name(name);
    layers.iter().position(|l| geometry::layer_name(l) == key)
}

/// Inclusive extent of a connected barrel. Disjoint SMD pad stacks are
/// resolved by `active_layers` in the connectivity engine, not by this extent.
pub fn span(o: &Value, layers: &[String]) -> Option<(usize, usize)> {
    let last = layers.len().checked_sub(1)?;
    let pair = |a: &str, b: &str| {
        let (i, j) = (index(a, layers)?, index(b, layers)?);
        Some((i.min(j), i.max(j)))
    };
    if let Some(end) = o["end_layer"].as_str() {
        return pair(o["layer"].as_str().unwrap_or("F.Cu"), end);
    }
    if let Some(list) = o["layers"].as_array().filter(|v| !v.is_empty()) {
        if list.iter().any(|l| l == "*.Cu" || l == "F&B.Cu") {
            return Some((0, last));
        }
        let mut ids = list.iter().filter_map(|l| index(l.as_str()?, layers));
        let first = ids.next()?;
        return Some(ids.fold((first, first), |(a, b), i| (a.min(i), b.max(i))));
    }
    if o["type"] == "via"
        || (o["type"] == "pad" && (o["plated"] == true || o["drill"].as_i64().unwrap_or(0) > 0))
    {
        return Some((0, last));
    }
    let i = index(o["layer"].as_str().unwrap_or("F.Cu"), layers)?;
    Some((i, i))
}

fn metadata<'a>(data: &'a Value, layer: &str) -> Option<&'a Value> {
    declared(data)
        .find(|v| name(v).is_some_and(|s| geometry::layer_name(s) == geometry::layer_name(layer)))
}

pub fn copper_nm(data: &Value, layer: &str) -> Option<i64> {
    metadata(data, layer)?["copper_nm"].as_i64()
}

/// Row k describes the dielectric between k-1 and k.
pub(super) fn dielectric_er(data: &Value, layers: &[String], fallback: f64) -> Vec<f64> {
    layers
        .iter()
        .map(|l| {
            metadata(data, l)
                .and_then(|r| r["er"].as_f64())
                .unwrap_or(fallback)
        })
        .collect()
}

/// Equivalent permittivity for dielectric slabs in series.
pub(super) fn effective_er(depths: &[i64], er: &[f64], i: usize, j: usize) -> f64 {
    let (lo, hi) = (i.min(j), i.max(j));
    if lo == hi {
        return er[i];
    }
    let weighted: f64 = (lo + 1..=hi)
        .map(|k| (depths[k] - depths[k - 1]) as f64 / er[k])
        .sum();
    (depths[hi] - depths[lo]) as f64 / weighted
}

pub fn positions_nm(data: &Value, layers: &[String]) -> Vec<i64> {
    let thickness = data["board_thickness_nm"]
        .as_i64()
        .unwrap_or_else(|| default_thickness(layers.len()));
    let intervals = i64::try_from(layers.len().saturating_sub(1).max(1)).unwrap_or(1);
    layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            metadata(data, l)
                .and_then(|v| v["z_nm"].as_i64())
                .unwrap_or_else(|| {
                    thickness
                        .saturating_mul(i64::try_from(i).unwrap_or_default())
                        .saturating_add(intervals / 2)
                        / intervals
                })
        })
        .collect()
}

fn count(v: &Value) -> Result<usize> {
    v.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (2..=MAX_COPPER).contains(n) && n % 2 == 0)
        .ok_or_else(|| "layer_count 必须是 2 到 64 的偶数".into())
}

fn check_profile(data: &Value, layers: &[String]) -> Result<()> {
    if layers.is_empty() || layers.len() > MAX_COPPER || layers != canonical(layers.len()) {
        return Err("铜层须按 F.Cu、连续编号的内层、B.Cu 排列，最多 64 层".into());
    }
    let thickness = data["board_thickness_nm"]
        .as_i64()
        .unwrap_or_else(|| default_thickness(layers.len()));
    if !(1..=100_000_000).contains(&thickness) {
        return Err("板厚超出范围".into());
    }
    let mut depths = 0;
    for layer in declared(data) {
        for (key, max) in [("copper_nm", 1_000_000), ("z_nm", thickness)] {
            if layer.get(key).is_some_and(|v| {
                v.as_i64()
                    .is_none_or(|n| n > max || n < i64::from(key == "copper_nm"))
            }) {
                return Err(format!("叠层 {key} 超出范围，请使用整数纳米"));
            }
        }
        if layer
            .get("role")
            .is_some_and(|v| !matches!(v.as_str(), Some("signal" | "power" | "ground" | "mixed")))
        {
            return Err("铜层 role 需为 signal、power、ground 或 mixed".into());
        }
        if layer
            .get("er")
            .is_some_and(|v| v.as_f64().is_none_or(|x| !(1.0..=20.0).contains(&x)))
        {
            return Err("介电常数 er 须为 1 至 20".into());
        }
        depths += usize::from(layer.get("z_nm").is_some());
    }
    let z = positions_nm(data, layers);
    if (depths > 0 && depths != layers.len())
        || z[0] != 0
        || (z.len() > 1 && z.last() != Some(&thickness))
        || z.windows(2).any(|v| v[1] <= v[0])
    {
        return Err("铜层 z_nm 必须全部指定并从 0 递增至板厚，或全部留空以等距分布".into());
    }
    for (i, pair) in z.windows(2).enumerate() {
        let copper = |j: usize| {
            let t = copper_nm(data, &layers[j])
                .or_else(|| data["rules"]["stackup"]["thickness"].as_i64())
                .unwrap_or(35_000);
            if j == 0 || j + 1 == layers.len() {
                2 * t
            } else {
                t
            }
        };
        if copper(i) + copper(i + 1) >= 2 * (pair[1] - pair[0]) {
            return Err(format!(
                "{} 与 {} 铜厚重叠，请增加层间距",
                layers[i],
                layers[i + 1]
            ));
        }
    }
    Ok(())
}

pub(crate) fn check_via(o: &Value, layers: &[String]) -> Result<()> {
    let (a, b) = span(o, layers).ok_or("过孔未指定有效的层对")?;
    if a == b {
        return Err("过孔需要连接两个不同的铜层".into());
    }
    if let Some(scope) = o["layers"].as_array() {
        if scope.is_empty()
            || scope.iter().any(|l| l == "*.Cu" || l == "F&B.Cu")
                && (a != 0 || b + 1 != layers.len())
        {
            return Err("过孔范围与层对不一致".into());
        }
        let ids: Vec<_> = scope
            .iter()
            .filter_map(|v| index(v.as_str()?, layers))
            .collect();
        if !scope.iter().any(|l| l == "*.Cu" || l == "F&B.Cu")
            && (ids.iter().min() != Some(&a) || ids.iter().max() != Some(&b))
        {
            return Err("过孔的 layers 和起止层不一致".into());
        }
    }
    let touches = (a == 0, b + 1 == layers.len());
    let valid = match o.get("via_type").map(Value::as_str) {
        None => true,
        Some(Some("through")) => touches.0 && touches.1,
        Some(Some("blind")) => touches.0 != touches.1,
        Some(Some("buried")) => !touches.0 && !touches.1,
        Some(Some("micro")) => a + 1 == b,
        _ => false,
    };
    if !valid {
        return Err("过孔类别与起止铜层不匹配".into());
    }
    Ok(())
}

fn check_references(data: &Value, layers: &[String]) -> Result<()> {
    let exists = |s: &str| index(s, layers).is_some();
    for o in data["objects"].as_array().into_iter().flatten() {
        let ty = o["type"].as_str().unwrap_or("");
        let id = o["id"].as_str().unwrap_or("?");
        let main = o["layer"].as_str().unwrap_or("F.Cu");
        if ty == "footprint"
            && is_copper(main)
            && !matches!(geometry::layer_name(main), "F.Cu" | "B.Cu")
        {
            return Err(format!("图元 {id} 的封装仅可放在外层"));
        }
        let check = |s: &str| {
            if !exists(s) {
                return Err(format!("图元 {id} 引用了叠层外的铜层 {s}"));
            }
            Ok(())
        };
        if geometry::layer_name(main).ends_with(".Cu")
            || matches!(ty, "track" | "zone" | "via")
            || (ty == "pad" && o["plated"] != false && o["mount"] != "np_thru_hole")
        {
            check(main)?;
        }
        if matches!(ty, "track" | "zone")
            && (o.get("end_layer").is_some()
                || o.get("layers").is_some_and(|v| {
                    v.as_array().is_none_or(|ls| {
                        ls.len() != 1
                            || ls[0].as_str().map(geometry::layer_name)
                                != Some(geometry::layer_name(main))
                    })
                }))
        {
            return Err(format!("图元 {id} 的走线或铜区只能属于一个铜层"));
        }
        if let Some(end) = o.get("end_layer") {
            check(end.as_str().ok_or("end_layer 需要铜层名")?)?;
        }
        if let Some(list) = o.get("layers") {
            for l in list.as_array().ok_or("图元 layers 必须为数组")? {
                let s = l.as_str().ok_or("图元层必须为字符串")?;
                if !matches!(s, "*.Cu" | "F&B.Cu")
                    && (ty == "via" || geometry::layer_name(s).ends_with(".Cu"))
                {
                    check(s)?;
                }
            }
        }
        if ty == "via" {
            check_via(o, layers).map_err(|e| format!("图元 {id} {e}"))?;
        }
    }
    validate_rules(&data["rules"], layers)
}

pub(super) fn validate_rules(rules: &Value, layers: &[String]) -> Result<()> {
    let entries = [
        &rules["scopes"],
        &rules["net_classes"],
        &rules["width_policy"]["regions"],
    ]
    .into_iter()
    .filter_map(Value::as_array)
    .flatten();
    let check = |v: &Value| {
        if let Some(l) = v.as_str()
            && index(l, layers).is_none()
        {
            return Err(format!("设计规则引用了未启用的铜层 {l}"));
        }
        Ok(())
    };
    for rule in std::iter::once(rules).chain(entries) {
        check(&rule["layer"])?;
        for l in rule["allowed_layers"].as_array().into_iter().flatten() {
            check(l)?;
        }
    }
    Ok(())
}

pub fn validate(data: &Value) -> Result<()> {
    let layers = names(data);
    if data["imported_kicad"] == true {
        if !(1..=MAX_COPPER).contains(&layers.len()) {
            return Err("导入板铜层数超出范围".into());
        }
        return Ok(());
    }
    check_profile(data, &layers)?;
    check_references(data, &layers)
}

pub fn default_thickness(count: usize) -> i64 {
    1_600_000.max(i64::try_from(count.min(MAX_COPPER)).unwrap_or(2) * 75_000)
}

pub(super) fn profile(data: &Value) -> Value {
    let layers = names(data);
    let heights = positions_nm(data, &layers);
    let rows = layers
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let mut row = metadata(data, l)
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or_else(|| json!({}));
            row["name"] = json!(l);
            row["index"] = json!(i + 1);
            row["z_nm"] = json!(heights[i]);
            row["gap_nm"] = if i > 0 {
                json!(heights[i] - heights[i - 1])
            } else {
                Value::Null
            };
            row["role"] = json!(row["role"].as_str().unwrap_or("signal"));
            row["copper_nm"] = json!(
                copper_nm(data, l)
                    .or_else(|| data["rules"]["stackup"]["thickness"].as_i64())
                    .unwrap_or(35_000)
            );
            row["er"] = json!(
                row["er"]
                    .as_f64()
                    .or_else(|| data["rules"]["stackup"]["er"].as_f64())
                    .unwrap_or(4.3)
            );
            row
        })
        .collect::<Vec<_>>();
    json!({"layer_count":layers.len(),"layers":rows,"board_thickness_nm":data["board_thickness_nm"].as_i64().unwrap_or_else(||default_thickness(layers.len())),
        "even_spacing":!declared(data).any(|l|l.get("z_nm").is_some()),"imported":data["imported_kicad"]==true})
}

pub(super) fn configure(data: &mut Value, p: &Value) -> Result<()> {
    // The reader also accepts historical stacks. Creation and resizing always
    // use the same even-count rule, including explicit layer tables.
    let n = p.get("layer_count").map(count).transpose()?;
    let custom = p.get("layers");
    if let Some(layers) = custom {
        let rows = layers.as_array().ok_or("layers 须为数组")?;
        if rows.is_empty() {
            return Err("叠层需要 2 至 64 个偶数铜层".into());
        }
        if rows
            .iter()
            .any(|l| name(l).is_none_or(|s| s.trim().is_empty()))
        {
            return Err("图层需要非空名称".into());
        }
        data["layers"] = layers.clone();
        for row in data["layers"].as_array_mut().unwrap() {
            if let Some(obj) = row.as_object_mut() {
                obj.remove("index");
                obj.remove("gap_nm");
            }
        }
        let actual = count(&json!(declared(data).count()))?;
        if n.is_some_and(|n| n != actual) {
            return Err("layer_count 与 layers 铜层数量不一致".into());
        }
    } else if let Some(n) = n {
        let same = names(data).len() == n;
        let mut layers: Vec<_> = canonical(n)
            .iter()
            .map(|s| {
                let mut row = metadata(data, s)
                    .filter(|v| v.is_object())
                    .cloned()
                    .unwrap_or_else(|| json!({"role":"signal"}));
                row["name"] = json!(s);
                if !same {
                    row.as_object_mut().unwrap().remove("z_nm");
                }
                row
            })
            .collect();
        layers.extend(
            data["layers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|v| name(v).is_some_and(|s| !geometry::layer_name(s).ends_with(".Cu")))
                .cloned(),
        );
        data["layers"] = Value::Array(layers);
    }
    if let Some(thickness) = p.get("board_thickness_nm") {
        data["board_thickness_nm"] = thickness.clone();
    } else if n.is_some() || custom.is_some() {
        let floor = default_thickness(names(data).len());
        if data.get("board_thickness_nm").is_none()
            || n.is_some()
                && custom.is_none()
                && floor > 1_600_000
                && data["board_thickness_nm"]
                    .as_i64()
                    .is_some_and(|v| v < floor)
        {
            data["board_thickness_nm"] = json!(floor);
        }
    }
    Ok(())
}

/// When a stack changes, a plated barrel still runs between its original
/// endpoints. Refresh any expanded cached list, never retarget a missing end.
pub(super) fn refresh_vias(before: &Value, after: &mut Value) -> Result<()> {
    if before["layers"] == after["layers"] {
        return Ok(());
    }
    let old = names(before);
    let new = names(after);
    check_profile(after, &new)?;
    if old == new {
        return Ok(());
    }
    for o in after["objects"]
        .as_array_mut()
        .into_iter()
        .flatten()
        .filter(|o| o["type"] == "via")
    {
        let (a, b) = span(o, &old).ok_or("原过孔层对无效")?;
        let i = index(&old[a], &new).ok_or_else(|| format!("过孔 {} 占用 {}", o["id"], old[a]))?;
        let j = index(&old[b], &new).ok_or_else(|| format!("过孔 {} 占用 {}", o["id"], old[b]))?;
        if o.get("layers").is_some() {
            o["layers"] = json!(new[i..=j]);
        }
        if o.get("via_type").is_none()
            && (a == 0, b + 1 == old.len()) != (i == 0, j + 1 == new.len())
        {
            return Err("层数变化会改变过孔类型".into());
        }
    }
    Ok(())
}

pub(super) fn request(doc: &mut Document, method: &str, p: &Value) -> Result<Value> {
    if doc.file.kind != "pcb" {
        return Err("叠层操作需要 PCB 文档".into());
    }
    let (mut report, committed) = if method == "board.stackup" {
        (profile(&doc.file.data), false)
    } else {
        doc.writable()?;
        if doc.kicad_source.is_some() {
            return Err("请在原生板上修改铜层结构".into());
        }
        let preview = p
            .get("preview")
            .map_or(Some(false), Value::as_bool)
            .ok_or("preview 必须为布尔值")?;
        if !["layer_count", "layers", "board_thickness_nm"]
            .iter()
            .any(|k| p.get(*k).is_some())
        {
            return Err("请指定层数、叠层或板厚".into());
        }
        let mut data = doc.file.data.clone();
        configure(&mut data, p)?;
        refresh_vias(&doc.file.data, &mut data)?;
        let (data, _) = doc.prepare_change(data)?;
        let mut report = profile(&data);
        report["previous_layer_count"] = json!(names(&doc.file.data).len());
        let changed = data != doc.file.data;
        if !preview && changed {
            doc.publish_change(data, None)?;
        }
        report["changed"] = json!(changed);
        (report, changed && !preview)
    };
    report["document_id"] = json!(doc.id);
    report["revision"] = json!(doc.file.revision);
    report["committed"] = json!(committed);
    Ok(report)
}
