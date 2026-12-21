//! Restricted edits for candidate branches. Component children are transformed
//! by the native editor, never accepted as independent changes from the agent.
mod taps;
use super::{Policy, Result, digest, engineering, text};
use crate::design::{geometry, routing, stackup};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
pub(super) use taps::{authorize_taps, discover_taps, power_tap};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Patch {
    pub name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) pdn: Vec<super::distribution::Step>,
    #[serde(default)]
    pub(super) updates: Vec<Value>,
    #[serde(default)]
    pub(super) remove_ids: Vec<String>,
    #[serde(default)]
    pub(super) add: Vec<Value>,
}

fn objects(data: &Value) -> impl Iterator<Item = &Value> {
    data["objects"].as_array().into_iter().flatten()
}

fn signal(data: &Value, policy: &Policy, o: &Value) -> Result<String> {
    let net = text(o, "net")?;
    if engineering::is_power_or_ground(data, net)
        || policy.power_distribution.is_some()
            && super::distribution::selected(policy).contains(net)
        || policy.nets.as_ref().is_some_and(|nets| !nets.contains(net))
    {
        return Err(format!("网络 {net} 受保护或超出任务范围"));
    }
    Ok(net.to_owned())
}

pub(super) fn validate_scope(data: &Value, policy: &Policy) -> Result<()> {
    if let Some(nets) = &policy.nets {
        if nets.is_empty() {
            return Err("nets 不能为空".into());
        }
        for net in nets {
            let o = objects(data)
                .find(|o| o["net"] == *net)
                .ok_or_else(|| format!("网络不存在：{net}"))?;
            signal(data, policy, o)?;
        }
    }
    for name in &policy.movable {
        let mut found = objects(data).filter(|o| o["type"] == "footprint" && o["name"] == *name);
        let f = found
            .next()
            .ok_or_else(|| format!("找不到可移动器件 {name}"))?;
        if name.trim().is_empty() || found.next().is_some() || f["locked"] == true {
            return Err(format!("{name} 位号无效、重复或已锁定"));
        }
        if body(f).is_none() {
            return Err(format!("器件 {name} 缺少本体尺寸"));
        }
        movable_nets(data, policy, text(f, "id")?)
            .map_err(|reason| format!("{name} 无法移动，{reason}"))?;
    }
    Ok(())
}

// Ground may follow a signal footprint only when the land is served by
// poured copper alone. Never give the agent edit rights to any ground copper.
pub(super) fn poured_ground(data: &Value, pad: &Value) -> bool {
    let Some(net) = pad["net"].as_str() else {
        return false;
    };
    if !engineering::is_ground(data, net)
        || pad["type"] != "pad"
        || pad["drill"].as_i64().unwrap_or(0) != 0
        || pad["mount"].as_str().is_some_and(|m| m != "smd")
        || pad.get("layers").is_some()
        || pad.get("contours").is_some()
    {
        return false;
    }
    let Ok([x, y]) = xy(pad) else { return false };
    let Some(layer) = pad["layer"].as_str().map(geometry::layer_name) else {
        return false;
    };
    let mut covered = false;
    for o in objects(data).filter(|o| o["net"] == net) {
        let same_layer = o["layer"].as_str().map(geometry::layer_name) == Some(layer);
        if !covered
            && engineering::is_plane(o)
            && same_layer
            && o["filled"] == true
            && o["locked"] != true
        {
            covered |= o["filled_polygons"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|poly| {
                    use clipper2_rust::{Path64, Point64, PointInPolygonResult, point_in_polygon};
                    let Some(points) = poly.as_array() else {
                        return false;
                    };
                    let path: Option<Path64> = points
                        .iter()
                        .map(|p| Some(Point64::new(p[0].as_i64()?, p[1].as_i64()?)))
                        .collect();
                    path.is_some_and(|p| {
                        p.len() >= 3
                            && point_in_polygon(Point64::new(x, y), &p)
                                != PointInPolygonResult::IsOutside
                    })
                });
        }
        if o["type"] == "via" || o["type"] == "track" && same_layer {
            let (contacts, unknown) =
                geometry::connectivity_contacts(&[pad.clone(), o.clone()], &[]);
            if !contacts.is_empty() || !unknown.is_empty() {
                return false;
            }
        }
    }
    covered
}

