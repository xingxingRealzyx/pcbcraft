//! Permission for a signal load tapped off an uninterrupted supply trunk.
//! Neither the trunk nor any existing supply object becomes editable.
use super::super::evaluate;
use super::{Policy, Result, Value, body, coord, engineering, geometry, objects, text, xy};
use std::collections::BTreeSet;

fn layer(o: &Value) -> Option<&str> {
    o["layer"].as_str().map(geometry::layer_name)
}

fn interior(trunk: &Value, point: [i64; 2]) -> Option<[i64; 2]> {
    let a = xy(trunk).ok()?;
    let b = [coord(trunk, "x2").ok()?, coord(trunk, "y2").ok()?];
    let axis = match (a[0] == b[0], a[1] == b[1]) {
        (true, false) => 1,
        (false, true) => 0,
        _ => return None,
    };
    let mut tap = a;
    tap[axis] = point[axis];
    (a[axis].min(b[axis]) < tap[axis] && tap[axis] < a[axis].max(b[axis])).then_some(tap)
}

pub(in crate::design::workflow) fn power_tap<'a>(
    data: &'a Value,
    part: &Value,
) -> Option<(&'a Value, &'a Value)> {
    let id = part["id"].as_str()?;
    if part["type"] != "footprint"
        || part["locked"] == true
        || part.get("parent").is_some()
        || body(part).is_none()
        || layer(part).is_none()
    {
        return None;
    }
    let mut pads = objects(data).filter(|p| p["parent"] == id);
    let (a, b) = (pads.next()?, pads.next()?);
    if pads.next().is_some()
        || [a, b].iter().any(|p| {
            p["type"] != "pad"
                || p["locked"] == true
                || layer(p) != layer(part)
                || p["mount"] != "smd"
                || p["drill"].as_i64().unwrap_or(0) != 0
                || p.get("layers").is_some()
                || p.get("contours").is_some()
                || text(p, "net").is_err()
                || xy(p).is_err()
        })
    {
        return None;
    }
    let (pad, signal) = if engineering::is_power_or_ground(data, a["net"].as_str()?) {
        (a, b)
    } else {
        (b, a)
    };
    let rail = pad["net"].as_str()?;
    if !engineering::is_power_or_ground(data, rail)
        || engineering::is_ground(data, rail)
        || matches!(rail.to_ascii_uppercase().as_str(), "SW" | "LX" | "VSSA")
        || engineering::is_power_or_ground(data, signal["net"].as_str()?)
    {
        return None;
    }
    let mut found = None;
    for o in objects(data).filter(|o| {
        o["net"] == rail
            && o["id"] != pad["id"]
            && (o["type"] == "via" || layer(o) == layer(pad) || o.get("layers").is_some())
    }) {
        let (contacts, unknown) = geometry::connectivity_contacts(&[pad.clone(), o.clone()], &[]);
        if !unknown.is_empty() {
            return None;
        }
        if contacts.is_empty() {
            continue;
        }
        if found.is_some()
            || o["type"] != "track"
            || !engineering::replaceable_copper(o)
            || layer(o) != layer(pad)
            || coord(o, "width").ok()? <= 0
        {
            return None;
        }
        interior(o, xy(pad).ok()?)?;
        found = Some((pad, o));
    }
    found
}

pub(in crate::design::workflow) fn discover_taps(
    data: &Value,
    policy: &Policy,
    baseline: &Value,
) -> BTreeSet<String> {
    let intruders = evaluate::intruders(baseline);
    if intruders.is_empty() {
        return BTreeSet::new();
    }
    let parents: BTreeSet<_> = objects(data)
        .filter_map(|pad| {
            let net = pad["net"].as_str()?;
            (pad["type"] == "pad"
                && intruders.contains(net)
                && !engineering::is_power_or_ground(data, net)
                && !objects(data).any(|o| {
                    o["net"] == net
                        && o["locked"] == true
                        && matches!(o["type"].as_str(), Some("track" | "via"))
                })
                && policy.nets.as_ref().is_none_or(|scope| scope.contains(net)))
            .then(|| pad["parent"].as_str())
            .flatten()
        })
        .collect();
    objects(data)
        .filter_map(|p| {
            if p["type"] != "footprint" || !parents.contains(p["id"].as_str()?) {
                return None;
            }
            let name = text(p, "name").ok()?;
            power_tap(data, p)?;
            (objects(data)
                .filter(|o| o["type"] == "footprint" && o["name"] == name)
                .count()
                == 1)
                .then(|| name.to_owned())
        })
        .collect()
}

pub(in crate::design::workflow) fn authorize_taps(
    data: &Value,
    policy: &Policy,
    baseline: &Value,
) -> Result<()> {
    let allowed = discover_taps(data, policy, baseline);
    for f in objects(data).filter(|o| {
        o["type"] == "footprint"
            && o["name"]
                .as_str()
                .is_some_and(|name| policy.movable.contains(name) && !allowed.contains(name))
    }) {
        if power_tap(data, f).is_some() {
            return Err(format!(
                "{} 未连接侵入差分通道的信号，不能移动其电源焊盘",
                f["name"]
            ));
        }
    }
    Ok(())
}

