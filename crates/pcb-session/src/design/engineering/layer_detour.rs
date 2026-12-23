//! A bounded, explicitly enabled bridge over copper blocking both legs.
//! Advance both nets together, including at every through-via station.
mod relay;

use super::{
    HashSet, Result, Value, automatic_layer, connectivity, detours, fanout, geometry, id, items,
    json, n, pair_clearance, positive, routing, rows, text, traces, via_limit, xy,
};
use crate::design::stackup;

pub(super) fn transition_limit(p: &Value) -> Result<usize> {
    let Some(limit) = p.get("max_transitions") else {
        return Ok(2);
    };
    if p.get("detour_layer").is_none() {
        return Err("设置换层上限时必须指定绕行层".into());
    }
    match limit.as_u64() {
        Some(n @ (2 | 4 | 6 | 8)) => Ok(n as usize),
        _ => Err("每网换层上限只能是 2、4、6 或 8 次".into()),
    }
}

pub(super) fn paired(data: &mut Value, p: &Value) -> Result<Value> {
    let mut limit = transition_limit(p)?;
    if p.get("detour_layer").is_none() {
        return traces::pair(data, p).or_else(|_| fanout::route(data, p));
    }
    traces::safe_coords(data)?;
    let ids = p["ids"]
        .as_array()
        .filter(|ids| ids.len() == 4)
        .ok_or("请选择正极起止、负极起止四个焊盘")?;
    let pads = ids
        .iter()
        .map(|key| {
            rows(data)
                .find(|o| o["type"] == "pad" && o["id"] == *key && key.is_string())
                .ok_or("差分端点必须是焊盘")
        })
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let face = traces::pair_layer(data, p, &pads)?;
    let other = geometry::layer_name(text(p, "detour_layer")?);
    let layers = stackup::names(data);
    if face == other || stackup::index(other, &layers).is_none() {
        return Err("绕行层必须是另一有效铜层".into());
    }
    let nets = [text(pads[0], "net")?, text(pads[2], "net")?];
    if nets[0] == nets[1] || pads[1]["net"] != nets[0] || pads[3]["net"] != nets[1] {
        return Err("差分焊盘与网络不匹配".into());
    }
    let size = ViaSize::read(&data["rules"], p)?;
    // Always prefer no vias. Work in a private copy because pads borrow
    // the original snapshot for the entire alternative search.
    let mut board = data.clone();
    if let Ok(result) = traces::pair(&mut board, p).or_else(|_| fanout::route(&mut board, p)) {
        *data = board;
        return Ok(result);
    }
    if !rows(data).any(|o| o["type"] == "outline") && !data["edge_paths_nm"].is_array() {
        return Err("换层绕障需要封闭板框".into());
    }
    for net in nets {
        if !automatic_layer(data, net, other) {
            return Err("绕行层未启用信号布线，请复核叠层与网络规则".into());
        }
        limit = via_limit(data, net).min(limit as u64) as usize & !1;
        if limit < 2 {
            return Err("每个差分网络需要两个可用的通孔名额".into());
        }
    }
    let (width, gap) = traces::pair_dimensions(&data["rules"], p, nets[0], nets[1], &face)?;
    let mut q = p.clone();
    q["width"] = json!(width);
    q["gap"] = json!(gap);
    traces::pair_dimensions(&data["rules"], &q, nets[0], nets[1], other)?;
    let estimate = other_impedance(data, &q, other)?;
    let bridge = Bridge {
        limit,
        nets,
        pads: [[pads[0], pads[1]], [pads[2], pads[3]]],
        size,
        width,
        gap,
        face: &face,
        other,
    };
    let mut report = bridge.route(data, &layers)?;
    if let Some(z) = estimate {
        report["detour_impedance"] = z;
    }
    items(data)?.extend(report["segments"].as_array().unwrap().iter().cloned());
    Ok(report)
}

fn other_impedance(data: &Value, p: &Value, other: &str) -> Result<Option<Value>> {
    let Some(target) = p["target_ohm"].as_f64() else {
        return Ok(None);
    };
    if !matches!(other, "F.Cu" | "B.Cu") {
        return Err("阻抗反算下的绕行层仅支持外层微带".into());
    }
    // Retain the original width. The first leg's reference and stack
    // overrides must not silently be used to certify a different foil.
    let z = super::analysis(
        data,
        &json!({"layer":other,"width":p["width"],"gap":p["gap"]}),
    )?;
    let measured = z["pair_ohm"].as_f64().ok_or("无法估算绕行层阻抗")?;
    let delta = (measured / target - 1.).abs() * 100.;
    if delta > p["tolerance_pct"].as_f64().unwrap_or(10.) + 1e-9 {
        return Err("绕行层在相同线宽下超出差分阻抗容差".into());
    }
    Ok(Some(
        json!({"layer":other,"estimated_ohm":measured,"error_pct":delta,
        "reference_layer":z["reference_layer"],"reference_assumed":z["reference_assumed"]}),
    ))
}

