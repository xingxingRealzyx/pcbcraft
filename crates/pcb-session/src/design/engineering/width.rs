//! Width rules apply to continuous centerlines, not individual storage records.
//! The optional breakout policy never relaxes ordinary copper or gap limits.
pub(super) mod paths;
mod trial;
use super::{
    Document, Result, Value, dim, end, json, layer, layer_rule, n, positive, routing, rows, text,
    xy,
};
pub(super) use paths::{metrics, smooth};
use serde::Deserialize;
use std::collections::BTreeSet;
pub(super) use trial::run as trial;

pub(super) type Point = [i64; 2];

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(in crate::design) struct Policy {
    #[serde(default)]
    pub(in crate::design) presets_nm: Vec<i64>,
    #[serde(default)]
    pub(in crate::design) regions: Vec<Region>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::design) struct Region {
    pub(in crate::design) name: String,
    #[serde(default)]
    priority: u32,
    net: Option<String>,
    layer: Option<String>,
    enabled: Option<bool>,
    x1: i64,
    y1: i64,
    x2: i64,
    y2: i64,
    pub(in crate::design) min_width_nm: i64,
    pub(in crate::design) max_length_nm: i64,
    pub(in crate::design) taper_nm: i64,
}

impl Region {
    fn matches(&self, net: &str, face: &str) -> bool {
        self.enabled != Some(false)
            && self.net.as_deref().is_none_or(|v| v == net)
            && self.layer.as_deref().is_none_or(|v| v == face)
    }
    fn overlaps(&self, other: &Self) -> bool {
        self.enabled != Some(false)
            && other.enabled != Some(false)
            && self.priority == other.priority
            && (self.net.is_none() || other.net.is_none() || self.net == other.net)
            && (self.layer.is_none() || other.layer.is_none() || self.layer == other.layer)
            && self.x1 <= other.x2
            && other.x1 <= self.x2
            && self.y1 <= other.y2
            && other.y1 <= self.y2
    }
    // Work with the centerline parameter so that a segment crossing the
    // entire region is checked even if neither endpoint is inside it.
    fn clip(&self, a: Point, b: Point) -> Option<(f64, f64)> {
        let (mut low, mut high) = (0_f64, 1_f64);
        for (k, left, right) in [(0, self.x1, self.x2), (1, self.y1, self.y2)] {
            let start = a[k] as f64;
            let delta = b[k] as f64 - start;
            if a[k] == b[k] {
                if !(left..=right).contains(&a[k]) {
                    return None;
                }
            } else {
                let l = (left as f64 - start) / delta;
                let r = (right as f64 - start) / delta;
                low = low.max(l.min(r));
                high = high.min(l.max(r));
            }
        }
        (high > low).then_some((low, high))
    }
}

