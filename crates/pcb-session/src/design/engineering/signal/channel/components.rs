//! A pass-through needs two independent signal pairs on opposite pad rows.
//! Merely touching both legs (terminator, pull-up, TVS, IC or connector)
//! provides no evidence of a differential series path.
use super::{Channel, P, Value, Window, dot, layer, n, pos, rows, sub, xy};
use crate::design::{engineering, geometry};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy)]
struct Leg<'a> {
    body: &'a Value,
    input: &'a Value,
    output: &'a Value,
}

fn passive(body: &Value, four: bool) -> bool {
    let reference = body["name"]
        .as_str()
        .unwrap_or_default()
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_ascii_uppercase();
    if matches!(
        reference.as_str(),
        "U" | "IC" | "J" | "P" | "CN" | "SW" | "Q" | "D" | "Y" | "X"
    ) {
        return false;
    }
    if !four
        || matches!(
            reference.as_str(),
            "L" | "FB" | "FL" | "CM" | "CMC" | "LF" | "RN" | "RA"
        )
    {
        return true;
    }
    let library = body["library"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    [
        "choke",
        "cmc",
        "filter",
        "common_mode",
        "commonmode",
        "array",
    ]
    .iter()
    .any(|s| library.contains(s))
}

// A rotated rectangle projects onto a line with half-length
// (|cos| * w + |sin| * h) / 2. Circular pads are rotation-invariant.
fn extent(pad: &Value, axis: P) -> f64 {
    if let Some(path) = geometry::pad_polygon(pad) {
        let center = pos(xy(pad));
        return path
            .into_iter()
            .map(|p| dot(sub(pos(p), center), axis))
            .fold(0., f64::max);
    }
    let w = n(pad, "w", 0) as f64;
    let h = n(pad, "h", 0) as f64;
    if pad["shape"] == "circle" {
        return w * 0.5;
    }
    let (s, c) = pad["rotation"]
        .as_f64()
        .unwrap_or_default()
        .to_radians()
        .sin_cos();
    (dot([c, s], axis).abs() * w + dot([-s, c], axis).abs() * h) * 0.5
}

fn gap(positive: Leg<'_>, negative: Leg<'_>) -> Option<Window> {
    let pads = [
        positive.input,
        positive.output,
        negative.input,
        negative.output,
    ];
    if pads
        .iter()
        .any(|o| layer(o) != layer(positive.input) || n(o, "w", 0) <= 0 || n(o, "h", 0) <= 0)
    {
        return None;
    }
    let origin = pos(xy(positive.input));
    let vector = |p: &Value| sub(pos(xy(p)), origin);
    let dx = vector(positive.output);
    let length = dx[0].hypot(dx[1]);
    if length < 1. {
        return None;
    }
    let axis = dx.map(|v| v / length);
    let normal = [-axis[1], axis[0]];
    let x = pads.map(|p| dot(vector(p), axis));
    let y = pads.map(|p| dot(vector(p), normal));
    // For asymmetric lands use the support in the direction of the slot.
    let w = [0, 1, 2, 3].map(|i| extent(pads[i], if i % 2 == 0 { axis } else { axis.map(|v| -v) }));
    let h = pads.map(|p| extent(p, normal));
    let below = pads.map(|p| extent(p, normal.map(|v| -v)));
    let radius = [0, 1, 2, 3].map(|i| h[i].max(below[i]));
    // Require neighboring lanes, approximately parallel, and an actual
    // open slot shared by *both* lanes, even if they are slightly staggered.
    if (y[2] - y[3]).abs() > radius[2].min(radius[3])
        || x[3] <= x[2]
        || y[2] * y[3] <= 0.
        || y[2].abs() > 2.5 * (radius[0] + radius[2])
        || y[3].abs() > 2.5 * (radius[1] + radius[3])
    {
        return None;
    }
    let start = w[0].max(x[2] + w[2]);
    let stop = (length - w[1]).min(x[3] - w[3]);
    if stop - start < 1. {
        return None;
    }
    let lo = (y[0] - below[0])
        .min(y[2] - below[2])
        .max((y[1] - below[1]).min(y[3] - below[3]));
    let hi = (y[0] + h[0])
        .max(y[2] + h[2])
        .min((y[1] + h[1]).max(y[3] + h[3]));
    if hi - lo < 1. {
        return None;
    }
    let corner = [0, 1].map(|i| origin[i] + axis[i] * start + normal[i] * lo);
    Some(Window::new(corner, [axis, normal], [stop - start, hi - lo]))
}

fn channel(positive: Leg<'_>, negative: Leg<'_>, pair: &Value) -> Option<Channel> {
    if positive.body["library"] != negative.body["library"]
        || positive.body["value"] != negative.body["value"]
    {
        return None;
    }
    let mut c = Channel::new(pair, layer(positive.input), gap(positive, negative)?);
    for leg in [positive, negative] {
        let reference = leg.body["name"]
            .as_str()
            .filter(|s| !s.is_empty())
            .or_else(|| leg.body["id"].as_str())?;
        c.protected_refs.push(reference.to_owned());
    }
    c.protected_refs.sort();
    c.protected_refs.dedup();
    c.other_side = Some([
        positive.output["net"].as_str()?.to_owned(),
        negative.output["net"].as_str()?.to_owned(),
    ]);
    Some(c)
}

pub(super) fn windows(data: &Value, pairs: &[&Value]) -> Vec<Channel> {
    let mut signals = BTreeMap::new();
    for (i, pair) in pairs.iter().enumerate() {
        for (polarity, k) in ["positive", "negative"].iter().enumerate() {
            if let Some(net) = pair[*k].as_str() {
                signals.insert(net, (i, polarity));
            }
        }
    }
    let mut leaves = BTreeMap::<_, Vec<_>>::new();
    for pad in rows(data).filter(|o| o["type"] == "pad") {
        if let Some(parent) = pad["parent"].as_str() {
            leaves.entry(parent).or_default().push(pad);
        }
    }
    // One verified side suffices when laying out a still-unrouted
    // continuation. Require complementary names and like polarity on
    // both legs. Names alone never create track windows or a monitor.
    let free: BTreeSet<_> = leaves
        .values()
        .filter(|pads| {
            matches!(pads.len(), 2 | 4)
                && pads.iter().any(|p| {
                    p["net"]
                        .as_str()
                        .is_some_and(|net| signals.contains_key(net))
                })
        })
        .flatten()
        .filter_map(|p| p["net"].as_str())
        .filter(|net| !signals.contains_key(net))
        .collect();
    for (i, &net) in free.iter().enumerate() {
        if let Some(mate) = super::infer::mate(net)
            && let Some(&opposite) = free.get(mate.as_str())
            && !engineering::is_power_or_ground(data, net)
            && !engineering::is_power_or_ground(data, opposite)
        {
            signals.insert(net, (pairs.len() + i, 0));
            signals.insert(opposite, (pairs.len() + i, 1));
        }
    }
    let mut singles = BTreeMap::<_, [Vec<Leg<'_>>; 2]>::new();
    let mut out = Vec::new();
    for body in rows(data).filter(|o| o["type"] == "footprint" && o["dnp"] != true) {
        let Some(pads) = body["id"].as_str().and_then(|s| leaves.get(s)) else {
            continue;
        };
        if !matches!(pads.len(), 2 | 4) || !passive(body, pads.len() == 4) {
            continue;
        }
        let mut pins: Vec<_> = pads
            .iter()
            .filter_map(|pad| {
                let &(i, polarity) = signals.get(pad["net"].as_str()?)?;
                Some((i, polarity, *pad))
            })
            .collect();
        if pins.len() != pads.len() {
            continue;
        }
        pins.sort_by_key(|&(i, polarity, _)| (i, polarity));
        let leg = |input, output| Leg {
            body,
            input,
            output,
        };
        match *pins.as_slice() {
            [(a, p, input), (b, q, output)] if a < pairs.len() && a != b && p == q => {
                singles.entry((a, b)).or_default()[p].push(leg(input, output));
            }
            [
                (a, 0, in_pos),
                (b, 1, in_neg),
                (c, 0, out_pos),
                (d, 1, out_neg),
            ] if a < pairs.len() && a == b && c == d && a != c => {
                if let Some(window) = channel(leg(in_pos, out_pos), leg(in_neg, out_neg), pairs[a])
                {
                    out.push(window);
                }
            }
            _ => (),
        }
    }
    for ((a, _), [positive, negative]) in singles {
        for pos in positive {
            for neg in &negative {
                if let Some(window) = channel(pos, *neg, pairs[a]) {
                    out.push(window);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod polygon_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn polygon_diff_channel_projects_the_forward_edge() {
        let pad = json!({"type":"pad","shape":"polygon","x":150,"y":200,"rotation":90,
            "w":200,"h":200,"polygon_nm":[[-100,-100],[20,-100],[20,100],[-100,100]]});
        assert!((extent(&pad, [0., 1.]) - 20.).abs() < 1e-6);
        assert!((extent(&pad, [0., -1.]) - 100.).abs() < 1e-6);
    }
}
