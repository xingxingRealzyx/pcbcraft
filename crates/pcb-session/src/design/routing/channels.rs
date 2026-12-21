//! Differential channels have a hard core and two graded preference zones.
//! Use the same multipliers for the raster and the visibility router. Width
//! and clearance remain physical inputs, never variables in this preference.
#[cfg(test)]
mod tests;
use super::engineering::channel::{ChannelMap, Hit};
use pcb_ir::Point;

pub(in crate::design) fn factor(hit: Hit) -> Option<u32> {
    match hit {
        Hit::Clear => Some(0),
        Hit::Nearby => Some(2),
        Hit::Component => Some(12),
        Hit::Forbidden => None,
    }
}

fn coords(p: Point) -> [i64; 2] {
    [p.x.raw(), p.y.raw()]
}

/// Additional cost in thousandths of a nanometre, as in `pcb_route`'s
/// octile distance. Long legs may only graze the protection margin. Price
/// the affected part, but always check the *entire* edge for an intrusion.
pub(super) fn penalty(map: &ChannelMap, layer: &str, width: i64, path: &[Point]) -> Option<u128> {
    if map.is_empty() {
        return Some(0);
    }
    let mut extra = 0;
    for edge in path.windows(2) {
        let (a, b) = (coords(edge[0]), coords(edge[1]));
        let weight = factor(map.evaluate(layer, a, b, width))?;
        if weight == 0 {
            continue;
        }
        let length = length(edge);
        let count = a[0]
            .abs_diff(b[0])
            .max(a[1].abs_diff(b[1]))
            .div_ceil(250_000)
            .clamp(1, 64);
        if count == 1 {
            extra += length * u128::from(weight);
            continue;
        }
        // Route edges are axis-aligned or 45 degrees. Split both coordinates
        // at the same integer distance, also for decreasing coordinates.
        let at = |step: u64| {
            [0, 1].map(|i| {
                let base = i128::from(a[i]);
                (base + (i128::from(b[i]) - base) * i128::from(step) / i128::from(count)) as i64
            })
        };
        let mut cost = 0;
        let mut start = a;
        for step in 1..=count {
            let end = at(step);
            cost += u128::from(factor(map.evaluate(layer, start, end, width))?);
            start = end;
        }
        extra += length * cost / u128::from(count);
    }
    Some(extra)
}

pub(super) fn length(path: &[Point]) -> u128 {
    path.windows(2)
        .map(|edge| {
            let (a, b) = (coords(edge[0]), coords(edge[1]));
            let [dx, dy] = [0, 1].map(|i| u128::from(a[i].abs_diff(b[i])));
            dx.max(dy) * 1000 + dx.min(dy) * 414
        })
        .sum()
}

pub(super) fn issue(net: &str, layer: &str) -> serde_json::Value {
    serde_json::json!({"code":"PAIR_CHANNEL_CROSSING","severity":"error","net":net,"layer":layer,
        "message":format!("{layer} 层网络 {net} 进入差分走线之间")})
}
