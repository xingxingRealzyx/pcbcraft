//! Search the two allowed foils in order of increasing via count.
//! Each node represents a pair of through holes. Edges carry both traces.
use super::{Bridge, HashSet, Result, Value, detours, n, routing, rows, traces, xy};

const MAX_COLUMNS: usize = 64;
const MAX_REVIEWS: usize = 12;

type Legs = [Vec<Value>; 2];

struct Station {
    vias: [Value; 2],
    start: Option<Legs>,
    end: Option<Legs>,
}

struct Corridor {
    axis: usize,
    pitch: i64,
    mins: [i64; 2],
    span: i64,
    sign: i64,
    side: i64,
}

impl Corridor {
    // Include narrow openings between obstacles that uniform sampling
    // would miss. Bounds propose locations only, never grant clearance.
    fn distances(&self, bridge: &Bridge, scene: &Value) -> Vec<i64> {
        let origin = xy(bridge.pads[0][0])[self.axis];
        let k = 1 - self.axis;
        let cross = bridge.pads.into_iter().flatten().map(|p| xy(p)[k]);
        let low = cross.clone().min().unwrap() - self.pitch;
        let high = cross.max().unwrap() + self.pitch;
        let [first, last] = [self.mins[0], self.span - self.mins[1]];
        let mut xs = vec![first, last];
        for o in rows(scene) {
            if !matches!(
                o["type"].as_str(),
                Some("track" | "via" | "pad" | "keepout")
            ) {
                continue;
            }
            let margin = i128::from(n(o, "routing_clearance", 0))
                + i128::from(bridge.size.diameter + 1) / 2
                + 1;
            let Some(bounds) = routing::expanded_bounds(o, margin) else {
                continue;
            };
            if bounds[k] > high || bounds[k + 2] < low {
                continue;
            }
            for x in [bounds[self.axis], bounds[self.axis + 2]] {
                let d = (x.clamp(-6_000_000_000, 6_000_000_000) - origin) * self.sign;
                if (first..=last).contains(&d) {
                    xs.push(d);
                }
            }
        }
        xs.sort_unstable();
        xs.dedup();
        let mut result = vec![first, last];
        // Reserve some probes for uniform sampling even on dense boards.
        for i in 1..16 {
            result.push(first + (last - first) * i / 16);
        }
        let mids = xs.windows(2).map(|w| (w[0] + w[1]) / 2).collect::<Vec<_>>();
        for candidates in [mids, xs] {
            let count = candidates.len().min(MAX_COLUMNS - result.len());
            for i in 0..count {
                result.push(candidates[i * candidates.len() / count]);
            }
        }
        result.sort_unstable();
        result.dedup();
        result
    }

    fn stations(
        &self,
        bridge: &Bridge,
        scene: &Value,
        template: &Value,
        clear: &impl Fn(&[Value]) -> bool,
        free: &impl Fn(&[Value]) -> bool,
    ) -> Vec<Station> {
        let mut stations = vec![];
        for d in self.distances(bridge, scene) {
            let a = bridge.launch(0, self.axis, self.pitch, d, template);
            let b = bridge.launch(1, self.axis, self.pitch, self.span - d, template);
            let same_lane = xy(&a.vias[0]) == xy(&b.vias[0]);
            let can_enter = a.tracks.iter().all(|t| clear(t));
            let can_exit = b.tracks.iter().all(|t| clear(t));
            if clear(&a.vias) && free(&a.vias) {
                stations.push(Station {
                    vias: a.vias,
                    start: can_enter.then_some(a.tracks),
                    end: (same_lane && can_exit).then(|| b.tracks.clone()),
                });
            }
            if !same_lane && clear(&b.vias) && free(&b.vias) {
                stations.push(Station {
                    vias: b.vias,
                    start: None,
                    end: can_exit.then_some(b.tracks),
                });
            }
        }
        stations
    }

    // Narrow the pair symmetrically right at the holes, avoiding long
    // uncoupled tangents at every intermediate station. If the rows are
    // offset, stagger the diagonal joins just like same-foil routing.
    fn edge(&self, bridge: &Bridge, a: &Station, b: &Station, foil: &str) -> Option<Legs> {
        let axis = self.axis;
        let [first, last] = [a, b].map(|s| xy(&s.vias[0]));
        let span = self.sign * (last[axis] - first[axis]);
        let shift = self.side * (last[1 - axis] - first[1 - axis]);
        let pitch = bridge.width + bridge.gap;
        let extra = self.pitch - pitch;
        let inset = (extra + 1) / 2;
        if span < self.pitch.max(2 * inset + bridge.width) {
            return None;
        }
        let stagger = detours::stagger_nm(pitch);
        let start = (span - shift.abs() - stagger) / 2;
        if shift != 0 && start < inset + bridge.width {
            return None;
        }
        let world = |[x, y]: [i64; 2]| {
            let mut point = first;
            point[axis] += x * self.sign;
            point[1 - axis] += y * self.side;
            point
        };
        Some([0, 1].map(|leg| {
            let delta = if leg == 0 { extra / 2 } else { inset };
            let y = extra / 2;
            let mut points = vec![xy(&a.vias[leg])];
            if shift == 0 {
                let v = y + i64::from(leg == 1) * pitch;
                points.extend([[delta, v], [span - delta, v]].map(world));
            } else {
                points.extend(
                    detours::advance(
                        [delta, y],
                        [span - delta, y + shift],
                        start,
                        pitch,
                        stagger,
                        i64::from(leg == 1),
                    )
                    .map(world),
                );
            }
            points.push(xy(&b.vias[leg]));
            points.dedup();
            points
                .windows(2)
                .map(|w| traces::track(w[0], w[1], bridge.nets[leg], foil, bridge.width))
                .collect()
        }))
    }
}

