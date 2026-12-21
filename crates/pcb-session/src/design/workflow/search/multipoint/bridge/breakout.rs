//! Coupled escape from the two inner pins of a repeated-contact row.
//! A legal crossover can stay on its existing layer, with a fresh tee
//! into the branch instead of shifting antipads into a narrow copper web.
use super::super::{face, point, rows};
use super::{Point, Route, Row, Stage, Value, wire};
type Links = [(usize, usize); 2];

impl Row {
    fn ports(&self, stage: &Stage<'_>) -> Option<Links> {
        let mut links = [(0, 0); 2];
        let cross = 1 - self.axis;
        for (k, leg) in stage.legs.iter().enumerate() {
            let (a, b) = self.links[k];
            let other = &stage.legs[1 - k];
            let (first, last) = self.links[1 - k];
            let midpoint = (other.pins[first].at[cross] + other.pins[last].at[cross]) / 2;
            let inner = [a, b]
                .into_iter()
                .min_by_key(|&i| leg.pins[i].at[cross].abs_diff(midpoint))?;
            let at = leg.pins[inner].at;
            let target = leg
                .pins
                .iter()
                .enumerate()
                .filter(|(i, p)| {
                    *i != a && *i != b && (at[self.axis] - p.at[self.axis]) * self.sign > 0
                })
                .min_by_key(|(_, p)| super::super::paths::short_cost(p.at, at))?
                .0;
            links[k] = (inner, target);
        }
        Some(links)
    }

    fn starts(&self, stage: &Stage<'_>, links: Links) -> Option<[Point; 2]> {
        let cross = 1 - self.axis;
        let mut start = [0, 1].map(|k| stage.legs[k].pins[links[k].0].at);
        let span = start[1][cross] - start[0][cross];
        let width = stage.legs[0].width;
        if span.abs() < width + stage.gap || stage.max_gap < stage.gap {
            return None;
        }
        let need = (span.abs() - width - stage.max_gap).max(0);
        let shift = (need + 1) / 2;
        for (k, pt) in start.iter_mut().enumerate() {
            let pin = &stage.legs[k].pins[links[k].0];
            if pin.play[cross] < shift {
                return None;
            }
            pt[cross] += if k == 0 {
                span.signum()
            } else {
                -span.signum()
            } * shift;
            pt[self.axis] -= self.sign * pin.play[self.axis];
        }
        Some(start)
    }

    pub(super) fn fan(
        &self,
        stage: &Stage<'_>,
        tap: Option<(usize, Point)>,
        clear: &impl Fn(&[Value]) -> bool,
    ) -> Option<(Links, Vec<Value>)> {
        let links = self.ports(stage)?;
        let start = self.starts(stage, links)?;
        let cross = 1 - self.axis;
        let axis = self.axis;
        let width = stage.legs[0].width;
        for step in [4, 3, 2, 1, 0] {
            let mut add = vec![];
            for (k, leg) in stage.legs.iter().enumerate() {
                let (inner, to) = links[k];
                let source = &leg.pins[inner];
                let target = &leg.pins[to];
                let mut knee = start[k];
                knee[axis] = source.at[axis] - self.sign * (source.half[axis] + width * step / 3);
                let mut tip = target.at;
                tip[axis] += self.sign * target.play[axis];
                if let Some((_, via)) = tap.filter(|(index, _)| *index == k) {
                    let run = (knee[axis] - via[axis]) * self.sign;
                    let dir = (via[cross] - knee[cross]).signum();
                    let mut turn = via;
                    turn[cross] = knee[cross] + dir * run;
                    let mut joint = tip;
                    joint[axis] = via[axis];
                    if run < width
                        || (joint[cross] - turn[cross]) * dir < width
                        || (via[cross] - joint[cross]) * dir < width
                        || (joint[axis] - tip[axis]) * self.sign <= 0
                    {
                        break;
                    }
                    add.extend(wire(leg, stage.face, &[start[k], knee, turn, joint, via]));
                    add.extend(wire(leg, stage.face, &[joint, tip]));
                } else {
                    let mut turn = tip;
                    turn[axis] = knee[axis] - self.sign * (tip[cross] - knee[cross]).abs();
                    if (turn[axis] - tip[axis]) * self.sign < 0 {
                        tip[axis] = turn[axis];
                    }
                    if tip[axis].abs_diff(target.at[axis]) > target.play[axis] as u64 {
                        break;
                    }
                    add.extend(wire(leg, stage.face, &[start[k], knee, turn, tip]));
                }
                if k == 1 && clear(&add) {
                    return Some((links, add));
                }
            }
        }
        None
    }

    pub(super) fn preserve(
        &self,
        stage: &Stage<'_>,
        k: usize,
        clear: &impl Fn(&[Value]) -> bool,
    ) -> Option<Route> {
        let leg = &stage.legs[k];
        let [first, last] = leg.vias.as_slice() else {
            return None;
        };
        let inner = self.ports(stage)?[k].0;
        let (a, b) = self.links[k];
        let outer = if a == inner { b } else { a };
        let origin = self.exits(stage, k)[usize::from(outer == b)];
        let mut ends = [point(first, false)?, point(last, false)?];
        ends.sort_by_key(|&pt| super::super::paths::short_cost(pt, origin));
        let [via, tap] = ends;
        if via[1 - self.axis] != origin[1 - self.axis]
            || (via[self.axis] - origin[self.axis]) * self.sign <= 0
        {
            return None;
        }
        let (exits, mut add) = self.fan(stage, Some((k, tap)), clear)?;
        add.extend(wire(leg, stage.face, &[origin, via]));
        // The inner edge clears the adjacent land by the design gap plus
        // a third of the trace width. Fall back to more space at the knees.
        let height = stage.gap + (leg.width + 1) / 2 + leg.width / 3;
        let arch = [height, stage.gap + leg.width, stage.gap + 2 * leg.width]
            .into_iter()
            .map(|h| self.arch(stage, 1 - k, h))
            .find(|a| clear(a))?;
        add.extend(arch);
        if !clear(&add) {
            return None;
        }
        // Retain the original barrels and their inner/back-layer link by
        // identity. The scene must contain both through-via contacts.
        let bridge: Vec<_> = rows(&stage.data["objects"])
            .filter(|o| {
                o["type"] == "track"
                    && face(o) != Some(stage.face)
                    && o["id"].as_str().is_some_and(|id| leg.remove.contains(id))
            })
            .collect();
        if !ends.iter().all(|v| {
            bridge
                .iter()
                .any(|o| point(o, false) == Some(*v) || point(o, true) == Some(*v))
        }) {
            return None;
        }
        add.extend(bridge.into_iter().cloned());
        add.extend(leg.vias.iter().copied().cloned());
        Some(Route {
            kind: "成对扇出",
            links: self.links.map(Some),
            exits: exits.map(Some),
            add,
        })
    }
}