// A ground-only plane contact may disappear on refill, or accidentally land
// on a via. Connectivity alone cannot distinguish these cases from an intended
// connection. Check the transported land again on the newly filled geometry.
pub(super) fn verify_pours(data: &Value, changes: &Value) -> Result<()> {
    let names: BTreeSet<_> = changes["placements"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["reference"].as_str())
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let ids: BTreeSet<_> = objects(data)
        .filter(|o| {
            o["type"] == "footprint" && o["name"].as_str().is_some_and(|s| names.contains(s))
        })
        .filter_map(|o| o["id"].as_str())
        .collect();
    for pad in objects(data)
        .filter(|o| o["type"] == "pad" && o["parent"].as_str().is_some_and(|id| ids.contains(id)))
    {
        if pad["net"]
            .as_str()
            .is_some_and(|n| engineering::is_ground(data, n))
            && !poured_ground(data, pad)
        {
            return Err(format!("焊盘 {} 未能保持独立的同层铺铜接地", pad["id"]));
        }
    }
    Ok(())
}

fn movable_nets(data: &Value, policy: &Policy, id: &str) -> Result<BTreeSet<String>> {
    let tap = if policy.follow_power_taps {
        objects(data)
            .find(|o| o["id"] == id)
            .and_then(|f| power_tap(data, f))
    } else {
        None
    };
    let mut nets = BTreeSet::new();
    for child in objects(data).filter(|o| o["parent"] == id) {
        if child["locked"] == true {
            return Err("封装包含锁定图元".into());
        }
        if child["net"].as_str().unwrap_or_default().is_empty() {
            continue;
        }
        if child["type"] != "pad" {
            return Err("不能移动带有附属网络走线的器件".into());
        }
        if tap.is_some_and(|(pad, _)| pad["id"] == child["id"])
            || policy.follow_ground_pours && poured_ground(data, child)
        {
            continue;
        }
        nets.insert(signal(data, policy, child)?);
    }
    if nets.is_empty() {
        return Err("不能移动无网络的器件".into());
    }
    Ok(nets)
}

fn coord(o: &Value, k: &str) -> Result<i64> {
    o[k].as_i64()
        .filter(|v| v.unsigned_abs() <= 2_000_000_000)
        .ok_or_else(|| format!("{k} 应为 ±2 m 范围内的纳米整数"))
}
fn xy(o: &Value) -> Result<[i64; 2]> {
    Ok([coord(o, "x")?, coord(o, "y")?])
}

pub(super) fn signature(data: &Value) -> Result<BTreeMap<String, String>> {
    engineering::centerlines(data)
        .into_iter()
        .map(|(net, lines)| Ok((net.to_owned(), digest(&lines)?)))
        .collect()
}

pub(super) fn verify_reroute(
    data: &Value,
    changes: &Value,
    before: &BTreeMap<String, String>,
    after: &BTreeMap<String, String>,
) -> Result<()> {
    for movement in changes["placements"].as_array().into_iter().flatten() {
        let part = objects(data)
            .find(|o| o["type"] == "footprint" && o["name"] == movement["reference"])
            .ok_or("移动器件丢失")?;
        let rerouted = objects(data)
            .filter(|o| o["type"] == "pad" && o["parent"] == part["id"])
            .filter_map(|pad| pad["net"].as_str())
            .any(|net| {
                !engineering::is_power_or_ground(data, net) && before.get(net) != after.get(net)
            });
        if !rerouted {
            return Err(format!("移动 {} 需要同时改变相连网络的走线", part["name"]));
        }
    }
    Ok(())
}

fn basic_track(data: &Value, policy: &Policy, o: &Value) -> Result<String> {
    if o["type"] != "track"
        || o["locked"] == true
        || ["parent", "mid_x", "mid_y", "pts", "points", "layers"]
            .iter()
            .any(|k| o.get(*k).is_some())
        || objects(data).any(|child| child.get("parent") == o.get("id"))
    {
        return Err("仅允许替换未锁定的独立直线走线".into());
    }
    signal(data, policy, o)
}

// Use the placement rectangles where supplied. These are not 3D envelopes.
fn body(o: &Value) -> Option<[f64; 4]> {
    let angle = (o["rotation"].as_i64().unwrap_or(0).rem_euclid(360) as f64).to_radians();
    let (sin, cos) = angle.sin_cos();
    let (w, h) = (o["w"].as_f64()?, o["h"].as_f64()?);
    Some([
        o["x"].as_f64()?,
        o["y"].as_f64()?,
        w * cos.abs() + h * sin.abs(),
        w * sin.abs() + h * cos.abs(),
    ])
}

