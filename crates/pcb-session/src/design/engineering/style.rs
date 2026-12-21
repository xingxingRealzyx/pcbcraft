//! Optional routing intent on top of fabrication rules. The router and DRC
//! share one inspector. Reports use its oriented walks even without a policy.
mod finish;
mod footprint;
mod inspect;
mod parallel;
mod report;
pub(super) use finish::optimize;
pub(super) use report::report;

use super::{Result, Value, end, geometry, json, layer, n, routing, rows, text, width, xy};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use width::paths::{Step, Walk};
type Point = [i64; 2];

fn list<'a>(v: &'a Value, k: &str) -> impl Iterator<Item = &'a Value> {
    v[k].as_array().into_iter().flatten()
}

fn fields(v: &Value, scoped: bool) -> Result<()> {
    for (k, val) in v.as_object().ok_or("布线风格需要参数对象")? {
        let valid = match k.as_str() {
            "nets" if scoped => val.as_array().is_some_and(|a| !a.is_empty()),
            "overrides" | "waivers" if !scoped => val.is_array(),
            "severity" => val == "error" || val == "warning",
            "octilinear"
            | "uniform_width"
            | "via_straight"
            | "pad_exit_orthogonal"
            | "avoid_pad_rows" => val.is_boolean(),
            "min_segment_nm"
            | "neck_max_nm"
            | "min_layer_run_nm"
            | "grid_nm"
            | "body_edge_nm"
            | "pad_grid_nm"
            | "parallel_min_overlap_nm" => val.as_u64().is_some_and(|v| v <= 2_000_000_000),
            "max_vias" => val.as_u64().is_some_and(|v| v <= 1_000_000),
            "min_bend_deg" => val.as_f64().is_some_and(|v| (0.0..=180.0).contains(&v)),
            "parallel_gap_widths" => val.as_f64().is_some_and(|v| (0.0..=100.0).contains(&v)),
            "max_detour_ratio" => val.as_f64().is_some_and(|v| (1.0..=1000.0).contains(&v)),
            _ => false,
        };
        if !valid {
            return Err(format!("routing_style 参数 {k} 无效"));
        }
    }
    Ok(())
}
pub(super) fn validate(rules: &Value) -> Result<()> {
    let Some(s) = rules.get("routing_style") else {
        return Ok(());
    };
    fields(s, false)?;
    let mut nets = BTreeSet::new();
    for r in list(s, "overrides") {
        fields(r, true)?;
        if list(r, "nets").next().is_none()
            || list(r, "nets").any(|v| {
                v.as_str()
                    .is_none_or(|k| k.trim().is_empty() || !nets.insert(k))
            })
        {
            return Err("布线风格覆盖需要 nets，网络名不能为空或重复".into());
        }
    }
    let mut seen = BTreeSet::new();
    for w in list(s, "waivers") {
        let code = text(w, "code")?;
        text(w, "reason")?;
        if !matches!(
            code,
            "STYLE_ANGLE"
                | "STYLE_BEND"
                | "STYLE_SHORT"
                | "STYLE_GRID"
                | "STYLE_WIDTH"
                | "STYLE_LAYER_RUN"
                | "STYLE_VIA_EXIT"
                | "STYLE_PAD_EXIT"
                | "STYLE_DETOUR"
                | "STYLE_VIA_COUNT"
                | "STYLE_PARALLEL"
                | "STYLE_PAD_ROW"
                | "STYLE_BODY_EDGE"
        ) || w.as_object().is_none_or(|m| m.len() != 4)
            || !seen.insert((text(w, "net")?, text(w, "object_id")?, code))
        {
            return Err("风格例外需要有效且不重复的 code、net、object_id 及 reason".into());
        }
    }
    Ok(())
}
pub(super) fn settings(rules: &Value, net: &str) -> Value {
    let style = &rules["routing_style"];
    let mut resolved = serde_json::Map::new();
    let scope = list(style, "overrides").find(|r| list(r, "nets").any(|name| name == net));
    for source in std::iter::once(style).chain(scope) {
        if let Some(map) = source.as_object() {
            for (k, v) in map {
                if !matches!(k.as_str(), "nets" | "overrides" | "waivers") {
                    resolved.insert(k.clone(), v.clone());
                }
            }
        }
    }
    Value::Object(resolved)
}

pub(super) fn via_budget(rules: &Value, net: &str) -> Option<u64> {
    rules.get("routing_style")?;
    let cfg = settings(rules, net);
    (cfg["severity"] != "warning")
        .then_some(cfg["max_vias"].as_u64())
        .flatten()
}

