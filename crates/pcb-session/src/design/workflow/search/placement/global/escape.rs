//! Cost of escaping a fixed pad on its own copper layer. This inexpensive
//! field scores many footprints and headings. It is deliberately local and
//! approximate; the actual router and DRC always use full copper geometry.
use super::{Area, Point, Rect, Reverse, distance, minus};
use std::collections::BinaryHeap;

const RADIUS: i64 = 64;
const SIDE: usize = 129;

pub(super) struct Escape {
    origin: Point,
    unit: i64,
    costs: Vec<i64>,
}
impl Escape {
    pub fn build(area: &Area<'_, '_>, origin: Point, face: &str, net: &str) -> Self {
        let scene = area.scene;
        let unit = scene.grid.clamp(100_000, 150_000);
        let mut blocked = vec![false; SIDE * SIDE];
        let margin = scene.gap + scene.width / 2;
        let mut paint = |rect: Rect| {
            let rect = rect.grow(margin);
            let lo = minus(rect.lo, origin).map(|d| (-(-d).div_euclid(unit)).max(-RADIUS));
            let hi = minus(rect.hi, origin).map(|d| d.div_euclid(unit).min(RADIUS));
            for y in lo[1]..=hi[1] {
                for x in lo[0]..=hi[0] {
                    blocked[cell(x, y)] = true;
                }
            }
        };
        for b in &scene.blocks {
            if (b.face.is_empty() || b.face == face)
                && b.copper.is_some_and(|n| n != net)
                && !area.members.contains_key(b.owner)
                && b.via_net.is_none_or(|n| !area.nets.contains(n))
            {
                paint(b.rect);
            }
        }
        for t in &scene.tracks {
            if t.face == face && !area.nets.contains(t.net) {
                paint(t.rect);
            }
        }
        let mut costs = vec![i64::MAX; SIDE * SIDE];
        costs[cell(0, 0)] = 0;
        let mut queue = BinaryHeap::from([Reverse((0, 0_i64, 0_i64))]);
        while let Some(Reverse((cost, x, y))) = queue.pop() {
            if cost > costs[cell(x, y)] {
                continue;
            }
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let (a, b) = (x + dx, y + dy);
                    if a.abs() > RADIUS || b.abs() > RADIUS || (dx == 0 && dy == 0) {
                        continue;
                    }
                    let i = cell(a, b);
                    let estimate = cost
                        + if dx == 0 || dy == 0 {
                            unit
                        } else {
                            unit * 1414 / 1000
                        };
                    if !blocked[i] && estimate < costs[i] {
                        costs[i] = estimate;
                        queue.push(Reverse((estimate, a, b)));
                    }
                }
            }
        }
        Self {
            origin,
            unit,
            costs,
        }
    }
    pub fn excess(&self, p: Point) -> i64 {
        let delta = minus(p, self.origin);
        let [x, y] = delta.map(|v| (v + v.signum() * self.unit / 2) / self.unit);
        if x.abs() > RADIUS || y.abs() > RADIUS {
            return 0;
        }
        (self.costs[cell(x, y)] - distance(delta) - self.unit).clamp(0, 32 * self.unit)
    }
}

fn cell(x: i64, y: i64) -> usize {
    usize::try_from(y + RADIUS).unwrap() * SIDE + usize::try_from(x + RADIUS).unwrap()
}
