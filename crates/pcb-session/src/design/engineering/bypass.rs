//! A bypass is a pin, a capacitor, and a return pad. Only count a path on
//! demonstrably connected copper. Unsupported plane paths stay unmeasured.
use super::{Result, Value, json, layer, n, pdn, rows, si, signal, text, xy};
use crate::design::{connectivity, stackup};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Requirement {
    pad: String,
    capacitor: String,
    return_pad: String,
    max_loop_nm: i64,
    max_feed_nm: Option<i64>,
    min_farads: Option<f64>,
    ground_net: Option<String>,
}
fn parse(r: &Value) -> Result<Vec<Requirement>> {
    r.get("decoupling").map_or(Ok(vec![]), |v| {
        serde_json::from_value(v.clone()).map_err(|e| format!("去耦规则无效，{e}"))
    })
}
pub(super) fn validate(r: &Value) -> Result<()> {
    let spec = parse(r)?;
    if spec.len() > 256 {
        return Err("去耦回路上限为 256 组".into());
    }
    let mut unique = BTreeSet::new();
    for s in &spec {
        if [&s.pad, &s.capacitor, &s.return_pad]
            .iter()
            .any(|x| x.trim().is_empty())
            || s.pad == s.return_pad
            || !unique.insert((&s.pad, &s.capacitor))
            || s.ground_net.as_ref().is_some_and(|n| n.trim().is_empty())
            || !(1..=2_000_000_000).contains(&s.max_loop_nm)
            || s.max_feed_nm.is_some_and(|x| x <= 0 || x > s.max_loop_nm)
            || s.min_farads.is_some_and(|x| !(1e-15..=1.).contains(&x))
        {
            return Err("去耦回路声明重复，或引脚、电容、容量与长度限制无效".into());
        }
    }
    Ok(())
}
fn unique<'a>(data: &'a Value, kind: &str, name: &str) -> Result<&'a Value> {
    let mut found = rows(data).filter(|o| o["type"] == kind && o["name"] == name);
    let obj = found.next().ok_or_else(|| format!("缺少 {name}"))?;
    if found.next().is_some() {
        return Err(format!("{name} 不唯一"));
    }
    Ok(obj)
}
fn distance(a: [i64; 2], b: [i64; 2]) -> f64 {
    (a[0].abs_diff(b[0]) as f64).hypot(a[1].abs_diff(b[1]) as f64)
}
// A straight, completely covered sheet chord between two plated access points
// gives a conservative geometric route. Reach vias on a track stub or a second
// proven fill chord on the pad face. Count both stubs and both layer changes.
pub(in crate::design) fn length(
    data: &Value,
    scene: &Value,
    net: &str,
    a: &Value,
    b: &Value,
    limit: i64,
) -> Result<(i64, &'static str)> {
    if [a, b].iter().any(|o| {
        o["intentional_nc"] == true
            || o["mount"] == "np_thru_hole"
            || o["plated"] == false && n(o, "drill", 0) > 0
    }) {
        return Err("去耦端点不能是非金属化孔或未连接焊盘".into());
    }
    let sum = |path: Vec<[f64; 6]>| {
        path.iter()
            .map(|s| (s[0] - s[3]).hypot(s[1] - s[4]).hypot(s[2] - s[5]) * 1e6)
            .sum::<f64>()
    };
    let planes: BTreeSet<_> = rows(data)
        .filter(|o| super::is_plane(o) && o["net"] == net && o["filled"] == true)
        .map(layer)
        .collect();
    let direct = si::path(scene, net, text(a, "id")?, text(b, "id")?);
    if let Ok(path) = direct {
        return Ok((sum(path).ceil() as i64, "tracks"));
    }
    if planes.is_empty() {
        return Err(format!("{net} 无连续可测铜路"));
    }
    let layers = stackup::names(data);
    let z = stackup::positions_nm(data, &layers);
    let mut best = f64::INFINITY;
    let sheets: BTreeMap<_, _> = planes
        .into_iter()
        .map(|side| (side, signal::filled_chord(data, net, side)))
        .collect();
    for (&side, covered) in &sheets {
        let index = stackup::index(side, &layers).ok_or("参考面无效")?;
        let ports = |pad: &Value, other: &Value| -> Result<Vec<([i64; 2], f64)>> {
            let face = stackup::index(layer(pad), &layers).ok_or("去耦焊盘层无效")?;
            let mut result = vec![];
            if super::routing::on_layer(pad, side) {
                result.push((xy(pad), z[face].abs_diff(z[index]) as f64));
            }
            let vias = rows(data).filter(|o| {
                o["type"] == "via"
                    && o["net"] == net
                    && o["plated"] != false
                    && n(o, "drill", 0) > 0
                    && super::routing::on_layer(o, side)
                    && super::routing::on_layer(o, layer(pad))
            });
            let depth = z[face].abs_diff(z[index]) as f64;
            for via in vias {
                let len = distance(xy(pad), xy(via));
                // A farther via can be the only accessible one. Use a lower
                // bound on the route, never the via's proximity rank.
                let lower_bound = len + depth + distance(xy(via), xy(other));
                if lower_bound >= best {
                    continue;
                }
                if len > 0.
                    && !rows(data).any(|o| {
                        o["type"] == "track"
                            && o["net"] == net
                            && layer(o) == layer(pad)
                            && o.get("mid_x").is_none()
                            && o.get("pts").is_none()
                            && ((xy(o) == xy(pad) && super::end(o) == xy(via))
                                || (xy(o) == xy(via) && super::end(o) == xy(pad)))
                    })
                    && (lower_bound > limit as f64
                        || !sheets
                            .get(layer(pad))
                            .is_some_and(|access| access(xy(pad), xy(via))))
                {
                    continue;
                }
                result.push((xy(via), len + depth));
            }
            Ok(result)
        };
        let start = ports(a, b)?;
        let end = ports(b, a)?;
        for &(p, l) in &start {
            for &(q, r) in &end {
                let len = l + distance(p, q) + r;
                if len < best && (p == q || covered(p, q)) {
                    best = len;
                }
            }
        }
    }
    if !best.is_finite() {
        return Err(format!("{net} 缺少可验证的直连或连续平面路径"));
    }
    Ok((best.ceil() as i64, "plane_chord"))
}
// One numbered terminal may have several separate copper lands. A shared
// label alone never bridges copper. Only admit an alternate on the same
// measured island and face as the specified physical pad.
type Groups = std::collections::HashMap<String, Vec<Option<usize>>>;
type ReturnCache = BTreeMap<String, Option<Groups>>;
fn returns<'a>(data: &'a Value, ground: &'a Value, cache: &mut ReturnCache) -> Vec<&'a Value> {
    let mut pads = vec![ground];
    if ground["number"]
        .as_str()
        .is_none_or(|s| s.trim().is_empty())
        || ground["parent"].as_str().is_none_or(str::is_empty)
        || ground["intentional_nc"] == true
        || ground["mount"] == "np_thru_hole"
        || ground["plated"] == false && n(ground, "drill", 0) > 0
    {
        return pads;
    }
    let mut alternatives = rows(data)
        .filter(|o| {
            o["type"] == "pad"
                && o["parent"] == ground["parent"]
                && o["number"] == ground["number"]
                && o["net"] == ground["net"]
                && o["id"] != ground["id"]
                && layer(o) == layer(ground)
        })
        .peekable();
    if alternatives.peek().is_none() {
        return pads;
    }
    let Some(net) = ground["net"].as_str() else {
        return pads;
    };
    let Some(groups) = cache
        .entry(net.to_owned())
        .or_insert_with(|| connectivity::routing_groups(data, net).ok())
        .as_ref()
    else {
        return pads;
    };
    let Some(side) = stackup::index(layer(ground), &stackup::names(data)) else {
        return pads;
    };
    let island = |pad: &Value| {
        groups
            .get(pad["id"].as_str()?)?
            .get(side)
            .copied()
            .flatten()
    };
    if let Some(pin) = island(ground) {
        pads.extend(alternatives.filter(|pad| island(pad) == Some(pin)));
    }
    pads
}
fn best_return<'a>(
    data: &'a Value,
    scene: &Value,
    net: &str,
    ret: &Value,
    ground: &'a Value,
    limit: i64,
    cache: &mut ReturnCache,
) -> Result<(i64, &'static str, &'a Value)> {
    let mut pads = returns(data, ground, cache);
    pads.sort_by(|a, b| distance(xy(a), xy(ret)).total_cmp(&distance(xy(b), xy(ret))));
    let mut best = None;
    let mut error = String::new();
    for pad in pads {
        if best.is_some_and(|(len, _, _)| distance(xy(pad), xy(ret)) >= len as f64) {
            break;
        }
        match length(data, scene, net, ret, pad, limit) {
            Ok((len, method)) if best.is_none_or(|(old, _, _)| len < old) => {
                best = Some((len, method, pad));
            }
            Err(why) => error = why,
            _ => {}
        }
    }
    best.ok_or(error)
}
fn measure(
    data: &Value,
    scene: &Value,
    s: &Requirement,
    v: &mut Value,
    cache: &mut ReturnCache,
) -> Result<bool> {
    let supply = unique(data, "pad", &s.pad)?;
    v["object_id"] = supply["id"].clone();
    let ground = unique(data, "pad", &s.return_pad)?;
    let net = text(supply, "net")?;
    v["net"] = json!(net);
    let gnd = s.ground_net.as_deref().unwrap_or("GND");
    if !supply["parent"].is_string()
        || supply["parent"] != ground["parent"]
        || ground["net"] != gnd
        || net == gnd
    {
        return Err("电源脚和回流脚须属于同一器件，网络须匹配".into());
    }
    let cap = unique(data, "footprint", &s.capacitor)?;
    let value = cap["value"]
        .as_str()
        .and_then(pdn::farads)
        .ok_or("无法确定标称电容值")?;
    let pins: Vec<_> = rows(data)
        .filter(|o| o["parent"] == cap["id"] && o["type"] == "pad")
        .collect();
    if cap["id"] == supply["parent"] || pins.len() != 2 {
        return Err("需要独立的两端电容".into());
    }
    let active = pins
        .iter()
        .find(|o| o["net"] == net)
        .ok_or("电容供电网络不匹配")?;
    let ret = pins
        .iter()
        .find(|o| o["net"] == gnd)
        .ok_or("电容回流网络不匹配")?;
    v["farads"] = json!(value);
    v["capacitor_pad"] = active["name"].clone();
    let (feed, method) = length(
        data,
        scene,
        net,
        supply,
        active,
        s.max_feed_nm.unwrap_or(s.max_loop_nm),
    )?;
    v["feed_nm"] = json!(feed);
    v["feed_method"] = json!(method);
    let (back, method, land) =
        best_return(data, scene, gnd, ret, ground, s.max_loop_nm - feed, cache)?;
    v["measured_return_pad"] = land["name"].clone();
    v["measured_return_id"] = land["id"].clone();
    v["return_nm"] = json!(back);
    v["return_method"] = json!(method);
    v["loop_nm"] = json!(feed + back);
    Ok(feed + back <= s.max_loop_nm
        && s.max_feed_nm.is_none_or(|x| feed <= x)
        && s.min_farads.is_none_or(|x| value >= x))
}
pub(super) fn audit(data: &Value, out: &mut Vec<Value>) -> Vec<Value> {
    let Ok(spec) = parse(&data["rules"]) else {
        out.push(json!({"severity":"error","code":"BYPASS","message":"无效的去耦回路规则"}));
        return vec![];
    };
    if spec.is_empty() {
        return vec![];
    }
    let mut scene = data.clone();
    if let Some(list) = scene["objects"].as_array_mut() {
        list.retain(|o| o["type"] != "zone");
    }
    let mut results = Vec::with_capacity(spec.len());
    let mut cache = ReturnCache::new();
    for rule in &spec {
        let mut entry = json!({
            "pad":rule.pad, "capacitor":rule.capacitor,"return_pad":rule.return_pad,
            "max_loop_nm":rule.max_loop_nm,"max_feed_nm":rule.max_feed_nm,"min_farads":rule.min_farads
        });
        let measured = measure(data, &scene, rule, &mut entry, &mut cache);
        entry["status"] = json!(match measured {
            Ok(true) => "pass",
            Ok(false) => "fail",
            Err(_) => "unmeasured",
        });
        if entry["status"] != "pass" {
            let reason = measured
                .err()
                .unwrap_or_else(|| "容量或铜路长度超限".into());
            entry["reason"] = json!(reason);
            out.push(json!({
                "severity":"error","code":"BYPASS","object_id":entry["object_id"],"net":entry["net"],
                "message":format!("{} → {} → {} · {}",rule.pad,rule.capacitor,rule.return_pad,reason)
            }));
        }
        results.push(entry);
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill(side: &str, left: i64, right: i64) -> Value {
        json!({"type":"zone","net":"RET","layer":side,"filled":true,
            "filled_polygons":[[[left, -100_000],[right,-100_000],[right,100_000]],
                               [[left, -100_000],[right,100_000],[left,100_000]]]})
    }

    fn fixture() -> Value {
        let mut objects = vec![];
        for (id, x) in [("a", 0), ("b", 7_000_000)] {
            objects.push(json!({"id":id,"type":"pad","x":x,"y":0,"mount":"smd",
                "layer":"Top Layer","net":"RET","w":200_000,"h":200_000,"shape":"rect"}));
        }
        for (x, y) in (1..=9)
            .map(|i| (i * 120_000, 800_000))
            .chain([(2_000_000, 0), (6_000_000, 0)])
        {
            objects.push(json!({"id":format!("via{x}"),"type":"via","x":x,"y":y,
                "layer":"F.Cu","end_layer":"B.Cu","drill":50000,"diameter":90000,"net":"RET"}));
        }
        objects.extend([
            fill("F.Cu", -100_000, 2_100_000),
            fill("F.Cu", 5_900_000, 7_100_000),
            fill("B.Cu", 1_900_000, 6_100_000),
        ]);
        json!({"objects":objects,"board_thickness_nm":1_000_000})
    }

    fn route(data: &Value) -> Result<(i64, &'static str)> {
        let mut scene = data.clone();
        scene["objects"]
            .as_array_mut()
            .unwrap()
            .retain(|o| o["type"] != "zone");
        length(
            data,
            &scene,
            "RET",
            &data["objects"][0],
            &data["objects"][1],
            9_000_000,
        )
    }

    #[test]
    fn reaches_distant_vias_on_real_copper_and_counts_both_layer_changes() {
        let data = fixture();
        assert_eq!(route(&data).unwrap(), (9_000_000, "plane_chord"));
    }

    #[test]
    fn rejects_missing_or_broken_access_and_unplated_vias() {
        let data = fixture();
        for (i, key, value) in [
            (13, "filled", json!(false)),
            (13, "net", json!("OTHER")),
            (13, "filled_polygons", json!([])),
            (11, "plated", json!(false)),
            (15, "filled", json!(false)),
        ] {
            let mut broken = data.clone();
            broken["objects"][i][key] = value;
            assert!(route(&broken).is_err(), "{i} {key}");
        }
        let mut broken = data.clone();
        broken["objects"][13] = fill("F.Cu", -100_000, 1_000_000);
        broken["objects"]
            .as_array_mut()
            .unwrap()
            .push(fill("F.Cu", 1_000_001, 2_100_000));
        assert!(route(&broken).is_err());
        for x in [1_000_000, 4_000_000] {
            let mut drilled = data.clone();
            drilled["objects"].as_array_mut().unwrap().push(json!({
              "type":"pad","id":"hole","mount":"np_thru_hole","x":x,"y":0,
              "drill":50000,"layer":"F.Cu","plated":false}));
            assert!(route(&drilled).is_err());
        }
    }

    #[test]
    fn repeated_pin_requires_identity_and_real_copper() {
        let mut board = fixture();
        let orig = &mut board["objects"][1];
        orig["parent"] = json!("u");
        orig["number"] = json!("9");
        let mut extra = orig.clone();
        extra["id"] = json!("alt");
        extra["x"] = json!(1_000_000);
        board["objects"].as_array_mut().unwrap().push(extra);
        let shortest = |d: &Value| {
            let mut scene = d.clone();
            scene["objects"]
                .as_array_mut()
                .unwrap()
                .retain(|o| o["type"] != "zone");
            let result = best_return(
                d,
                &scene,
                "RET",
                &d["objects"][0],
                &d["objects"][1],
                9_000_000,
                &mut ReturnCache::new(),
            )
            .unwrap();
            (result.0, result.2["id"].clone())
        };
        for (i, obj) in board["objects"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .enumerate()
        {
            if obj["type"] == "zone" {
                obj["id"] = json!(format!("plane{i}"));
            }
        }
        assert_eq!(shortest(&board), (1_000_000, json!("alt")));
        for (key, value) in [("parent", "other"), ("number", "10"), ("net", "different")] {
            let mut other = board.clone();
            other["objects"][16][key] = json!(value);
            assert_eq!(shortest(&other).1, "b");
        }
        board["objects"][15]["filled"] = json!(false);
        assert_eq!(
            returns(&board, &board["objects"][1], &mut ReturnCache::new()).len(),
            1
        );
        // The nearer land is connected to the capacitor, but not to the target.
        assert!(
            best_return(
                &board,
                &board,
                "RET",
                &board["objects"][0],
                &board["objects"][1],
                9_000_000,
                &mut ReturnCache::new()
            )
            .is_err()
        );
    }
}
