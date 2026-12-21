//! Physical constraints shared by interactive editing, routing, pours and DRC.
//! Scope priority is per field. Only the most specific *configured priority*
//! contributes a field. Global and net-class manufacturing floors still apply.
use super::{HashSet, Result, Value, dim, geometry, json, layer, n, routing, rows, text};
use std::collections::{BTreeSet, HashMap};

use crate::design::stackup;
const KINDS: [&str; 4] = ["track", "pad", "via", "zone"];
const DIMENSIONS: [&str; 4] = [
    "min_track_width",
    "max_track_width",
    "preferred_track_width",
    "clearance",
];
fn list<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}
fn array<'a>(v: &'a Value, k: &str) -> Result<&'a [Value]> {
    match v.get(k) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| format!("{k} 必须是数组")),
    }
}
fn contains(v: &Value, k: &str, s: &str) -> bool {
    list(v, k).any(|x| x == s)
}
fn class<'a>(r: &'a Value, net: &str) -> &'a Value {
    list(r, "net_classes")
        .find(|c| contains(c, "nets", net))
        .unwrap_or(&Value::Null)
}
fn matches(s: &Value, c: &Value, net: &str, l: &str) -> bool {
    s["enabled"] != false
        && (s.get("layer").is_none() || s["layer"].as_str().map(geometry::layer_name) == Some(l))
        && (s.get("net_class").is_none() || c["name"] == s["net_class"])
        && (s.get("nets").is_none() || contains(s, "nets", net))
}

#[derive(Clone, Copy)]
struct Resolver<'a> {
    rules: &'a Value,
    class: &'a Value,
    net: &'a str,
    layer: &'a str,
}
impl<'a> Resolver<'a> {
    fn new(r: &'a Value, net: &'a str, l: &'a str) -> Self {
        Self {
            rules: r,
            class: class(r, net),
            net,
            layer: geometry::layer_name(l),
        }
    }
    fn scopes(self) -> impl Iterator<Item = &'a Value> {
        list(self.rules, "scopes").filter(move |s| matches(s, self.class, self.net, self.layer))
    }
    fn winner(self, key: &str) -> Option<&'a Value> {
        self.scopes()
            .filter(|s| s.get(key).is_some())
            .max_by_key(|s| n(s, "priority", 0))
    }
    fn selected(self, key: &str) -> Option<&'a Value> {
        self.winner(key)
            .and_then(|s| s.get(key))
            .or_else(|| self.class.get(key))
            .or_else(|| self.rules.get(key))
    }
    fn value(self, k: &str) -> i64 {
        if k == "preferred_track_width" {
            return self.selected(k).and_then(Value::as_i64).unwrap_or(0);
        }
        let global = n(self.rules, k, 0);
        if self.class.is_null() && self.rules.get("scopes").is_none() {
            return global;
        }
        let scoped = self.winner(k).map_or(0, |s| n(s, k, 0));
        let vals = [global, n(self.class, k, 0), scoped];
        if k == "max_track_width" {
            vals.into_iter().filter(|v| *v > 0).min().unwrap_or(0)
        } else {
            vals.into_iter().max().unwrap_or(0)
        }
    }
    fn via_limit(self) -> Option<u64> {
        [
            self.rules.get("max_vias"),
            self.class.get("max_vias"),
            self.winner("max_vias").and_then(|s| s.get("max_vias")),
        ]
        .into_iter()
        .flatten()
        .filter_map(Value::as_u64)
        .min()
    }
    fn layer_enabled(self) -> bool {
        [
            Some(self.rules),
            Some(self.class),
            self.winner("allowed_layers"),
        ]
        .into_iter()
        .flatten()
        .all(|s| {
            s.get("allowed_layers").is_none()
                || list(s, "allowed_layers")
                    .any(|name| name.as_str().map(geometry::layer_name) == Some(self.layer))
        })
    }
}

