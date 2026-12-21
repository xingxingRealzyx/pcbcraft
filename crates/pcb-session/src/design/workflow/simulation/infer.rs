//! Infer pad-to-pad monitors, never an electrical model of an intervening part.
//! Keep the inferred pad IDs fixed across candidates, even when parts move.
mod branches;
mod contacts;
#[cfg(test)]
mod tests;

use super::{MAX_CASES, Value, json};
pub(in crate::design) use branches::branch_tasks;
use contacts::Contacts;
use std::collections::{BTreeMap, BTreeSet};

type Pins<'a> = [&'a Value; 2];
type Group<'a> = [Vec<&'a Value>; 2];
type Point = [i128; 2];
type Parts<'a> = BTreeMap<&'a str, Vec<&'a Value>>;

fn position(o: &Value) -> Option<Point> {
    let p = [o["x"].as_i64()?, o["y"].as_i64()?];
    p.iter()
        .all(|v| v.unsigned_abs() <= 2_000_000_000)
        .then(|| p.map(i128::from))
}
fn offset(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}
fn dot(a: Point, b: Point) -> i128 {
    a[0] * b[0] + a[1] * b[1]
}

// A reversible single row contains two mirrored differential contacts.
// Interleaving alone is ambiguous, so require collinearity and common centers.
fn mirrored<'a>(pins: &Group<'a>) -> Option<Vec<Pins<'a>>> {
    let mut row = vec![];
    for (side, pads) in pins.iter().enumerate() {
        for &pad in pads {
            row.push((position(pad)?, side, pad));
        }
    }
    // A tiny import offset perpendicular to the row must not reorder pads.
    let span = |axis: usize| {
        let positions = row.iter().map(|r| r.0[axis]);
        positions.clone().max().unwrap_or(0) - positions.min().unwrap_or(0)
    };
    let axis = usize::from(span(1) > span(0));
    row.sort_by_key(|r| r.0[axis]);
    let [(a, sa, pa), (b, sb, pb), (c, sc, pc), (d, sd, pd)] = row[..] else {
        return None;
    };
    if sa == sb || sb == sc || sc == sd {
        return None;
    }
    // Permit only rounding-scale coordinate noise (<= 0.2% of pitch, 1 µm
    // absolute). Test both inner contacts against the full outer span.
    let pitch = (b[axis] - a[axis])
        .min(c[axis] - b[axis])
        .min(d[axis] - c[axis]);
    let tolerance = (pitch / 500).min(1_000);
    let delta = offset(offset(b, a), offset(d, c));
    let dir = offset(d, a);
    if pitch <= 0
        || delta.iter().any(|v| v.abs() > tolerance)
        || [b, c].iter().any(|&p| {
            let inner = offset(p, a);
            (dir[0] * inner[1] - dir[1] * inner[0]).abs() > tolerance * dir[axis]
        })
    {
        return None;
    }
    let pair = |s, one, two| if s == 0 { [one, two] } else { [two, one] };
    Some(vec![pair(sb, pb, pc), pair(sa, pa, pd)])
}

fn other_net<'a>(part: &Parts<'a>, pad: &Value) -> Option<&'a str> {
    let owner = part.get(pad["parent"].as_str()?)?;
    if owner.len() != 2 {
        return None;
    }
    owner.iter().find(|o| o["id"] != pad["id"])?["net"]
        .as_str()
        .filter(|n| !n.is_empty())
}

fn serial(parts: &Parts<'_>, pins: Pins<'_>, all: &[Value]) -> bool {
    let [Some(p), Some(n)] = pins.map(|o| other_net(parts, o)) else {
        return false;
    };
    p != n
        && p != pins[0]["net"]
        && n != pins[1]["net"]
        && all
            .iter()
            .any(|pair| pair["positive"] == p && pair["negative"] == n)
}

// Free-standing pads without owners are paired only when the matching is
// reciprocal and unambiguous at both ends.
fn loose<'a>(pins: &Group<'a>) -> Option<Vec<(Pins<'a>, Pins<'a>)>> {
    let ([p, q], [a, b]) = (&pins[0][..], &pins[1][..]) else {
        return None;
    };
    let distance = |x: &Value, y: &Value| {
        let delta = offset(position(x)?, position(y)?);
        Some(dot(delta, delta))
    };
    let (left, right) = (
        distance(p, a)?.max(distance(q, b)?),
        distance(p, b)?.min(distance(q, a)?),
    );
    if left < right {
        return Some(vec![([p, a], [q, b])]);
    }
    if distance(p, b)?.max(distance(q, a)?) < distance(p, a)?.min(distance(q, b)?) {
        return Some(vec![([p, b], [q, a])]);
    }
    None
}

