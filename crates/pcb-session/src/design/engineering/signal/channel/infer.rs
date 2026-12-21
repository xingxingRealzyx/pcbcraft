//! Automatic pair monitoring and conservative identification on undeclared boards.
use super::{Trace, Value, cross, json, layer, sub};
use crate::design::{engineering, geometry};
use std::collections::{BTreeMap, BTreeSet};

#[cfg(test)]
mod tests;

fn coord(v: &Value) -> Option<i64> {
    v.as_i64().filter(|n| n.unsigned_abs() <= 2_000_000_000)
}
fn items(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
// Require significant parallel overlap at close spacing, not just matching
// names or traces passing each other on different copper layers.
fn evidence(
    positive: &Value,
    negative: &Value,
    clearance: i64,
    channels: bool,
) -> Option<(i64, i64)> {
    let width = coord(&positive["width"])?;
    if width <= 0 || positive["width"] != negative["width"] || layer(positive) != layer(negative) {
        return None;
    }
    let trace = |o: &Value| {
        if ["mid_y", "points", "layers"]
            .iter()
            .any(|k| o.get(*k).is_some())
        {
            return false;
        }
        ["x", "y", "x2", "y2"]
            .iter()
            .all(|k| coord(&o[*k]).is_some())
    };
    if !trace(positive) || !trace(negative) {
        return None;
    }
    let a = Trace::from(positive)?;
    let b = Trace::from(negative)?;
    let (lo, hi) = a.coupled(&b, f64::INFINITY)?;
    let overlap = (hi - lo).round() as i64;
    let gap = cross(sub(b.a, a.a), a.dir).abs().round() as i64 - width;
    let close = gap <= 2 * clearance.max(width);
    // A track can fit between less tightly spaced legs. Protect them only
    // with sustained parallelism, without inventing a coupling rule.
    let sustained = channels && gap <= 4 * clearance.max(width) && overlap >= 4 * (gap + width);
    if overlap < 3 * width || gap < clearance || !(close || sustained) {
        return None;
    }
    // The inferred upper gap is a measuring window only. Do not turn the
    // observed spacing into a new copper clearance, skew or impedance rule.
    Some((overlap, (gap + width / 20).max(width).min(2_000_000_000)))
}

pub(super) fn mate(name: &str) -> Option<String> {
    [
        ("+", "-"),
        ("_DP", "_DM"),
        ("_P", "_N"),
        ("_dp", "_dm"),
        ("_p", "_n"),
    ]
    .iter()
    .find_map(|(a, b)| {
        let stem = name.strip_suffix(a)?;
        (!stem.is_empty()).then(|| format!("{stem}{b}"))
    })
}

// Passive crystals bridge two oscillator pins. The case pins must return to
// ground. A Y reference or a net class alone is not evidence of a resonator.
fn passive_crystal(data: &Value, body: &Value) -> bool {
    let library = body["library"].as_str().unwrap_or_default();
    let category = body["model_key"]
        .as_str()
        .and_then(|key| data["models"][key]["manifest"]["part"]["origin"]["category"].as_str())
        .unwrap_or_default();
    let kind = body["symbol_kind"].as_str().unwrap_or_default();
    let identity = format!("{library} {kind} {category}").to_ascii_uppercase();
    if !identity
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| matches!(word, "CRYSTAL" | "XTAL" | "无源晶振" | "晶体谐振器"))
    {
        return false;
    }
    let value = body["value"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if [
        "OSC",
        "TCXO",
        "VCXO",
        "OCXO",
        "MEMS",
        "LVDS",
        "PECL",
        "HCSL",
        "有源晶振",
        "CONNECTOR",
        "SOCKET",
        "连接器",
    ]
    .iter()
    .any(|marker| identity.contains(marker) || value.contains(marker))
    {
        return false;
    }
    !items(&data["nets"])
        .iter()
        .filter(|n| !engineering::is_ground(data, n["name"].as_str().unwrap_or_default()))
        .flat_map(|n| items(&n["pins"]))
        .any(|pin| {
            pin["reference"] == body["name"]
                && pin["electrical_type"]
                    .as_str()
                    .is_some_and(|t| t != "passive")
        })
}

// Follow at most one fitted two-terminal matching resistor or inductor.
// On the intermediate net allow only the resonator, that series part and
// grounded load capacitors. A branch into another circuit is ambiguous.
fn crystal_pairs(data: &Value) -> BTreeSet<(&str, &str)> {
    let objects = items(&data["objects"]);
    let mounted = || {
        objects
            .iter()
            .filter(|o| o["type"] == "footprint" && o["dnp"] != true)
    };
    let ids: BTreeSet<_> = mounted()
        .filter(|o| passive_crystal(data, o))
        .filter_map(|o| o["id"].as_str())
        .collect();
    let mut pairs = BTreeSet::new();
    if ids.is_empty() {
        return pairs;
    }
    let mut pins = BTreeMap::<_, Vec<_>>::new();
    let mut users = BTreeMap::<_, usize>::new();
    for pad in objects
        .iter()
        .filter(|p| p["type"] == "pad" && p["mount"] != "np_thru_hole")
    {
        let net = pad["net"].as_str().unwrap_or_default();
        *users.entry(net).or_default() += 1;
        if let Some(owner) = pad["parent"].as_str() {
            pins.entry(owner).or_default().push(net);
        }
    }
    let mut links = BTreeMap::new();
    let mut crystals = vec![];
    for body in mounted() {
        let Some(id) = body["id"].as_str() else {
            continue;
        };
        let Some(nets) = pins.remove(id) else {
            continue;
        };
        if nets.iter().any(|n| n.is_empty()) {
            continue;
        }
        let prefix = body["name"]
            .as_str()
            .unwrap_or_default()
            .trim_end_matches(|c: char| c.is_ascii_digit());
        if ids.contains(id) && matches!(nets.len(), 2 | 4) {
            let legs: Vec<_> = nets
                .iter()
                .copied()
                .filter(|net| !engineering::is_ground(data, net))
                .collect();
            if let [a, b] = legs[..] {
                if a != b
                    && !engineering::is_power_or_ground(data, a)
                    && !engineering::is_power_or_ground(data, b)
                {
                    crystals.push([a, b]);
                }
            }
        } else if let [a, b] = nets[..] {
            for (src, dst) in [(a, b), (b, a)] {
                if prefix.eq_ignore_ascii_case("C") && engineering::is_ground(data, dst) {
                    *users.entry(src).or_default() -= 1;
                } else if matches!(prefix, "L" | "R") && !engineering::is_power_or_ground(data, dst)
                {
                    links.insert(src, dst);
                }
            }
        }
    }
    for [a, b] in crystals {
        for (src, dst) in [(a, b), (b, a)] {
            pairs.insert((src, dst));
            if users[dst] == 2 {
                if let Some(&end) = links.get(dst) {
                    pairs.insert((src, end));
                    pairs.insert((end, src));
                }
            }
        }
    }
    pairs
}

/// Return supplemental monitoring pairs only. Never claim a net which the
/// board's own pair declarations already cover.
pub(in crate::design) fn infer_pairs(data: &Value) -> Vec<Value> {
    infer(data, false)
}
pub(super) fn infer(data: &Value, channels: bool) -> Vec<Value> {
    let rules = &data["rules"];
    let declared = items(&rules["differential_pairs"]);
    let ground: BTreeSet<_> = items(&data["layers"])
        .iter()
        .filter(|l| l["role"] == "ground")
        .filter_map(|l| Some(geometry::layer_name(l["name"].as_str()?)))
        .collect();
    let mut refs = BTreeSet::new();
    let mut tracks = BTreeMap::<&str, Vec<&Value>>::new();
    for o in items(&data["objects"]) {
        let Some(net) = o["net"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        if engineering::is_plane(o) && o["filled"] != false && ground.contains(layer(o)) {
            refs.insert(net);
        }
        if o["type"] == "track" {
            tracks.entry(net).or_default().push(o);
        }
    }
    let mut out = vec![];
    let mut resonators = None;
    let clearance = coord(&rules["clearance"]).unwrap_or(0).max(0);
    for (&p, a) in &tracks {
        let Some(n) = mate(p) else { continue };
        let Some(b) = tracks.get(n.as_str()) else {
            continue;
        };
        let name = format!("auto:{p}");
        if declared.iter().any(|r| {
            r["name"] == name
                || [p, n.as_str()]
                    .iter()
                    .any(|net| r["positive"] == *net || r["negative"] == *net)
        }) || engineering::is_power_or_ground(data, p)
            || engineering::is_power_or_ground(data, &n)
        {
            continue;
        }
        let Some((_, gap)) = a
            .iter()
            .flat_map(|x| {
                b.iter()
                    .filter_map(move |y| evidence(x, y, clearance, channels))
            })
            .max()
        else {
            continue;
        };
        if resonators
            .get_or_insert_with(|| crystal_pairs(data))
            .contains(&(p, n.as_str()))
        {
            continue;
        }
        let mut pair = json!({"name":name,"positive":p,"negative":n,"max_gap":gap});
        if refs.len() == 1 && !refs.contains(p) && !refs.contains(n.as_str()) {
            pair["reference_net"] = json!(refs.first());
        }
        out.push(pair);
    }
    out
}