#[derive(Default)]
struct Net<'a> {
    tracks: BTreeMap<&'a str, Vec<&'a Value>>,
    pads: Vec<&'a Value>,
    vias: Vec<&'a Value>,
}
impl<'a> Net<'a> {
    fn walks(&self) -> Vec<Walk<'a>> {
        self.tracks
            .values()
            .flat_map(|tracks| {
                width::paths::from_contacts(tracks, self.pads.iter().chain(&self.vias).copied())
            })
            .collect()
    }
    fn contact(&self, p: Point, layer: &str, via: bool) -> Option<&'a Value> {
        let set = if via { &self.vias } else { &self.pads };
        set.iter().copied().find(|o| {
            let r = n(o, "diameter", 600_000)
                .max(n(o, "w", 1_800_000))
                .max(n(o, "h", 650_000))
                .unsigned_abs();
            (o["contours"].is_array() || (0..2).all(|i| xy(o)[i].abs_diff(p[i]) <= r))
                && routing::on_layer(o, layer)
                && geometry::covers(o, p)
        })
    }
}
fn inventory(data: &Value, include: impl Fn(&str) -> bool) -> BTreeMap<&str, Net<'_>> {
    let mut result = BTreeMap::<_, Net>::new();
    for o in rows(data) {
        let Some(name) = o["net"].as_str().filter(|k| !k.is_empty() && include(k)) else {
            continue;
        };
        match o["type"].as_str() {
            Some("track") => result
                .entry(name)
                .or_default()
                .tracks
                .entry(layer(o))
                .or_default()
                .push(o),
            Some("via") => result.entry(name).or_default().vias.push(o),
            Some("pad") => result.entry(name).or_default().pads.push(o),
            Some("zone") => {
                result.entry(name).or_default();
            }
            _ => {}
        }
    }
    result
}

#[derive(Default)]
struct Findings {
    issues: Vec<Value>,
    waived: Vec<Value>,
}

struct Checks<'a> {
    style: &'a Value,
    rules: &'a Value,
    results: &'a mut Findings,
}
impl Checks<'_> {
    fn issue(&mut self, o: &Value, code: &str, message: &str, detail: Value) {
        let mut d = json!({"code":code,"severity":self.style["severity"].as_str().unwrap_or("error"),
            "object_id":o["id"],"net":o["net"],"layer":layer(o),
            "message":format!("{} {message}",o["net"].as_str().unwrap_or_default())});
        if let Value::Object(map) = detail {
            d.as_object_mut().unwrap().extend(map);
        }
        if let Some(w) = list(&self.rules["routing_style"], "waivers")
            .find(|w| w["net"] == o["net"] && w["object_id"] == o["id"] && w["code"] == code)
        {
            d["reason"] = w["reason"].clone();
            d["status"] = json!("waived");
            self.results.waived.push(d);
        } else {
            self.results.issues.push(d);
        }
    }
}

fn neighbors(data: &Value, include: impl Fn(&str) -> bool, results: &mut Findings) {
    let config = &data["rules"]["routing_style"];
    let mut parallel = false;
    let mut footprint = false;
    for cfg in std::iter::once(config).chain(list(config, "overrides")) {
        parallel |= cfg["parallel_gap_widths"].as_f64().unwrap_or(0.) > 0.;
        footprint |= cfg["avoid_pad_rows"] == true || n(cfg, "body_edge_nm", 0) > 0;
    }
    if parallel {
        parallel::audit(data, &include, results);
    }
    if footprint {
        footprint::audit(data, include, results);
    }
}

fn review(data: &Value, include: impl Fn(&str) -> bool) -> Findings {
    let mut results = Findings::default();
    let rules = &data["rules"];
    if rules.get("routing_style").is_none() {
        return results;
    }
    for (name, net) in inventory(data, &include) {
        let style = settings(rules, name);
        if style.as_object().is_none_or(serde_json::Map::is_empty) {
            continue;
        }
        Checks {
            style: &style,
            rules,
            results: &mut results,
        }
        .inspect(&net, &net.walks(), false);
    }
    neighbors(data, include, &mut results);
    results
}
pub(super) fn audit(data: &Value, out: &mut Vec<Value>) {
    out.extend(review(data, |_| true).issues);
}
pub(super) fn new_violation(
    before: &Value,
    after: &Value,
    include: impl Fn(&str) -> bool,
) -> Option<Value> {
    after["rules"].get("routing_style")?;
    let errors = |data: &Value| {
        review(data, &include)
            .issues
            .into_iter()
            .filter(|d| d["severity"] == "error")
    };
    let mut added = errors(after).peekable();
    added.peek()?;
    let prior: HashSet<_> = errors(before).collect();
    added.find(|d| !prior.contains(d))
}

fn selected(p: &Value) -> Result<Option<BTreeSet<&str>>> {
    if p.get("net").is_some() {
        if p.get("nets").is_some() {
            return Err("请选择 net 或 nets 其中之一".into());
        }
        return Ok(Some(BTreeSet::from([text(p, "net")?])));
    }
    let Some(v) = p.get("nets") else {
        return Ok(None);
    };
    let mut selected = BTreeSet::new();
    for net in v
        .as_array()
        .filter(|v| !v.is_empty())
        .ok_or("nets 只能使用非空数组")?
    {
        let key = net
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or("网络名不能为空")?;
        if !selected.insert(key) {
            return Err("nets 中的网络不能重复".into());
        }
    }
    Ok(Some(selected))
}