fn check_placement(data: &Value, moved: &BTreeMap<String, ([i64; 2], i64)>) -> Result<Vec<Value>> {
    let mut placements = vec![];
    for (name, (from, angle)) in moved {
        let f = objects(data)
            .find(|o| o["type"] == "footprint" && o["name"] == *name)
            .ok_or("移动器件丢失")?;
        let [cx, cy, width, height] = body(f).ok_or("移动器件缺少本体尺寸")?;
        if !super::search::inside_board(data, f) {
            return Err(format!("器件 {name} 的本体包围框超出可验证的板框"));
        }
        let new_angle = f["rotation"].as_i64().unwrap_or_default().rem_euclid(360);
        if new_angle == *angle && (cx - from[0] as f64).hypot(cy - from[1] as f64) < 50_000.0 {
            return Err("布局探索需要实际移动至少 0.05 mm".into());
        }
        for other in objects(data).filter(|o| {
            o["type"] == "footprint"
                && o["id"] != f["id"]
                && geometry::layer_name(o["layer"].as_str().unwrap_or("F.Cu"))
                    == geometry::layer_name(f["layer"].as_str().unwrap_or("F.Cu"))
        }) {
            if let Some([ox, oy, ow, oh]) = body(other)
                && (ox - cx).abs() * 2.0 + 0.001 < width + ow
                && (oy - cy).abs() * 2.0 + 0.001 < height + oh
            {
                return Err(format!("器件 {name} 与 {} 本体包围框重叠", other["name"]));
            }
        }
        let mut entry = json!({"reference":name,"from_nm":from,"to_nm":xy(f)?});
        if new_angle != *angle {
            entry["from_deg"] = json!(angle);
            entry["to_deg"] = json!(new_angle);
        }
        placements.push(entry);
    }
    Ok(placements)
}

fn validate_line(
    line: &Value,
    data: &Value,
    policy: &Policy,
    layers: &[String],
    widths: &BTreeSet<(String, i64)>,
) -> Result<()> {
    if !line.as_object().is_some_and(|m| {
        m.keys().all(|k| {
            matches!(
                k.as_str(),
                "id" | "type" | "x" | "y" | "x2" | "y2" | "width" | "layer" | "net"
            )
        })
    }) {
        return Err("新增走线含不支持的属性".into());
    }
    if policy.follow_power_taps && engineering::is_power_or_ground(data, text(line, "net")?) {
        // Only the exact branch matched by taps::verify can pass.
        let face = geometry::layer_name(text(line, "layer")?);
        if line["type"] != "track" || !layers.iter().any(|l| l == face) {
            return Err("电源支接只允许同层直线".into());
        }
        return Ok(());
    }
    let net = basic_track(data, policy, line)?;
    let layer = geometry::layer_name(text(line, "layer")?);
    let width = coord(line, "width")?;
    // A previously unrouted net has no trace to inherit a width from.
    // Only the rule-selected width and actual pad nets are available then.
    let initial = || {
        !objects(data).any(|o| o["net"] == net && o["type"] == "track")
            && objects(data)
                .filter(|o| o["net"] == net && o["type"] == "pad")
                .take(2)
                .count()
                == 2
            && routing::default_width(&data["rules"], &net, layer, 200_000) == width
    };
    if width <= 0
        || xy(line)? == [coord(line, "x2")?, coord(line, "y2")?]
        || !layers.iter().any(|l| l == layer)
        || !engineering::automatic_layer(data, &net, layer)
        || (!widths.contains(&(net.clone(), width)) && !initial())
    {
        return Err("新走线必须位于允许的信号层，沿用同网原线宽或未布网的规则线宽".into());
    }
    Ok(())
}

fn signal_via(data: &Value, policy: &Policy, via: &Value) -> Result<String> {
    let net = signal(data, policy, via)?;
    if !engineering::replaceable_copper(via)
        || objects(data).any(|o| o.get("parent") == via.get("id"))
        || objects(data)
            .filter(|o| o["net"] == net && o["type"] == "pad")
            .take(2)
            .count()
            != 2
    {
        return Err("只允许重布可编辑信号网络的独立过孔".into());
    }
    Ok(net)
}

fn validate_via(data: &Value, policy: &Policy, via: &Value, layers: &[String]) -> Result<String> {
    let net = signal_via(data, policy, via)?;
    xy(via)?;
    let diameter = coord(via, "diameter")?;
    let drill = coord(via, "drill")?;
    if diameter <= drill
        || drill <= 0
        || via["layers"] != json!(layers)
        || via.get("via_type").is_some()
        || via.get("locked").is_some()
        || ["width", "x2", "y2"].iter().any(|k| via.get(k).is_some())
    {
        return Err("新过孔需要有效的通孔层对、外径和孔径".into());
    }
    stackup::check_via(via, layers)?;
    Ok(net)
}

