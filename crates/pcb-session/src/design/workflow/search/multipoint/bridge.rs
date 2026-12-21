//! Two contacts per leg on a shared row, e.g. a reversible connector.
//! Try each side of the row. A required crossover may reuse a pair of
//! through vias on a short link behind that row instead of a long stub.
mod breakout;
use super::{Point, Route, Stage, geometry, paths::wire};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

struct Row {
    axis: usize,
    links: [(usize, usize); 2],
    edge: i64,
    sign: i64,
}

fn rows(stage: &Stage<'_>) -> Vec<Row> {
    let mut rows = vec![];
    for axis in [0, 1] {
        let mut groups = BTreeMap::<_, [Vec<usize>; 2]>::new();
        for (k, leg) in stage.legs.iter().enumerate() {
            for (i, pin) in leg.pins.iter().enumerate() {
                if let Some(parent) = pin.pad["parent"].as_str() {
                    groups.entry((parent, pin.at[axis])).or_default()[k].push(i);
                }
            }
        }
        for ((_, at), [p, n]) in groups {
            let ([a, b], [c, d]) = (p.as_slice(), n.as_slice()) else {
                continue;
            };
            let links = [(*a, *b), (*c, *d)];
            let height = links
                .iter()
                .enumerate()
                .flat_map(|(k, &(i, j))| [i, j].map(|index| stage.legs[k].pins[index].half[axis]))
                .max()
                .unwrap();
            let direction: i64 = stage
                .legs
                .iter()
                .flat_map(|l| &l.pins)
                .map(|p| (at - p.at[axis]).signum())
                .sum();
            let sign = if direction == 0 {
                1
            } else {
                direction.signum()
            };
            for s in [sign, -sign] {
                rows.push(Row {
                    axis,
                    links,
                    edge: at + s * height,
                    sign: s,
                });
            }
        }
    }
    rows
}

impl Row {
    fn exits(&self, stage: &Stage<'_>, k: usize) -> [Point; 2] {
        let (i, j) = self.links[k];
        [i, j].map(|i| {
            // Use the same row datum on both sides of a crossover. Clipping
            // the arch to the edges removes two land radii on one leg but
            // only one on the leg with the tee.
            stage.legs[k].pins[i].at
        })
    }

    fn arch(&self, stage: &Stage<'_>, index: usize, distance: i64) -> Vec<Value> {
        let leg = &stage.legs[index];
        let [a, b] = self.exits(stage, index);
        let cross = 1 - self.axis;
        let run = b[cross] - a[cross];
        let bend = (run.abs() / 3).min(distance).max(0);
        let mut left = a;
        let mut right = b;
        left[self.axis] = self.edge + self.sign * (distance - bend);
        right[self.axis] = left[self.axis];
        let mut first = left;
        let mut last = right;
        first[self.axis] += self.sign * bend;
        last[self.axis] = first[self.axis];
        first[cross] += run.signum() * bend;
        last[cross] -= run.signum() * bend;
        wire(leg, stage.face, &[a, left, first, last, right, b])
    }

    fn cross(
        &self,
        stage: &Stage<'_>,
        index: usize,
        extra: i64,
        spread: bool,
    ) -> Option<Vec<Value>> {
        let leg = &stage.legs[index];
        let [v1, v2] = leg.vias.as_slice() else {
            return None;
        };
        let diameter = v1["diameter"].as_i64()?;
        if v1["diameter"] != v2["diameter"] || v1["drill"] != v2["drill"] || stage.layers.len() < 2
        {
            return None;
        }
        let face = stage.layers.iter().rev().find(|l| {
            **l != stage.face && super::engineering::automatic_layer(stage.data, leg.net, l)
        })?;
        let width = leg.width;
        let distance = (diameter + 1) / 2 + stage.gap + extra;
        let [a, b] = self.exits(stage, index);
        let [mut left, mut right] = [a, b].map(|mut v| {
            v[self.axis] = self.edge + self.sign * distance;
            v
        });
        let lateral = 1 - self.axis;
        if spread {
            // Leave a copper web between antipads. Spread only the via
            // beyond the outside pin. The inside via remains between its neighbours.
            let [first, last] = self.exits(stage, 1 - index);
            let lower = first[lateral].min(last[lateral]);
            let upper = first[lateral].max(last[lateral]);
            for pt in [&mut left, &mut right] {
                let dir = i64::from(pt[lateral] > upper) - i64::from(pt[lateral] < lower);
                pt[lateral] += dir * (distance - width / 3);
            }
        }
        if (left[1 - self.axis] - right[1 - self.axis]).abs() < diameter + stage.gap {
            return None;
        }
        let mut add = vec![];
        for (pt, source) in [(left, a), (right, b)] {
            add.push(json!({"id":"temporary-via","type":"via","net":leg.net,"layer":stage.layers[0],"end_layer":stage.layers.last(),
                "layers":stage.layers,"x":pt[0],"y":pt[1],"diameter":diameter,"drill":v1["drill"]}));
            let mut knee = source;
            knee[self.axis] = pt[self.axis] - self.sign * (source[lateral] - pt[lateral]).abs();
            add.extend(wire(leg, stage.face, &[source, knee, pt]));
        }
        add.extend(wire(leg, face, &[left, right]));
        // The opposite leg must pass around the via, including diagonal
        // clearance at both knees. Excess width would obstruct adjacent pads.
        let high = distance + (diameter + width + 1) / 2 + stage.gap + width / 3;
        let arch = self.arch(stage, 1 - index, high);
        let peer = json!({"objects":add});
        if !geometry::route_check(&peer, &HashSet::new(), stage.gap)(&arch) {
            return None;
        }
        add.extend(arch);
        Some(add)
    }
}