// Match each new supply object one-to-one to an actual transported land. The
// only permitted branch runs from the perpendicular projection to its centre.
pub(super) fn verify(
    data: &Value,
    moved: &[(String, String, [i64; 2])],
    mut branches: Vec<&Value>,
) -> Result<()> {
    let find = |id: &str| {
        objects(data)
            .find(|o| o["id"] == id)
            .ok_or("缺少电源支接对象")
    };
    for (pad_id, trunk_id, old_land) in moved {
        let (pad, trunk) = (find(pad_id)?, find(trunk_id)?);
        let land = xy(pad)?;
        let tap = interior(trunk, land).ok_or("电源支接点超出原干线")?;
        let original = interior(trunk, *old_land).ok_or("原电源接点不在干线内部")?;
        let same_offset = (0..2).all(|i| land[i] - tap[i] == old_land[i] - original[i]);
        if land == tap || same_offset {
            // A rotated rectangular land might not still reach the copper.
            let (contacts, unknown) =
                geometry::connectivity_contacts(&[pad.clone(), trunk.clone()], &[]);
            if !unknown.is_empty() || contacts.is_empty() {
                return Err("新焊盘未与原电源干线直接接触".into());
            }
            continue;
        }
        let i = branches
            .iter()
            .position(|line| {
                line["net"] == trunk["net"]
                    && line["width"] == trunk["width"]
                    && layer(line) == layer(trunk)
                    && xy(line).ok() == Some(tap)
                    && line["x2"] == land[0]
                    && line["y2"] == land[1]
            })
            .ok_or("移动支接器件必须落在原干线上或增加同层同宽正交支线")?;
        branches.swap_remove(i);
    }
    if !branches.is_empty() {
        return Err("不允许添加无关电源支线".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn board() -> Value {
        json!({"objects":[
            {"type":"footprint","id":"f","name":"P8","x":0,"y":0,"layer":"F.Cu","w":1_600_000,"h":800_000},
            {"type":"pad","id":"p","net":"VDD","x":-800_000,"y":0,"mount":"smd","layer":"Top Layer","parent":"f","w":800_000,"h":800_000},
            {"type":"pad","id":"s","net":"ENABLE","x":800_000,"y":0,"mount":"smd","layer":"Top Layer","parent":"f","w":800_000,"h":800_000},
            {"type":"track","id":"t","net":"VDD","layer":"F.Cu","width":500_000,"x":-600_000,"y":-5_000_000,"x2":-600_000,"y2":5_000_000}
        ]})
    }

    #[test]
    fn tap_permissions_require_a_real_crossing_and_one_continuous_rail() {
        let d = board();
        let policy = Policy {
            follow_power_taps: true,
            movable: BTreeSet::from(["P8".into()]),
            ..Policy::default()
        };
        let report = json!({"diagnostics":[{"code":"PAIR_COMPONENT_CROSSING","net":"ENABLE"}]});
        assert!(authorize_taps(&d, &policy, &Value::Null).is_err());
        assert_eq!(discover_taps(&d, &policy, &report), policy.movable);
        assert!(authorize_taps(&d, &policy, &report).is_ok());
        let limited = Policy {
            nets: Some(BTreeSet::from(["OTHER".into()])),
            ..policy
        };
        assert!(discover_taps(&d, &limited, &report).is_empty());
        for (i, k, v) in [
            (0, "locked", json!(true)),
            (1, "mount", json!("tht")),
            (2, "locked", json!(true)),
            (3, "y", json!(0)),
            (3, "locked", json!(true)),
            (3, "net", json!("VCC")),
        ] {
            let mut modified = d.clone();
            modified["objects"][i][k] = v;
            assert!(
                power_tap(&modified, &modified["objects"][0]).is_none(),
                "{i} {k}"
            );
        }
        let mut interrupted = d.clone();
        interrupted["objects"].as_array_mut().unwrap().push(
            json!({"type":"track","id":"b","net":"VDD","layer":"F.Cu","width":500_000,"x":-600_000,"y":0,"x2":-3_000_000,"y2":0}));
        assert!(power_tap(&interrupted, &interrupted["objects"][0]).is_none());
    }

    #[test]
    fn power_branch_is_optional_only_on_the_existing_trunk_and_cannot_be_repurposed() {
        let mut d = board();
        let moved = vec![("p".to_owned(), "t".to_owned(), [-800_000, 0])];
        let branch = json!({"type":"track","id":"new","net":"VDD","layer":"F.Cu","width":500_000,
            "x":-600_000,"y":0,"x2":-2_600_000,"y2":0});
        d["objects"][1]["y"] = json!(1_000_000);
        assert!(verify(&d, &moved, vec![]).is_ok());
        d["objects"][1]["y"] = json!(0);
        d["objects"][1]["x"] = json!(-600_000);
        assert!(verify(&d, &moved, vec![]).is_ok());
        assert!(verify(&d, &moved, vec![&branch]).is_err());
        d["objects"][1]["x"] = json!(-2_600_000);
        assert!(verify(&d, &moved, vec![]).is_err());
        assert!(verify(&d, &moved, vec![&branch]).is_ok());
        assert!(verify(&d, &moved, vec![&branch, &branch]).is_err());
        for (key, value) in [
            ("y", json!(200_000)),
            ("x2", json!(123)),
            ("width", json!(150_000)),
            ("layer", json!("B.Cu")),
            ("net", json!("VCC")),
        ] {
            let mut altered = branch.clone();
            altered[key] = value;
            assert!(verify(&d, &moved, vec![&altered]).is_err(), "{key}");
        }
    }
}