fn validate_update(data: &Value, o: &Value, u: &Value) -> Result<bool> {
    let id = text(o, "id")?;
    let fields = u["changes"].as_object().ok_or("缺少 changes")?;
    for k in fields.keys() {
        if k == "rotation" && o["type"] == "footprint" {
            let a = coord(&u["changes"], k)?;
            let old = o["rotation"].as_i64().unwrap_or_default().rem_euclid(360);
            if !(0..360).contains(&a)
                || (a - old) % 90 != 0
                || objects(data).any(|c| c["parent"] == id && c["type"] != "pad")
            {
                return Err("仅允许纯焊盘封装按 90° 步进旋转".into());
            }
            continue;
        }
        if !(matches!(k.as_str(), "x" | "y")
            || o["type"] == "track" && matches!(k.as_str(), "x2" | "y2"))
        {
            return Err(format!("不能修改任务范围外的属性 {k}"));
        }
        coord(&u["changes"], k)?;
    }
    Ok(fields.iter().any(|(k, v)| o[k] != *v))
}

impl Patch {
    pub(super) fn parse(p: &Value) -> Result<Self> {
        let mut raw = p.clone();
        let map = raw.as_object_mut().ok_or("候选需要变更对象")?;
        for key in ["task_id", "document_id", "expected_revision"] {
            map.remove(key);
        }
        let patch: Self = serde_json::from_value(raw).map_err(|e| format!("候选格式错误：{e}"))?;
        if patch.name.trim().is_empty()
            || patch.name.len() > 240
            || patch.add.len() + patch.updates.len() + patch.remove_ids.len() > 4096
        {
            return Err("候选需提供名称，每次最多 4096 项操作".into());
        }
        Ok(patch)
    }