pub(super) fn seeds(stage: &Stage<'_>, clear: &impl Fn(&[Value]) -> bool) -> Vec<Route> {
    let mut out = Vec::new();
    let w = stage.legs[0].width;
    for row in rows(stage).iter().take(8) {
        let links = row.links.map(Some);
        for k in [0, 1] {
            if let Some(seed) = row.preserve(stage, k, &clear) {
                out.push(seed);
            }
            let flat = row.arch(stage, k, stage.gap + w);
            if clear(&flat) {
                let mut partial = [None; 2];
                partial[k] = links[k];
                out.push(Route {
                    links: partial,
                    add: flat,
                    kind: "同层分支",
                    ..Route::default()
                });
            }
            for spread in [true, false] {
                for extra in [0, w / 2, w] {
                    if let Some(add) = row.cross(stage, k, extra, spread)
                        && clear(&add)
                    {
                        let mut route = Route {
                            links,
                            add,
                            kind: if spread {
                                "错位换层"
                            } else {
                                "跨层短接"
                            },
                            ..Route::default()
                        };
                        if let Some((exits, more)) = row.fan(stage, None, &clear) {
                            route.exits = exits.map(Some);
                            route.add.extend(more);
                        }
                        out.push(route);
                        break;
                    }
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::{Branch, Pin, rows as objects};
    use super::*;

    #[test]
    fn reversible_contact_row_can_retain_both_vias_and_the_original_back_link() {
        let pad = |net: &str, x: i64, y: i64| {
            json!({"type":"pad","layer":"F.Cu","mount":"smd",
          "shape":"rect","net":net,"parent":if y==0 {"port"}else{"part"},
          "x":x,"y":y,"w":660_000,"h":1_200_000})
        };
        let via = |id: &str, x: i64, y: i64| {
            json!({"type":"via","layer":"F.Cu","net":"b","id":id,
          "x":x,"y":y,"diameter":400_000,"drill":200_000,"layers":["F.Cu","B.Cu"]})
        };
        let input = json!({"objects":[
            pad("a",-500_000,0),pad("a",1_500_000,0),pad("a",-1_700_000,3_000_000),
            pad("b",-1_500_000,0),pad("b",500_000,0),pad("b",1_700_000,3_000_000),
            via("first",-1_500_000,-1_200_000),via("last",2_900_000,1_350_000),
            {"type":"track","id":"back","layer":"B.Cu","net":"b","width":200_000,
            "x":-1_500_000,"y":-1_200_000,"x2":2_900_000,"y2":1_350_000}
        ]});
        let legs = ["a", "b"].map(|net| {
            let all = || objects(&input["objects"]).filter(move |o| o["net"] == net);
            Branch {
                net,
                width: 200_000,
                pins: all()
                    .filter(|v| v["type"] == "pad")
                    .map(|p| Pin::read(p, 200_000).unwrap())
                    .collect(),
                vias: all().filter(|v| v["type"] == "via").collect(),
                remove: all().filter_map(|v| v["id"].as_str()).collect(),
            }
        });
        let stage = Stage {
            data: &input,
            legs,
            layers: vec!["F.Cu".into(), "B.Cu".into()],
            face: "F.Cu",
            gap: 150_000,
            max_gap: 400_000,
        };
        let row = rows(&stage).remove(0);
        let ignore = ["back", "first", "last"]
            .map(str::to_owned)
            .into_iter()
            .collect();
        let clear = geometry::route_check(&input, &ignore, stage.gap);
        let option = row.preserve(&stage, 1, &clear).unwrap();
        assert!(option.exits.iter().all(Option::is_some));
        for fixed in objects(&input["objects"]).filter(|v| v["id"].is_string()) {
            assert!(option.add.contains(fixed));
        }
        assert!(
            option
                .add
                .iter()
                .filter(|v| v["layer"] == "F.Cu" && v["type"] == "track")
                .all(|v| v["width"] == 200_000)
        );
        assert!(row.preserve(&stage, 1, &|_| false).is_none());
    }
}