struct ViaSize {
    diameter: i64,
    drill: i64,
}

impl ViaSize {
    fn read(rules: &Value, p: &Value) -> Result<Self> {
        let drill = positive(p, "via_drill", n(rules, "min_drill", 0).max(300_000))?;
        let ring = n(rules, "min_annular_ring", 0);
        let diameter = positive(
            p,
            "via_diameter",
            n(rules, "min_via_diameter", 0).max(drill + 2 * ring.max(150_000)),
        )?;
        if drill >= diameter
            || diameter - drill < 2 * ring
            || drill < n(rules, "min_drill", 0)
            || diameter < n(rules, "min_via_diameter", 0)
        {
            return Err("换层过孔外径、钻孔或环宽不满足规则".into());
        }
        Ok(Self { diameter, drill })
    }
}

struct Bridge<'a> {
    limit: usize,
    pads: [[&'a Value; 2]; 2],
    nets: [&'a str; 2],
    size: ViaSize,
    width: i64,
    gap: i64,
    face: &'a str,
    other: &'a str,
}

struct Launch {
    vias: [Value; 2],
    tracks: [Vec<Value>; 2],
}

impl Bridge<'_> {
    fn pitch(&self, rules: &Value, layers: &[String]) -> i64 {
        let spacing = |kind: &str| {
            layers
                .iter()
                .map(|l| pair_clearance(rules, self.nets[0], "via", self.nets[1], kind, l))
                .max()
                .unwrap_or(0)
                .max(self.gap)
        };
        (self.width + self.gap)
            .max(self.size.diameter + spacing("via"))
            .max((self.width + self.size.diameter + 1) / 2 + spacing("track"))
            .max(self.size.drill + n(rules, "hole_clearance", 0))
    }

    // Reserve a tangent on the pad and another at the via. A 45 degree
    // fan-out absorbs the difference between pad pitch and via pitch.
    fn launch(&self, i: usize, axis: usize, pitch: i64, distance: i64, template: &Value) -> Launch {
        let k = 1 - axis;
        let ends = self.pads.map(|side| xy(side[i]));
        let sign = (xy(self.pads[0][1 - i])[axis] - ends[0][axis]).signum();
        let side = (ends[1][k] - ends[0][k]).signum();
        let start = ends[0][k] + side * ((ends[1][k] - ends[0][k]).abs() - pitch) / 2;
        let mut tracks: [Vec<Value>; 2] = Default::default();
        let vias = [0, 1].map(|leg| {
            let pad = ends[leg];
            let mut via_point = pad;
            via_point[axis] += sign * distance;
            via_point[k] = if leg == 0 {
                start
            } else {
                start + side * pitch
            };
            let mut via = template.clone();
            via["x"] = json!(via_point[0]);
            via["y"] = json!(via_point[1]);
            via["net"] = json!(self.nets[leg]);
            via["id"] = json!(id());
            let mut pts = vec![pad];
            if pad[k] != via_point[k] {
                let mut exit = via_point;
                exit[axis] -= sign * (self.size.diameter / 2 + self.gap);
                let mut entry = pad;
                entry[axis] = exit[axis] - sign * (via_point[k] - pad[k]).abs();
                pts.extend([entry, exit]);
            }
            pts.push(via_point);
            if i == 1 {
                pts.reverse();
            }
            tracks[leg] = pts
                .windows(2)
                .map(|w| traces::track(w[0], w[1], self.nets[leg], self.face, self.width))
                .collect();
            via
        });
        Launch { vias, tracks }
    }

    // The trace clearance oracle only examines the two routing foils.
    // A through via must independently clear copper on every intervening
    // foil, including layer-scoped and via-specific matrix constraints.
    fn via_obstacles(&self, scene: &Value, layers: &[String]) -> Value {
        let rules = &scene["rules"];
        let mut obstacles = vec![];
        for obj in rows(scene) {
            let kind = obj["type"].as_str().unwrap_or("");
            let net = obj["net"].as_str().unwrap_or("");
            if !matches!(kind, "pad" | "via" | "track")
                || (kind == "track" && self.nets.contains(&net))
            {
                continue;
            }
            let gap = |layer: &str| {
                self.nets
                    .into_iter()
                    .map(|incoming| pair_clearance(rules, incoming, "via", net, kind, layer))
                    .max()
                    .unwrap_or(0)
            };
            let clearance = if kind == "track" {
                gap(obj["layer"].as_str().unwrap_or("F.Cu"))
            } else {
                layers
                    .iter()
                    .filter(|layer| routing::on_layer(obj, layer))
                    .map(|layer| gap(layer))
                    .max()
                    .unwrap_or(0)
            };
            let mut obstacle = obj.clone();
            // Never drop a new barrel inside an existing pad or via, even
            // when both share the same net and coincident hole centres.
            obstacle["net"] = Value::Null;
            obstacle["routing_clearance"] = json!(clearance);
            obstacles.push(obstacle);
        }
        json!({"objects":obstacles})
    }

    fn route(&self, data: &Value, layers: &[String]) -> Result<Value> {
        let endpoints = self.pads.map(|side| side.map(xy));
        let axis = (0..2)
            .find(|&k| {
                endpoints[0][0][k] != endpoints[0][1][k]
                    && (0..2).all(|i| endpoints[0][i][k] == endpoints[1][i][k])
            })
            .ok_or("每端两焊盘须位于同一行或同一列")?;
        let k = 1 - axis;
        let span = (endpoints[0][1][axis] - endpoints[0][0][axis]).abs();
        let pitch = self.pitch(&data["rules"], layers);
        let offsets = [0, 1].map(|i| endpoints[1][i][k] - endpoints[0][i][k]);
        if offsets[0].signum() != offsets[1].signum()
            || offsets.iter().any(|x| x.abs() < self.width + self.gap)
        {
            return Err("焊盘间距不足或差分线需交叉".into());
        }
        let mins = [0, 1].map(|i| {
            let pad =
                fanout::extent(self.pads[0][i], axis).max(fanout::extent(self.pads[1][i], axis));
            pad + self.size.diameter / 2 + 2 * self.gap + ((offsets[i].abs() - pitch).abs() + 1) / 2
        });
        let avail = span - mins[0] - mins[1] - pitch - (pitch - self.width - self.gap);
        if avail < 0 {
            return Err("端部没有足够的成对换层空间".into());
        }
        let mut template = routing::via_template(data, "F.Cu", "B.Cu", "through")?;
        template["diameter"] = json!(self.size.diameter);
        template["drill"] = json!(self.size.drill);
        let ignore = HashSet::new();
        let mut scene = traces::copper(data);
        let queries = self
            .nets
            .into_iter()
            .flat_map(|net| [self.face, self.other].map(|l| json!({"net":net,"layer":l})))
            .collect::<Vec<_>>();
        routing::set_obstacle_gaps(&mut scene, &queries);
        let clear = detours::check(&scene, &ignore, 0);
        let lands = self.via_obstacles(&scene, layers);
        let free = geometry::route_check(&lands, &ignore, 0);
        let options = [0, 1].map(|i| {
            let mut result = vec![];
            for factor in [8, 6, 4, 2, 1, 0] {
                let launch = self.launch(i, axis, pitch, mins[i] + avail * factor / 16, &template);
                if clear(&launch.vias)
                    && free(&launch.vias)
                    && launch.tracks.iter().all(|tracks| clear(tracks))
                {
                    result.push(launch);
                }
            }
            result
        });
        let mut pairs = options[0]
            .iter()
            .flat_map(|a| options[1].iter().map(move |b| (a, b)))
            .collect::<Vec<_>>();
        // An unusually wide connector keeps its entire launch uncoupled.
        // First shorten such launches, then minimize the alternate span.
        // Otherwise the search budget is spent on the longest uncoupled runs.
        pairs.sort_by_key(|(a, b)| {
            let wide = [a, b]
                .into_iter()
                .enumerate()
                .filter(|(i, _)| offsets[*i].abs() > self.width + self.gap)
                .map(|(i, end)| xy(&end.vias[0])[axis].abs_diff(endpoints[0][i][axis]))
                .sum::<u64>();
            (wide, xy(&a.vias[0])[axis].abs_diff(xy(&b.vias[0])[axis]))
        });
        for (a, b) in pairs.into_iter().take(12) {
            if let Some(result) = self.connect(&scene, a, b, &ignore)? {
                return Ok(result);
            }
        }
        if self.limit > 2
            && let Some(result) = self.relay(&scene, axis, pitch, mins, &template, &free)?
        {
            return Ok(result);
        }
        Err("没有可用的成对换层路径，已保留原板。".into())
    }

    fn connect(
        &self,
        scene: &Value,
        a: &Launch,
        b: &Launch,
        ignore: &HashSet<String>,
    ) -> Result<Option<Value>> {
        let pads = [[&a.vias[0], &b.vias[0]], [&a.vias[1], &b.vias[1]]];
        let Some(paths) = detours::paths(scene, pads, self.other, self.width, self.gap, ignore)
        else {
            return Ok(None);
        };
        let legs = [0, 1].map(|leg| {
            let mut tracks = a.tracks[leg].clone();
            tracks.push(a.vias[leg].clone());
            tracks.extend(
                paths[leg]
                    .windows(2)
                    .map(|w| traces::track(w[0], w[1], self.nets[leg], self.other, self.width)),
            );
            tracks.push(b.vias[leg].clone());
            tracks.extend(b.tracks[leg].iter().cloned());
            tracks
        });
        self.finish(scene, legs)
    }

    fn foil(&self, transitions: usize) -> &str {
        if transitions % 2 == 0 {
            self.face
        } else {
            self.other
        }
    }

    fn finish(&self, scene: &Value, legs: [Vec<Value>; 2]) -> Result<Option<Value>> {
        let lengths = legs.each_ref().map(|leg| {
            leg.iter()
                .filter(|s| s["type"] == "track")
                .map(super::width::length)
                .sum::<f64>()
        });
        let split = legs[0].len();
        let transitions = legs[0].iter().filter(|o| o["type"] == "via").count();
        let mut segments: Vec<Value> = legs.into_iter().flatten().collect();
        let ignore = &HashSet::new();
        let front = routing::actual_layer(scene, self.face);
        let back = routing::actual_layer(scene, self.other);
        for o in &mut segments {
            if o["type"] == "track" {
                o["layer"] = json!(if o["layer"] == self.face {
                    &front
                } else {
                    &back
                });
            }
        }
        if !detours::check(scene, ignore, 0)(&segments)
            || !geometry::route_check(&json!({"objects":segments[..split]}), ignore, self.gap)(
                &segments[split..],
            )
        {
            return Ok(None);
        }
        let mut candidate = scene.clone();
        items(&mut candidate)?.extend(segments.iter().cloned());
        if super::route_violation(scene, &candidate).is_some() {
            return Ok(None);
        }
        let layers = stackup::names(scene);
        let index = stackup::index(self.face, &layers).ok_or("差分端点层不可用")?;
        for (leg, net) in self.nets.iter().enumerate() {
            let groups = connectivity::routing_groups(&candidate, net)?;
            let [start, end] = self.pads[leg].map(|pad| {
                groups
                    .get(pad["id"].as_str()?)?
                    .get(index)
                    .copied()
                    .flatten()
            });
            if start.is_none() || start != end {
                return Ok(None);
            }
        }
        let skew = (lengths[0] - lengths[1]).abs().round() as i64;
        let diagnostics = super::inspect_pairs(&candidate);
        for rule in scene["rules"]["differential_pairs"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if self.nets.contains(&rule["positive"].as_str().unwrap_or(""))
                && self.nets.contains(&rule["negative"].as_str().unwrap_or(""))
            {
                if rule["max_skew"].as_i64().is_some_and(|limit| skew > limit) {
                    return Ok(None);
                }
                if let Some(limit) = rule["max_uncoupled"].as_i64()
                    && diagnostics
                        .iter()
                        .find(|r| r["name"] == rule["name"])
                        .is_some_and(|r| {
                            r["nets"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .any(|net| n(net, "uncoupled_nm", 0) > limit)
                        })
                {
                    return Ok(None);
                }
            }
        }
        Ok(Some(
            json!({"strategy":"coupled_layer_detour","gap":self.gap,
            "skew_nm":skew,"via_count":2*transitions,
            "transitions":transitions,"transition_limit":self.limit,
            "layers":(0..=transitions).map(|i|self.foil(i)).collect::<Vec<_>>(),
            "lengths_nm":lengths.map(|v|v.round() as i64),"segments":segments}),
        ))
    }
}
