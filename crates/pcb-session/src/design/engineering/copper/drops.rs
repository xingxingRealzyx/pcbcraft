//! Regenerate teardrops from the source track end and a concentric landing.
//! Derived zones participate in the ordinary polygon DRC, CAM and connectivity
//! paths. They must never become routing anchors or reference planes.
use super::{
    FillRule, Path64, Paths64, Pt, Result, Value, clip, geometry, items, json, layer, n, routing,
    rows, text, triangulate, vertices,
};
use crate::design::engineering::{end, traces, xy};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use uuid::Uuid;

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    targets: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    nets: Option<BTreeSet<String>>,
    length: i64,
    width_ratio: f64,
}
impl Default for Options {
    fn default() -> Self {
        Self {
            targets: "both".into(),
            nets: None,
            length: 500_000,
            width_ratio: 0.8,
        }
    }
}
impl Options {
    fn parse(value: &Value) -> Result<Self> {
        let opt: Self =
            serde_json::from_value(value.clone()).map_err(|e| format!("泪滴参数无效，{e}"))?;
        if !matches!(opt.targets.as_str(), "pads" | "vias" | "both") {
            return Err("targets 只接受 pads、vias 或 both".into());
        }
        if opt
            .nets
            .as_ref()
            .is_some_and(|nets| nets.is_empty() || nets.iter().any(|s| s.trim().is_empty()))
        {
            return Err("nets 必须是非空网络名数组".into());
        }
        if !(1..=2_000_000_000).contains(&opt.length)
            || opt.width_ratio <= 0.
            || opt.width_ratio > 1.
        {
            return Err("泪滴 length 需为正整数纳米值，width_ratio 应大于 0 且不超过 1".into());
        }
        Ok(opt)
    }
    fn applies(&self, o: &Value) -> bool {
        (o["type"] == "pad" && self.targets != "vias"
            || o["type"] == "via" && self.targets != "pads")
            && o["mount"] != "np_thru_hole"
            && (o["plated"] != false || n(o, "drill", 0) == 0)
    }
}

pub(in crate::design) fn generated(o: &Value) -> bool {
    o["type"] == "zone" && o["generated"] == "teardrop"
}

pub(super) fn configure(data: &mut Value, p: &Value) -> Result<()> {
    let enabled = p
        .get("enabled")
        .map_or(Some(true), Value::as_bool)
        .ok_or("enabled 必须是布尔值")?;
    if !enabled {
        data.as_object_mut().ok_or("缺少图元")?.remove("teardrops");
        return Ok(());
    }
    let mut settings = data.get("teardrops").cloned().unwrap_or(json!({}));
    if !settings.is_object() {
        return Err("泪滴设置需要对象".into());
    }
    for key in ["targets", "nets", "length", "width_ratio"] {
        if let Some(value) = p.get(key) {
            settings[key] = value.clone();
        }
    }
    let options = Options::parse(&settings)?;
    if let Some(nets) = &options.nets {
        for net in nets {
            if !rows(data).any(|o| {
                o["net"] == *net && matches!(o["type"].as_str(), Some("pad" | "via" | "track"))
            }) {
                return Err(format!("网络不存在，{net}"));
            }
        }
    }
    data["teardrops"] = json!(options);
    Ok(())
}

struct Axis {
    x: f64,
    y: f64,
    cos: f64,
    sin: f64,
    length: f64,
}

