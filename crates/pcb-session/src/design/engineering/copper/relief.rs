//! A relief is a negative mask in the authored pour. Never add copper back
//! over an antipad or keepout. Measure bridges on the final pruned mesh.
use super::{
    FillRule, Path64, Paths64, Pt, Result, Value, bounds, clip, geometry, json, layer, layer_rule,
    n, obstacle, positive, routing, text,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct Thermal {
    pads: String,
    vias: String,
    gap: i64,
    width: i64,
    spokes: i64,
    angle: i64,
    solid_ids: BTreeSet<String>,
}

impl Default for Thermal {
    fn default() -> Self {
        Self {
            pads: "thermal".into(),
            vias: "solid".into(),
            gap: 250_000,
            width: 250_000,
            spokes: 4,
            angle: 0,
            solid_ids: BTreeSet::new(),
        }
    }
}

impl Thermal {
    fn parse(settings: &Value) -> Result<Self> {
        let t: Self = serde_json::from_value(settings.clone())
            .map_err(|err| format!("thermal 热焊盘设置无效，{err}"))?;
        if !matches!(t.pads.as_str(), "solid" | "thermal" | "through")
            || !matches!(t.vias.as_str(), "solid" | "thermal")
            || !matches!(t.spokes, 2 | 4)
            || !(0..360).contains(&t.angle)
            || t.angle % 45 != 0
            || t.solid_ids.iter().any(|s| s.trim().is_empty())
        {
            return Err("热焊盘连接方式、辐条数（2/4）、角度（45° 倍数）或实连 ID 无效".into());
        }
        if !(1..=2_000_000_000).contains(&t.gap) || !(2..=2_000_000_000).contains(&t.width) {
            return Err("热焊盘 gap 和 width 需要正整数纳米值，宽度至少 2 nm".into());
        }
        Ok(t)
    }
    fn applies(&self, o: &Value) -> bool {
        if self
            .solid_ids
            .contains(o["id"].as_str().unwrap_or_default())
            || o["mount"] == "np_thru_hole"
            || o["plated"] == false && n(o, "drill", 0) > 0
        {
            return false;
        }
        match o["type"].as_str() {
            Some("pad") => {
                self.pads == "thermal" || (self.pads == "through" && n(o, "drill", 0) > 0)
            }
            Some("via") => self.vias == "thermal",
            _ => false,
        }
    }
}

pub(super) fn validate_exceptions(settings: &Value, data: &Value) -> Result<()> {
    let config = Thermal::parse(settings)?;
    for id in config.solid_ids {
        if !super::rows(data)
            .any(|o| o["id"] == id && matches!(o["type"].as_str(), Some("pad" | "via")))
        {
            return Err(format!("找不到实连焊盘或过孔 {id}"));
        }
    }
    Ok(())
}

pub(super) fn normalize(settings: &Value) -> Result<Value> {
    Ok(json!(Thermal::parse(settings)?))
}

struct Target {
    id: String,
    probes: Paths64,
}
pub(super) struct Relief {
    targets: Vec<Target>,
    masks: Paths64,
}

fn strip(center: Pt, degrees: i64, length: i64, width: i64) -> Path64 {
    let lo = -width / 2;
    let hi = width + lo;
    [(0, lo), (length, lo), (length, hi), (0, hi)]
        .map(|(x, y)| {
            let (dx, dy) = geometry::rotate((i128::from(x), i128::from(y)), degrees);
            Pt::new(center.x + dx as i64, center.y + dy as i64)
        })
        .to_vec()
}

fn inside(p: Pt, paths: &Paths64) -> bool {
    paths
        .iter()
        .filter(|path| clip::point_in_polygon(p, path) != clip::PointInPolygonResult::IsOutside)
        .count()
        % 2
        == 1
}

fn probe(center: Pt, degrees: i64, reach: i64, width: i64, cutout: &Paths64) -> Path64 {
    // A concave clearance window may be entered several times. Verify that
    // the spoke reaches the pour beyond the last crossing in this direction.
    let (sin, cos) = (degrees as f64).to_radians().sin_cos();
    let edge = cutout
        .iter()
        .filter_map(|path| {
            geometry::polygon_crossings(
                path.iter().map(|p| [p.x, p.y]),
                [center.x as f64, center.y as f64],
                [cos, sin],
            )
            .last()
            .copied()
            .filter(|x| *x > 0.)
        })
        .max_by(f64::total_cmp)
        .map_or(reach, |d| d.ceil() as i64);
    strip(center, degrees, edge + width / 2, (width / 2).max(2))
}

impl Relief {
    pub(super) fn ids(&self) -> impl Iterator<Item = &str> {
        self.targets.iter().map(|t| t.id.as_str())
    }
    pub(super) fn prepare(
        zone: &Value,
        region: &Paths64,
        all: &[Value],
        rules: &Value,
    ) -> Result<Option<Self>> {
        let Some(raw) = zone.get("thermal") else {
            return Ok(None);
        };
        let t = Thermal::parse(raw)?;
        let mut relief = Self {
            targets: vec![],
            masks: vec![],
        };
        if t.pads == "solid" && t.vias == "solid" {
            return Ok(Some(relief));
        }
        let net = text(zone, "net")?;
        let min = positive(zone, "min_thickness", 150_000)?.max(layer_rule(
            rules,
            net,
            layer(zone),
            "min_track_width",
        ));
        if t.width < min {
            return Err(format!("热焊盘辐条宽度小于该层网络或覆铜最小宽度 {min} nm"));
        }
        for o in all
            .iter()
            .filter(|o| o["net"] == net && t.applies(o) && routing::on_layer(o, layer(zone)))
        {
            let center = Pt::new(n(o, "x", 0), n(o, "y", 0));
            if !inside(center, region) {
                continue;
            }
            let window = obstacle(o, t.gap)?;
            let reach = window
                .iter()
                .flatten()
                .map(|p| (p.x - center.x).abs() + (p.y - center.y).abs())
                .max()
                .ok_or("热焊盘窗口为空")?
                + t.width;
            let mut bars = vec![];
            let mut probes = vec![];
            for i in 0..t.spokes {
                let angle = t.angle + i * 360 / t.spokes;
                bars.push(strip(center, angle, reach, t.width));
                probes.push(probe(center, angle, reach, t.width, &window));
            }
            let mask = clip::difference_64(&window, &bars, FillRule::NonZero);
            if mask.len() != t.spokes as usize {
                return Err(format!(
                    "焊盘或过孔 {} 的热隔离窗口不足，请减小辐条宽度或设为实连",
                    o["id"]
                ));
            }
            relief.targets.push(Target {
                id: text(o, "id")?.into(),
                probes,
            });
            relief.masks.extend(mask);
        }
        Ok(Some(relief))
    }
    pub(super) fn cut(&self, remaining: &Paths64) -> Paths64 {
        clip::difference_64(remaining, &self.masks, FillRule::NonZero)
    }

    pub(super) fn report(relief: Option<Self>, zone: &mut Value, polygons: &[Value]) {
        let Some(relief) = relief else {
            if let Some(fields) = zone.as_object_mut() {
                for k in ["thermal_targets", "thermal_spokes", "thermal_deficits"] {
                    fields.remove(k);
                }
            }
            return;
        };
        let mut count = 0;
        let mut deficits = vec![];
        let mut triangles = polygons
            .iter()
            .map(|p| {
                let path = super::mesh_triangle(p);
                (bounds(&path), path)
            })
            .collect::<Vec<_>>();
        triangles.sort_unstable_by_key(|(b, _)| b[0]);
        for target in &relief.targets {
            let present = target
                .probes
                .iter()
                .filter(|probe| {
                    let [l, b, r, t] = bounds(probe);
                    let near: Paths64 = triangles
                        [..triangles.partition_point(|(range, _)| range[0] <= r)]
                        .iter()
                        .filter(|(range, _)| range[2] >= l && range[3] >= b && range[1] <= t)
                        .map(|(_, path)| path.clone())
                        .collect();
                    !near.is_empty()
                        && clip::difference_64(&vec![(*probe).clone()], &near, FillRule::NonZero)
                            .is_empty()
                })
                .count();
            count += present;
            if present != target.probes.len() {
                deficits.push(json!({"object_id":target.id, "requested":target.probes.len(), "present":present}));
            }
        }
        zone["thermal_targets"] = json!(relief.targets.len());
        zone["thermal_spokes"] = json!(count);
        zone["thermal_deficits"] = json!(deficits);
    }
}

pub(super) fn audit(zone: &Value, issues: &mut Vec<Value>) {
    for deficit in zone["thermal_deficits"].as_array().into_iter().flatten() {
        let present = n(deficit, "present", 0);
        let requested = n(deficit, "requested", 0);
        issues.push(json!({"code":"THERMAL_SPOKES","severity":if present==0 {"error"} else {"warning"},
            "message":format!("热焊盘可用辐条 {present}/{requested}，请检查铜区边界、禁布区和异网退让"),
            "object_id":deficit["object_id"],"related_id":zone["id"],
            "net":zone["net"],"layer":zone["layer"],"actual":present,"required":requested}));
    }
}

#[cfg(test)]
mod polygon_tests {
    use super::*;

    #[test]
    fn polygon_thermal_probe_must_extend_past_the_last_lobe() {
        let cutout = vec![
            [
                [-200, -200],
                [200, -200],
                [200, 200],
                [140, 200],
                [140, -40],
                [50, -40],
                [50, 200],
                [-200, 200],
            ]
            .map(|[x, y]| Pt::new(x, y))
            .to_vec(),
        ];
        let bar = probe(Pt::new(0, 0), 0, 500, 40, &cutout);
        assert_eq!(bar.iter().map(|p| p.x).max(), Some(220));
    }
}