    pub(super) fn apply(&self, data: &mut Value, policy: &Policy) -> Result<Value> {
        if !self.pdn.is_empty() {
            if self.pdn.len() > 16
                || !self.updates.is_empty()
                || !self.add.is_empty()
                || !self.remove_ids.is_empty()
            {
                return Err("供电方案不能夹带其他编辑，最多同时规划 16 个层".into());
            }
            return super::distribution::apply(data, policy, &self.pdn);
        }
        if super::distribution::compare_only(policy) {
            return Err("独立供电比较不允许普通信号或布局变更".into());
        }
        self.apply_signals(data, policy)
    }
    fn apply_signals(&self, data: &mut Value, policy: &Policy) -> Result<Value> {
        let by_id: HashMap<_, _> = objects(data)
            .filter_map(|o| Some((o["id"].as_str()?, o)))
            .collect();
        let mut moved_taps = vec![];
        let mut branches = vec![];
        let mut changed = BTreeSet::new();
        let mut moved = BTreeMap::new();
        let mut nets = BTreeSet::new();
        let mut widths = BTreeSet::new();
        let layers = stackup::names(data);
        for id in &self.remove_ids {
            let o = by_id.get(id.as_str()).ok_or("待拆走线不存在")?;
            if !changed.insert(id.as_str()) {
                return Err("重复删除图元".into());
            }
            if o["type"] == "via" {
                nets.insert(signal_via(data, policy, o)?);
            } else {
                let net = basic_track(data, policy, o)?;
                widths.insert((net.clone(), o["width"].as_i64().unwrap_or(250_000)));
                nets.insert(net);
            }
        }
        for u in &self.updates {
            let id = text(u, "id")?;
            if !changed.insert(id) {
                return Err("同一对象不能重复修改".into());
            }
            let o = by_id.get(id).ok_or("要移动的图元不存在")?;
            let moves_object = validate_update(data, o, u)?;
            if o["type"] == "footprint" {
                let name = text(o, "name")?;
                if !policy.movable.contains(name) {
                    return Err(format!("未允许移动 {name}"));
                }
                nets.extend(movable_nets(data, policy, id)?);
                if moves_object {
                    if policy.follow_power_taps
                        && let Some((pad, trunk)) = power_tap(data, o)
                    {
                        moved_taps.push((
                            text(pad, "id")?.to_owned(),
                            text(trunk, "id")?.to_owned(),
                            xy(pad)?,
                        ));
                    }
                    moved.insert(
                        name.to_owned(),
                        (
                            xy(o)?,
                            o["rotation"].as_i64().unwrap_or_default().rem_euclid(360),
                        ),
                    );
                }
            } else if o["type"] == "via" && o.get("parent").is_none() {
                nets.insert(signal(data, policy, o)?);
            } else {
                nets.insert(basic_track(data, policy, o)?);
            }
        }
        for line in &self.add {
            let id = text(line, "id")?;
            if by_id.contains_key(id) || !changed.insert(id) {
                return Err("新增走线需要唯一的新 ID".into());
            }
            if line["type"] == "via" {
                nets.insert(validate_via(data, policy, line, &layers)?);
            } else {
                validate_line(line, data, policy, &layers, &widths)?;
                let net = text(line, "net")?;
                if engineering::is_power_or_ground(data, net) {
                    branches.push(line);
                }
                nets.insert(net.to_owned());
            }
        }
        if !self.remove_ids.is_empty() {
            geometry::edit(
                "pcb",
                data,
                "object.remove_many",
                &json!({"ids":self.remove_ids}),
            )?;
        }
        geometry::edit(
            "pcb",
            data,
            "object.update_many",
            &json!({"updates":self.updates}),
        )?;
        taps::verify(data, &moved_taps, branches)?;
        geometry::edit("pcb", data, "object.add_many", &json!({"objects":self.add}))?;
        let placements = check_placement(data, &moved)?;
        Ok(
            json!({"placements":placements,"added":self.add.len(),"removed":self.remove_ids.len(),
            "updated":self.updates.len(),"nets":nets}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> Value {
        json!({"objects":[
            {"type":"footprint","name":"Z1","id":"z","layer":"F.Cu","x":0,"y":0,"w":2_000_000,"h":1_000_000},
            {"type":"pad","id":"a","net":"GND","parent":"z","mount":"smd","layer":"Top Layer","x":0,"y":0,"w":400_000,"h":400_000},
            {"type":"pad","id":"b","net":"S","parent":"z","mount":"smd","layer":"F.Cu","x":1_000_000,"y":0,"w":400_000,"h":400_000},
            {"type":"zone","net":"GND","id":"plane","layer":"F.Cu","filled":true,
                "filled_polygons":[[[-2_000_000,-2_000_000],[2_000_000,-2_000_000],[0,2_000_000]]]}
        ]})
    }

    #[test]
    fn only_plane_connected_signal_parts_may_carry_a_ground_pad() {
        let data = example();
        let scope = Policy {
            movable: BTreeSet::from(["Z1".to_owned()]),
            ..Policy::default()
        };
        assert!(validate_scope(&data, &scope).is_err());
        let scope = Policy {
            follow_ground_pours: true,
            ..scope
        };
        assert!(validate_scope(&data, &scope).is_ok());
        assert_eq!(
            movable_nets(&data, &scope, "z").unwrap(),
            BTreeSet::from(["S".to_owned()])
        );
        let changes = json!({"placements":[{"reference":"Z1"}]});
        assert!(verify_pours(&data, &changes).is_ok());
        for (i, key, value) in [
            (1, "x", json!(4_000_000)),
            (1, "drill", json!(100_000)),
            (3, "layer", json!("B.Cu")),
            (3, "locked", json!(true)),
            (3, "filled", json!(false)),
        ] {
            let mut modified = data.clone();
            modified["objects"][i][key] = value;
            assert!(validate_scope(&modified, &scope).is_err());
            assert!(verify_pours(&modified, &changes).is_err());
        }
        for object in [
            json!({"type":"track","id":"g","net":"GND","x":0,"y":0,"x2":0,"y2":1_000_000,"layer":"F.Cu","width":200_000}),
            json!({"type":"via","id":"g","net":"GND","x":0,"y":0,"diameter":550_000,"drill":250_000,"layers":["F.Cu","B.Cu"]}),
        ] {
            let mut modified = data.clone();
            modified["objects"].as_array_mut().unwrap().push(object);
            assert!(validate_scope(&modified, &scope).is_err());
            assert!(verify_pours(&modified, &changes).is_err());
        }
        for net in ["GND", "VBUS", "3V3", "SW"] {
            let mut modified = data.clone();
            modified["objects"][2]["net"] = json!(net);
            assert!(validate_scope(&modified, &scope).is_err());
        }
    }

    #[test]
    fn rotations_must_be_quarter_turns_on_an_authorized_footprint() {
        let policy = Policy {
            movable: BTreeSet::from(["Z1".to_owned()]),
            follow_ground_pours: true,
            ..Policy::default()
        };
        for (id, angle) in [("a", 90), ("z", 45), ("z", 360), ("z", -90)] {
            let mut data = example();
            let patch = Patch::parse(
                &json!({"name":"invalid","updates":[{"id":id,"changes":{"rotation":angle}}]}),
            )
            .unwrap();
            assert!(patch.apply(&mut data, &policy).is_err());
            assert_eq!(data, example());
        }
    }
}