impl Policy {
    pub(in crate::design) fn read(rules: &Value) -> Result<Self> {
        let Some(raw) = rules.get("width_policy") else {
            return Ok(Self::default());
        };
        if !raw.is_object()
            || raw["regions"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|v| !v.is_object()))
        {
            return Err("线宽策略和每个缩颈区域都必须为对象".into());
        }
        let mut policy: Self =
            serde_json::from_value(raw.clone()).map_err(|e| format!("线宽策略格式错误 {e}"))?;
        if policy.presets_nm.len() > 64 || policy.regions.len() > 128 {
            return Err("最多支持 64 种标准线宽和 128 个缩颈区域".into());
        }
        policy.presets_nm.sort_unstable();
        if policy
            .presets_nm
            .iter()
            .any(|v| !(1..=2_000_000_000).contains(v))
            || policy.presets_nm.windows(2).any(|w| w[0] == w[1])
        {
            return Err("标准线宽必须是不重复的正整数纳米值".into());
        }
        for r in &mut policy.regions {
            if let Some(l) = &mut r.layer {
                *l = crate::design::geometry::layer_name(l).to_owned();
            }
        }
        policy
            .regions
            .sort_by_key(|r| std::cmp::Reverse(r.priority));
        let mut names = BTreeSet::new();
        for (i, r) in policy.regions.iter().enumerate() {
            if r.name.trim().is_empty()
                || !names.insert(r.name.trim())
                || r.priority > 1_000_000
                || r.net.as_ref().is_some_and(|s| s.trim().is_empty())
                || r.layer
                    .as_ref()
                    .is_some_and(|s| !crate::design::stackup::is_copper(s))
            {
                return Err("检查缩颈区域名称、网络、铜层和优先级".into());
            }
            if [r.x1, r.x2, r.y1, r.y2]
                .iter()
                .any(|v| v.unsigned_abs() > 2_000_000_000)
                || r.x1 >= r.x2
                || r.y1 >= r.y2
            {
                return Err(format!("区域 {} 的矩形边界无效", r.name));
            }
            if !(1..=2_000_000_000).contains(&r.max_length_nm)
                || !(1..=2_000_000_000).contains(&r.min_width_nm)
                || !(0..=2_000_000_000).contains(&r.taper_nm)
                || 2 * r.taper_nm >= r.max_length_nm
            {
                return Err(format!(
                    "区域 {} 需要正的宽度、长度，且两端渐变之和应小于限长",
                    r.name
                ));
            }
            let net = r.net.as_deref().unwrap_or("");
            // Rules only vary by layer where a scope names one explicitly.
            let scoped = rules["scopes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|s| s["layer"].as_str());
            for face in std::iter::once(r.layer.as_deref().unwrap_or("F.Cu")).chain(scoped) {
                if !r.matches(net, face) {
                    continue;
                }
                let min = layer_rule(rules, net, face, "min_track_width");
                let max = layer_rule(rules, net, face, "max_track_width");
                if r.min_width_nm < min || max > 0 && r.min_width_nm > max {
                    return Err(format!(
                        "区域 {} 的缩颈下限违反 {face} 基础宽度范围",
                        r.name
                    ));
                }
            }
            if let Some(other) = policy.regions[..i].iter().find(|other| r.overlaps(other)) {
                return Err(format!(
                    "重叠区域 {} 和 {} 需要不同优先级",
                    r.name, other.name
                ));
            }
        }
        Ok(policy)
    }
    pub(in crate::design) fn active(&self, net: &str, face: &str) -> bool {
        self.regions.iter().any(|r| r.matches(net, face))
    }
    pub(in crate::design) fn spans(
        &self,
        a: Point,
        b: Point,
        net: &str,
        face: &str,
    ) -> Vec<(f64, f64, Option<&Region>)> {
        let mut bounds = vec![0., 1.];
        let mut zones = vec![];
        for r in self.regions.iter().filter(|r| r.matches(net, face)) {
            if let Some((l, h)) = r.clip(a, b) {
                bounds.extend([l, h]);
                zones.push((l, h, r));
            }
        }
        bounds.sort_by(f64::total_cmp);
        bounds.dedup();
        let mut spans: Vec<(f64, f64, Option<&Region>)> = Vec::new();
        for p in bounds.windows(2) {
            let mid = p[0].midpoint(p[1]);
            let winner = zones
                .iter()
                .find(|(l, h, _)| *l <= mid && mid <= *h)
                .map(|(_, _, r)| *r);
            if let Some(last) = spans.last_mut()
                && last.2.map(|v| &v.name) == winner.map(|v| &v.name)
            {
                last.1 = p[1];
            } else {
                spans.push((p[0], p[1], winner));
            }
        }
        spans
    }
}

pub(super) fn width(o: &Value) -> i64 {
    n(o, "width", 250_000)
}
fn distance(a: Point, b: Point) -> f64 {
    (b[0] as f64 - a[0] as f64).hypot(b[1] as f64 - a[1] as f64)
}
// Match the projected copper used by clearance checks, including all
// polyline edges of an imported arc. One storage record counts as one track.
fn centerline(o: &Value) -> impl Iterator<Item = (Point, Point)> + '_ {
    let pts = o["pts"].as_array().filter(|v| v.len() > 1);
    let p = |v: &Value| Some([v[0].as_i64()?, v[1].as_i64()?]);
    pts.into_iter()
        .flat_map(|v| v.windows(2))
        .filter_map(move |w| Some((p(&w[0])?, p(&w[1])?)))
        .chain(pts.is_none().then(|| (xy(o), end(o))))
}
pub(super) fn length(o: &Value) -> f64 {
    centerline(o).map(|(a, b)| distance(a, b)).sum()
}