pub(in crate::design) fn layer_rule(r: &Value, net: &str, l: &str, key: &str) -> i64 {
    Resolver::new(r, net, l).value(key)
}
pub(in crate::design) fn class_rule(r: &Value, net: &str, key: &str) -> i64 {
    layer_rule(r, net, "", key)
}
// A net-wide quota counts every barrel once. A layer-specific quota
// counts only those that intersect the named foil, including inner spans.
fn via_limits<'a>(rules: &'a Value, net: &str) -> Vec<(Option<&'a str>, u64)> {
    let mut limits = Vec::new();
    if let Some(total) = Resolver::new(rules, net, "").via_limit() {
        limits.push((None, total));
    }
    let scoped: BTreeSet<_> = list(rules, "scopes")
        .filter(|s| s.get("max_vias").is_some())
        .filter_map(|s| s["layer"].as_str().map(geometry::layer_name))
        .collect();
    for l in scoped {
        if let Some(s) = Resolver::new(rules, net, l).winner("max_vias")
            && s.get("layer").is_some()
            && let Some(limit) = s["max_vias"].as_u64()
        {
            limits.push((Some(l), limit));
        }
    }
    limits
}

/// Remaining through holes available to the automatic planner.
pub(in crate::design) fn via_limit(data: &Value, net: &str) -> u64 {
    via_limits(&data["rules"], net)
        .into_iter()
        .chain(super::style::via_budget(&data["rules"], net).map(|v| (None, v)))
        .map(|(layer, limit)| {
            let used = rows(data)
                .filter(|o| {
                    o["type"] == "via"
                        && o["net"] == net
                        && layer.is_none_or(|l| routing::on_layer(o, l))
                })
                .count();
            limit.saturating_sub(used as u64)
        })
        .min()
        .unwrap_or(u64::MAX)
}

pub(super) fn automatic_layer(data: &Value, net: &str, l: &str) -> bool {
    automatic(data, Resolver::new(&data["rules"], net, l))
}
fn automatic(data: &Value, resolver: Resolver<'_>) -> bool {
    if !resolver.layer_enabled() {
        return false;
    }
    // A plane may be deliberately opened to an automatic signal route.
    if resolver.selected("allowed_layers").is_some() {
        return true;
    }
    !list(data, "layers").any(|row| {
        row["name"].as_str().map(geometry::layer_name) == Some(resolver.layer)
            && matches!(row["role"].as_str(), Some("power" | "ground"))
    })
}

pub(in crate::design) fn allowed_layer(r: &Value, net: &str, l: &str) -> bool {
    Resolver::new(r, net, l).layer_enabled()
}
pub(in crate::design) fn pair_clearance(
    r: &Value,
    net_a: &str,
    a: &str,
    net_b: &str,
    b: &str,
    l: &str,
) -> i64 {
    let mut gap = layer_rule(r, net_a, l, "clearance").max(layer_rule(r, net_b, l, "clearance"));
    for row in list(r, "clearance_matrix") {
        if (row["a"] == a && row["b"] == b) || (row["a"] == b && row["b"] == a) {
            gap = gap.max(n(row, "clearance", 0));
        }
    }
    if a == "track" && b == "track" {
        if net_a != net_b {
            for g in list(r, "routing_groups")
                .filter(|g| contains(g, "nets", net_a) && contains(g, "nets", net_b))
            {
                gap = gap.max(n(g, "min_gap", 0));
            }
        }
        for pair in list(r, "differential_pairs") {
            if (pair["positive"] == net_a && pair["negative"] == net_b)
                || (pair["positive"] == net_b && pair["negative"] == net_a)
            {
                gap = gap.max(n(pair, "min_gap", 0));
            }
        }
    }
    gap
}
pub(in crate::design) fn broad_gap(r: &Value) -> i64 {
    let gap = ["net_classes", "scopes", "clearance_matrix"]
        .into_iter()
        .flat_map(|k| list(r, k))
        .map(|s| n(s, "clearance", 0))
        .fold(n(r, "clearance", 0), i64::max);
    list(r, "differential_pairs")
        .chain(list(r, "routing_groups"))
        .map(|p| n(p, "min_gap", 0))
        .fold(gap, i64::max)
}
pub(super) fn report(r: &Value, p: &Value, data: &Value) -> Result<Value> {
    let copper = stackup::names(data);
    let net = text(p, "net")?;
    let l = geometry::layer_name(p["layer"].as_str().unwrap_or("F.Cu"));
    if stackup::index(l, &copper).is_none() {
        return Err("请选择板上有效铜层".into());
    }
    let solver = Resolver::new(r, net, l);
    let mut scopes: Vec<_> = solver.scopes().collect();
    scopes.sort_by_key(|s| std::cmp::Reverse(n(s, "priority", 0)));
    let names: Vec<_> = scopes.iter().map(|s| &s["name"]).collect();
    let layers: Vec<_> = copper.iter().filter(|l| allowed_layer(r, net, l)).collect();
    let automatic_layers: Vec<_> = layers
        .iter()
        .filter(|l| automatic(data, Resolver::new(r, net, l)))
        .collect();
    let mut effective = json!({"allowed_layers":layers,"automatic_layers":automatic_layers,"max_vias":solver.via_limit()});
    let mut selected = json!({});
    for k in DIMENSIONS.into_iter().chain(["allowed_layers", "max_vias"]) {
        if DIMENSIONS.contains(&k) {
            effective[k] = json!(solver.value(k));
        }
        if let Some(s) = solver.winner(k) {
            selected[k] = s["name"].clone();
        }
    }
    Ok(
        json!({"net":net,"layer":l,"net_class":solver.class["name"],"matched_scopes":names,"selected_scopes":selected,"effective":effective}),
    )
}