impl Bridge<'_> {
    pub(super) fn relay(
        &self,
        scene: &Value,
        axis: usize,
        pitch: i64,
        mins: [i64; 2],
        template: &Value,
        free: &impl Fn(&[Value]) -> bool,
    ) -> Result<Option<Value>> {
        let [first, last] = self.pads[0].map(xy);
        let corridor = Corridor {
            axis,
            pitch,
            mins,
            span: (last[axis] - first[axis]).abs(),
            sign: (last[axis] - first[axis]).signum(),
            side: (xy(self.pads[1][0])[1 - axis] - first[1 - axis]).signum(),
        };
        let ignore = HashSet::new();
        let clear = detours::check(scene, &ignore, 0);
        let nodes = corridor.stations(self, scene, template, &clear, free);
        let size = nodes.len();
        if !nodes.iter().any(|n| n.end.is_some()) {
            return Ok(None);
        }
        // The first arrival on a given foil dominates any later arrival
        // at the same station. Keep its predecessor for reconstruction.
        let mut seen = vec![[None; 2]; size];
        let mut active = Vec::new();
        for (i, node) in nodes.iter().enumerate() {
            if node.start.is_some() {
                seen[i][1] = Some(i);
                active.push(i);
            }
        }
        // A wide connector stays uncoupled until its first station. Try
        // the shortest such leads before minimising the alternate span.
        let wide = |end: usize| {
            xy(self.pads[0][end])[1 - axis].abs_diff(xy(self.pads[1][end])[1 - axis])
                > (self.width + self.gap) as u64
        };
        if wide(0) {
            active.reverse();
        }
        let wide_end = wide(1);
        let mut reviews = 0;
        for count in 1..self.limit {
            let mut next = vec![];
            let parity = count % 2;
            for &i in active.iter().rev() {
                for offset in 1..size - i {
                    let j = if parity == 1 && wide_end {
                        size - offset
                    } else {
                        i + offset
                    };
                    if seen[j][1 - parity].is_some()
                        || (count + 1 == self.limit && nodes[j].end.is_none())
                    {
                        continue;
                    }
                    let Some(legs) = corridor.edge(self, &nodes[i], &nodes[j], self.foil(count))
                    else {
                        continue;
                    };
                    if legs.iter().any(|tracks| !clear(tracks)) {
                        continue;
                    }
                    seen[j][1 - parity] = Some(i);
                    next.push(j);
                    if parity == 1 && nodes[j].end.is_some() {
                        let mut path = vec![j];
                        let mut index = j;
                        for step in (1..=count).rev() {
                            index = seen[index][1 - step % 2].unwrap();
                            path.push(index);
                        }
                        path.reverse();
                        let legs = corridor.assemble(self, &nodes, &path);
                        if let Some(report) = self.finish(scene, legs)? {
                            return Ok(Some(report));
                        }
                        reviews += 1;
                        if reviews >= MAX_REVIEWS {
                            return Ok(None);
                        }
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            next.sort_unstable();
            active = next;
        }
        Ok(None)
    }
}

impl Corridor {
    fn assemble(&self, bridge: &Bridge, nodes: &[Station], path: &[usize]) -> Legs {
        let first = &nodes[path[0]];
        let mut legs = first.start.clone().unwrap();
        for (leg, via) in legs.iter_mut().zip(&first.vias) {
            leg.push(via.clone());
        }
        for (i, pair) in path.windows(2).enumerate() {
            let [a, b] = [&nodes[pair[0]], &nodes[pair[1]]];
            let edge = self.edge(bridge, a, b, bridge.foil(i + 1)).unwrap();
            for ((leg, tracks), via) in legs.iter_mut().zip(edge).zip(&b.vias) {
                leg.extend(tracks);
                leg.push(via.clone());
            }
        }
        let end = nodes[*path.last().unwrap()].end.as_ref().unwrap();
        for (leg, tracks) in legs.iter_mut().zip(end) {
            leg.extend(tracks.iter().cloned());
        }
        legs
    }
}