fn endpoints<'a>(
    groups: Parts<'a>,
    contacts: &Contacts<'a>,
    nets: [&str; 2],
    all: &[Value],
) -> Option<Vec<(Pins<'a>, Pins<'a>)>> {
    let mut ends = vec![];
    let mut repeated = vec![];
    let mut singles = [vec![], vec![]];
    let mut taps = vec![];
    for (owner, pads) in groups {
        let pins: Group<'a> =
            nets.map(|n| pads.iter().copied().filter(|o| o["net"] == n).collect());
        if owner.is_empty() {
            return loose(&pins);
        }
        match (&pins[0][..], &pins[1][..]) {
            ([p], [n]) => ends.push([*p, *n]),
            ([p], []) => singles[0].push(*p),
            ([], [n]) => singles[1].push(*n),
            (p, n) if p.len() == n.len() && p.len() >= 2 => {
                if let Some(options) = contacts.alternatives(owner, &pins) {
                    if !repeated.is_empty() {
                        return None;
                    }
                    repeated = options;
                } else if p.len() == 2 && !contacts.connectors.contains(owner) {
                    taps.extend(pads);
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }
    match (&singles[0][..], &singles[1][..]) {
        ([], []) => {}
        ([p], [n]) if serial(&contacts.parts, [p, n], all) => ends.push([*p, *n]),
        _ => return None,
    }
    if ends.len() == 2 && repeated.is_empty() {
        repeated.push(ends.pop()?);
    }
    let [start] = ends[..] else { return None };
    let mut result = vec![];
    for finish in repeated {
        // Multi-pin devices on a common net can be intermediate taps. Do not
        // choose an arbitrary one as an endpoint or join nets through one.
        for &tap in &taps {
            let i = usize::from(tap["net"] == nets[1]);
            let a = position(start[i])?;
            let dir = offset(position(finish[i])?, a);
            let projection = dot(offset(position(tap)?, a), dir);
            if projection <= 0 || projection >= dot(dir, dir) {
                return None;
            }
        }
        result.push((start, finish));
    }
    Some(result)
}

fn label(pad: &Value) -> &str {
    pad["name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| pad["id"].as_str())
        .unwrap_or_default()
}

pub(super) fn differential(data: &Value, pairs: &[Value]) -> Vec<Value> {
    let contacts = Contacts::new(data);
    let mut result = vec![];
    for pair in pairs {
        let (Some(positive), Some(negative)) =
            (pair["positive"].as_str(), pair["negative"].as_str())
        else {
            continue;
        };
        if positive == negative || positive.is_empty() || negative.is_empty() {
            continue;
        }
        let nets = [positive, negative];
        let Some(groups) = contacts.groups(nets, &pair["reference_net"], MAX_CASES) else {
            continue;
        };
        let Some(choices) = endpoints(groups, &contacts, nets, pairs) else {
            continue;
        };
        if result.len() + choices.len() > MAX_CASES {
            break;
        }
        for ([a, b], [c, d]) in choices {
            let mut name = format!(
                "{positive}/{negative} · {}/{} → {}/{}",
                label(a),
                label(b),
                label(c),
                label(d)
            );
            let mut params = json!({"mode":"si","signal_net":positive,"from_pad":a["id"],"to_pad":c["id"],
              "negative_net":negative,"negative_from_pad":b["id"],"negative_to_pad":d["id"],
              "branch_load_pf":0.0,"max_overshoot_pct":10.0,"max_skew_ps":20.0});
            if let Some(reference) = pair["reference_net"].as_str().filter(|s| !s.is_empty()) {
                params["ground_net"] = json!(reference);
            }
            if result.iter().any(|r: &Value| r["params"] == params) {
                continue;
            }
            if result.iter().any(|r| r["name"] == name) {
                let original = name;
                let mut index = 2;
                loop {
                    name = format!("{original} · {index}");
                    if !result.iter().any(|r| r["name"] == name) {
                        break;
                    }
                    index += 1;
                }
            }
            result.push(json!({"name":name,"params":params}));
        }
    }
    result
}