fn validate_fields(s: &Value) -> Result<()> {
    for key in DIMENSIONS {
        if dim(s, key, 0)? < 0 {
            return Err(format!("{key} 不能为负数"));
        }
    }
    if s.get("max_vias")
        .is_some_and(|v| v.as_u64().is_none_or(|x| x > 1_000_000))
    {
        return Err("过孔上限必须为 0 到 1000000 的整数".into());
    }
    if s.get("allowed_layers").is_some() {
        let mut seen = HashSet::new();
        for l in array(s, "allowed_layers")? {
            let name = l.as_str().unwrap_or_default();
            if !stackup::is_copper(name) || !seen.insert(geometry::layer_name(name)) {
                return Err("布线层必须为不重复的有效铜层".into());
            }
        }
        if seen.is_empty() {
            return Err("请至少选择一个布线层".into());
        }
    }
    let lo = n(s, "min_track_width", 0);
    let hi = n(s, "max_track_width", 0);
    let pref = n(s, "preferred_track_width", 0);
    if (hi > 0 && hi < lo.max(pref)) || (pref > 0 && pref < lo) {
        return Err("线宽需要满足最小值 ≤ 推荐值 ≤ 最大值".into());
    }
    Ok(())
}
fn check_bool(r: &Value, k: &str) -> Result<()> {
    if r.get(k).is_some_and(|v| !v.is_boolean()) {
        return Err(format!("{k} 必须为布尔值"));
    }
    Ok(())
}
pub(super) fn validate(r: &Value, layers: &[String]) -> Result<()> {
    validate_fields(r)?;
    for k in [
        "avoid_acute_angles",
        "avoid_right_angles",
        "pair_channel_protection",
        "forbid_via_in_pad",
    ] {
        check_bool(r, k)?;
    }
    for k in [
        "same_net_clearance",
        "min_segment_length",
        "pair_channel_clearance",
    ] {
        if dim(r, k, 0)? < 0 {
            return Err(format!("{k} 不能为负数"));
        }
    }
    let mut known = BTreeSet::from([""]);
    let mut names = HashSet::new();
    for c in array(r, "net_classes")? {
        validate_fields(c)?;
        names.insert(text(c, "name")?);
        known.extend(list(c, "nets").filter_map(Value::as_str));
    }
    let mut scope_names = HashSet::new();
    for s in array(r, "scopes")? {
        if !scope_names.insert(text(s, "name")?) {
            return Err("作用域规则名称不能重复".into());
        }
        check_bool(s, "enabled")?;
        dim(s, "priority", 0)?;
        validate_fields(s)?;
        if s.get("layer")
            .is_some_and(|l| !stackup::is_copper(l.as_str().unwrap_or_default()))
        {
            return Err("作用域层应为有效铜层".into());
        }
        if s.get("net_class").is_some() && !names.contains(text(s, "net_class")?) {
            return Err("作用域引用的网络类不存在".into());
        }
        if s.get("nets").is_some() {
            let nets = array(s, "nets")?;
            let mut unique = HashSet::new();
            if nets.is_empty() {
                return Err("作用域网络列表不能为空".into());
            }
            for net in nets {
                let net = net
                    .as_str()
                    .filter(|n| !n.trim().is_empty())
                    .ok_or("作用域网络名不能为空")?;
                if !unique.insert(net) {
                    return Err("作用域含重复网络".into());
                }
                known.insert(net);
            }
        }
    }
    for net in known {
        let mut allowed = false;
        for l in layers {
            let solver = Resolver::new(r, net, l);
            let mut keys = HashSet::new();
            for s in solver.scopes() {
                for key in DIMENSIONS.into_iter().chain(["max_vias", "allowed_layers"]) {
                    if s.get(key).is_some() && !keys.insert((n(s, "priority", 0), key)) {
                        return Err(format!("网络 {net} 在 {l} 的 {key} 有同优先级规则冲突"));
                    }
                }
            }
            if !solver.layer_enabled() {
                continue;
            }
            allowed = true;
            let max = solver.value("max_track_width");
            let min = solver.value("min_track_width");
            let pref = solver.value("preferred_track_width");
            if max > 0 && min > max || pref > 0 && (pref < min || max > 0 && pref > max) {
                return Err(format!("网络 {net} 在 {l} 的线宽约束互相冲突"));
            }
        }
        if !allowed {
            return Err(format!("网络 {net} 没有可用布线层"));
        }
    }
    let mut seen = HashSet::new();
    for row in array(r, "clearance_matrix")? {
        let (a, b) = (text(row, "a")?, text(row, "b")?);
        if !KINDS.contains(&a) || !KINDS.contains(&b) || !seen.insert((a.min(b), a.max(b))) {
            return Err("无效或重复的间距矩阵项".into());
        }
        if dim(row, "clearance", -1)? < 0 {
            return Err("间距矩阵缺少有效间距".into());
        }
    }
    validate_pairs(r)
}