fn issue(objects: &[&Value], code: &str, message: &str, measured: i64, limit: i64) -> Value {
    let o = objects[0];
    let ids: Vec<_> = objects.iter().map(|o| &o["id"]).collect();
    json!({"code":code,"severity":"error","message":message,"actual_nm":measured,"required_nm":limit,
    "net":o["net"],"layer":layer(o),"object_id":o["id"],"object_ids":ids})
}

fn inspect_neck(
    policy: &Policy,
    tracks: &[&Value],
    net: &str,
    face: &str,
    preferred: i64,
    issues: &mut Vec<Value>,
) {
    let mut strictest = None;
    for o in tracks {
        let mut outside = false;
        let mut required = 0;
        for (a, b) in centerline(o) {
            for (_, _, zone) in policy.spans(a, b, net, face) {
                let Some(region) = zone else {
                    outside = true;
                    continue;
                };
                required = required.max(region.min_width_nm);
                strictest = Some(strictest.unwrap_or(i64::MAX).min(region.max_length_nm));
            }
        }
        if outside {
            issues.push(issue(
                &[o],
                "NECK_OUTSIDE_REGION",
                "低于首选宽度的走线超出允许缩颈的区域",
                width(o),
                preferred,
            ));
        }
        if width(o) < required {
            issues.push(issue(
                &[o],
                "NECK_WIDTH",
                "缩颈线宽低于区域下限",
                width(o),
                required,
            ));
        }
    }
    if let Some(limit) = strictest {
        let total = tracks.iter().map(|o| length(o)).sum::<f64>();
        if total > limit as f64 + 1e-6 {
            issues.push(issue(
                tracks,
                "NECK_TOO_LONG",
                "连续缩颈超过区域长度上限（含两端渐变）",
                total.ceil() as i64,
                limit,
            ));
        }
    }
}

pub(super) fn audit(data: &Value, issues: &mut Vec<Value>) {
    audit_nets(data, issues, |_| true);
}

pub(super) fn audit_nets(data: &Value, issues: &mut Vec<Value>, include: impl Fn(&str) -> bool) {
    let rules = &data["rules"];
    if rules["width_policy"]["regions"]
        .as_array()
        .is_none_or(Vec::is_empty)
    {
        return;
    }
    let Ok(policy) = Policy::read(rules) else {
        return;
    };
    for ((net, face), tracks) in paths::groups(data, None) {
        if !include(net) || !policy.active(net, face) {
            continue;
        }
        let preferred = routing::default_width(rules, net, face, 250_000);
        let narrow = |o: &&Value| width(o) < preferred;
        if !tracks.iter().any(narrow) {
            continue;
        }
        for mut path in paths::walks(data, &tracks) {
            if path.closed
                && let Some(i) = path.steps.iter().position(|s| !narrow(&s.object))
            {
                path.steps.rotate_left(i);
            }
            let list: Vec<_> = path.steps.iter().map(|s| s.object).collect();
            for neck in list.split(|o| !narrow(o)).filter(|v| !v.is_empty()) {
                inspect_neck(&policy, neck, net, face, preferred, issues);
            }
        }
    }
}

pub(super) fn review(doc: &Document, net: &str) -> Result<Value> {
    super::traces::safe_coords(&doc.file.data)?;
    let mut result = paths::report(&doc.file.data, net);
    result["document_id"] = json!(doc.id);
    result["revision"] = json!(doc.file.revision);
    let mut issues = vec![];
    audit_nets(&doc.file.data, &mut issues, |n| n == net);
    super::geometry::locate_diagnostics(&doc.file.data, &mut issues);
    result["diagnostics"] = json!(issues);
    Ok(result)
}