impl Axis {
    fn new(center: [i64; 2], other: [i64; 2]) -> Self {
        let [x, y] = center.map(|v| v as f64);
        let [tx, ty] = other.map(|v| v as f64);
        let length = (tx - x).hypot(ty - y);
        Self {
            x,
            y,
            cos: (tx - x) / length,
            sin: (ty - y) / length,
            length,
        }
    }
    fn at(&self, along: f64, across: f64) -> Pt {
        Pt::new(
            (self.x + along * self.cos - across * self.sin).round() as i64,
            (self.y + along * self.sin + across * self.cos).round() as i64,
        )
    }
    // Use the actual pad extent along a ray, including rotation.
    fn exit(&self, land: &Value, half: f64, across: bool) -> f64 {
        if let Some(path) = geometry::pad_polygon(land) {
            // Only use the interval attached to the anchor. An outer lobe
            // on the far side of a notch is not a valid shoulder.
            let (axis, normal) = ([self.cos, self.sin], [-self.sin, self.cos]);
            let span = |offset: f64, direction: [f64; 2]| {
                let origin = [self.x + offset * normal[0], self.y + offset * normal[1]];
                let hits = geometry::polygon_crossings(path.iter().copied(), origin, direction);
                hits.chunks_exact(2)
                    .find(|ab| ab[0] <= 0. && ab[1] >= 0.)
                    .map_or(0., |ab| if across { ab[1].min(-ab[0]) } else { ab[1] })
            };
            return if across {
                span(0., normal)
            } else {
                span(half, axis).min(span(-half, axis))
            }
            .min(self.length);
        }
        let (mut lo, mut hi) = (0., self.length);
        for _ in 0..34 {
            if hi - lo <= 1. {
                break;
            }
            let mid = (lo + hi) * 0.5;
            let inside = if across {
                self.at(0., mid)
            } else {
                self.at(mid, half)
            };
            let opposite = self.at(mid, -half);
            if geometry::covers(land, [inside.x, inside.y])
                && (across || half == 0. || geometry::covers(land, [opposite.x, opposite.y]))
            {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        lo
    }
    fn outline(&self, track: &Value, land: &Value, options: &Options) -> Result<Path64> {
        if self.length < 4.
            || ["mid_x", "mid_y", "pts", "points"]
                .iter()
                .any(|k| track.get(k).is_some())
        {
            return Err("unsupported_track".into());
        }
        if land.get("contours").is_some() || land.get("points").is_some() {
            return Err("custom_pad".into());
        }
        let half = n(track, "width", 250_000) as f64 * 0.5;
        let wide = (self.exit(land, 0., true) * options.width_ratio).floor();
        if wide <= half + 1. {
            return Err("track_not_narrower".into());
        }
        let edge = self.exit(land, 0., false);
        let shoulder = self.exit(land, wide, false);
        let tip = (edge + options.length as f64).min(self.length);
        if tip - edge < half || tip - shoulder < 32. || shoulder < 1. {
            return Err("short_exit".into());
        }
        // A cubic Bézier finishes tangent to the trace at the tip. Both
        // shoulders overlap the land and every section contains the trace.
        let mut outline = vec![];
        for side in [-1, 1] {
            for i in 0..=8 {
                let t = f64::from(if side < 0 { i } else { 8 - i }) / 8.;
                let w = half + (wide - half) * (1. - t).powi(2) * (1. + 2. * t);
                outline.push(self.at(shoulder + (tip - shoulder) * t, f64::from(side) * w));
            }
        }
        outline.dedup();
        super::ring(&vertices(&outline))
    }
}

fn candidate(
    track: &Value,
    land: &Value,
    endpoint: [i64; 2],
    options: &Options,
    base: &Paths64,
) -> Result<Value> {
    let axis = Axis::new(xy(land), endpoint);
    let path = axis.outline(track, land, options)?;
    if !clip::difference_64(&vec![path.clone()], base, FillRule::NonZero).is_empty() {
        return Err("board_edge".into());
    }
    let (triangles, area) = triangulate(vec![path.clone()])?;
    let key = json!(["pcbc-teardrop", track["id"], land["id"], layer(track)]);
    let id = Uuid::new_v5(&Uuid::NAMESPACE_OID, key.to_string().as_bytes());
    let width = n(track, "width", 250_000);
    Ok(
        json!({"id":id,"type":"zone","locked":true,"generated":"teardrop",
        "track_id":track["id"],"land_id":land["id"],"net":track["net"],"layer":layer(track),
        "priority":65536,"min_thickness":width,"x":land["x"],"y":land["y"],
        "points":vertices(&path),"filled":true,"area_mm2":area/1e12,
        "filled_polygons":triangles.iter().map(vertices).collect::<Vec<_>>()}),
    )
}

fn proposals(
    data: &Value,
    base: &Paths64,
    opt: &Options,
    targets: &HashSet<(String, String)>,
    skipped: &mut Vec<Value>,
) -> Vec<Value> {
    let mut lands = BTreeMap::<_, Vec<_>>::new();
    for o in rows(data).filter(|o| opt.applies(o)) {
        if let Some(net) = o["net"].as_str() {
            lands.entry((net, xy(o))).or_default().push(o);
        }
    }
    let mut drops = vec![];
    for track in rows(data).filter(|o| o["type"] == "track") {
        let Some(net) = track["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if opt.nets.as_ref().is_some_and(|nets| !nets.contains(net)) {
            continue;
        }
        for (center, other) in [(xy(track), end(track)), (end(track), xy(track))] {
            let Some(sites) = lands.get(&(net, center)) else {
                continue;
            };
            for &land in sites.iter().filter(|o| routing::on_layer(o, layer(track))) {
                if targets.contains(&(
                    layer(track).to_owned(),
                    land["id"].as_str().unwrap_or_default().to_owned(),
                )) {
                    skipped.push(json!({"track_id":track["id"],"land_id":land["id"],"reason":"thermal_relief"}));
                    continue;
                }
                match candidate(track, land, other, opt, base) {
                    Ok(drop) => drops.push(drop),
                    Err(reason) => skipped
                        .push(json!({"track_id":track["id"],"land_id":land["id"],"reason":reason})),
                }
            }
        }
    }
    drops
}

pub(super) fn generate(
    data: &mut Value,
    base: &Paths64,
    targets: &HashSet<(String, String)>,
) -> Result<Vec<Value>> {
    traces::safe_coords(data)?;
    let opt = Options::parse(&data["teardrops"])?;
    let mut skipped = vec![];
    let drops = proposals(data, base, &opt, targets, &mut skipped);
    if drops.is_empty() {
        return Ok(skipped);
    }
    let mut ids: HashSet<_> = rows(data).filter_map(|o| o["id"].as_str()).collect();
    if drops
        .iter()
        .any(|o| !ids.insert(o["id"].as_str().unwrap_or_default()))
    {
        return Err("泪滴 ID 与图元冲突，请检查走线与焊盘标识".into());
    }
    // Use the exact copper tests once for the complete batch. Do not
    // depend on iteration order when two candidate teardrops conflict.
    let mut scene: Vec<_> = rows(data)
        .filter(|o| {
            matches!(
                o["type"].as_str(),
                Some("track" | "via" | "pad" | "keepout")
            )
        })
        .cloned()
        .collect();
    // Teardrops have no holes. Check their outer envelope once to avoid
    // repeating exact predicates on each of their interior triangle edges.
    scene.extend(drops.iter().map(|drop| {
        json!({"id":drop["id"], "type":"zone",
        "generated":"teardrop","layer":drop["layer"], "net":drop["net"],
        "x":drop["x"],"y":drop["y"],"points":drop["points"]})
    }));
    let mut issues = vec![];
    geometry::check_copper(&scene, &data["rules"], &mut issues);
    let mut blocked = HashMap::new();
    for issue in issues.iter().filter(|d| d["severity"] == "error") {
        for (k, other) in [("object_id", "related_id"), ("related_id", "object_id")] {
            if let Some(id) = issue[k].as_str() {
                blocked.entry(id).or_insert((&issue["code"], &issue[other]));
            }
        }
    }
    let objects = items(data)?;
    for drop in drops {
        if let Some((code, other)) = blocked.get(text(&drop, "id")?) {
            skipped.push(json!({"track_id":drop["track_id"],"land_id":drop["land_id"],"reason":code,"related_id":other}));
        } else {
            objects.push(drop);
        }
    }
    Ok(skipped)
}

#[cfg(test)]
mod polygon_tests {
    use super::*;

    #[test]
    fn polygon_teardrop_does_not_jump_a_notch() {
        let pad = json!({"type":"pad","shape":"polygon","x":0,"y":0,"w":400,"h":400,
          "polygon_nm":[[-200,-200],[200,-200],[200,200],[140,200],[140,-40],[50,-40],[50,200],[-200,200]]});
        let axis = Axis::new([0, 0], [500, 0]);
        assert!((axis.exit(&pad, 0., false) - 50.).abs() < 1e-6);
        assert!((axis.exit(&pad, 50., false) - 50.).abs() < 1e-6);
        assert!((axis.exit(&pad, 0., true) - 200.).abs() < 1e-6);
    }
}