fn validate_pairs(r: &Value) -> Result<()> {
    let mut used = HashSet::new();
    let mut pairs = HashSet::new();
    for p in array(r, "differential_pairs")? {
        if !pairs.insert(text(p, "name")?)
            || !used.insert(text(p, "positive")?)
            || !used.insert(text(p, "negative")?)
        {
            return Err("差分对名称和所使用网络必须各自唯一".into());
        }
        for key in ["min_gap", "max_gap", "max_skew", "max_uncoupled"] {
            if dim(p, key, 0)? < 0 {
                return Err(format!("{key} 不能为负数"));
            }
        }
        if p.get("max_gap").is_some() && n(p, "max_gap", 0) < n(p, "min_gap", 0) {
            return Err("差分最大间距不能小于最小间距".into());
        }
        if p.get("max_uncoupled").is_some() && p.get("max_gap").is_none() {
            return Err("检查未耦合长度需要设置最大间距".into());
        }
        if p.get("reference_net").is_some() {
            let reference = text(p, "reference_net")?;
            if p["positive"] == reference || p["negative"] == reference {
                return Err("参考网络不能为差分正负线".into());
            }
        }
    }
    Ok(())
}

pub(super) fn audit(data: &Value, out: &mut Vec<Value>) {
    let rules = &data["rules"];
    let mut vias = HashMap::<&str, Vec<&Value>>::new();
    for o in rows(data) {
        let net = o["net"].as_str().unwrap_or_default();
        if o["type"] == "via" {
            vias.entry(net).or_default().push(o);
        } else if o["type"] == "track" {
            let l = layer(o);
            let solver = Resolver::new(rules, net, l);
            let max = solver.value("max_track_width");
            if max > 0 && n(o, "width", 250_000) > max {
                out.push(json!({"code":"MAX_TRACK_WIDTH","severity":"error","object_id":o["id"],"net":net,"required_nm":max,"actual_nm":o["width"],"message":format!("网络 {net} 走线宽度超过上限 {max} nm")}));
            }
            if !solver.layer_enabled() {
                out.push(json!({"code":"ROUTING_LAYER","severity":"error","object_id":o["id"],"net":net,"message":format!("网络 {net} 不允许在 {l} 走线")}));
            }
        }
    }
    let mut nets: Vec<_> = vias.into_iter().collect();
    nets.sort_by_key(|(net, _)| *net);
    for (net, v) in nets {
        for (face, limit) in via_limits(rules, net) {
            let hits: Vec<_> = v
                .iter()
                .filter(|o| face.is_none_or(|l| routing::on_layer(o, l)))
                .collect();
            if hits.len() as u64 > limit {
                let scope = face.map_or(String::new(), |l| format!("在 {l} "));
                out.push(json!({"severity":"error","code":"VIA_COUNT","object_id":hits[limit as usize]["id"],"net":net,"layer":face,
                  "actual":hits.len(),"required":limit,"message":format!("网络 {net} {scope}共有 {} 个过孔，超过上限 {limit}",hits.len())}));
            }
        }
    }
}
