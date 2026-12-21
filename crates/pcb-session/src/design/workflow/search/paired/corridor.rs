//! Joint launch and landing for series components feeding staggered pads.
//! The frame points from the source towards the sink. Along the trunk the
//! diagonal is offset by the normal pitch, not by the horizontal spacing.
use super::{Chain, Draft, Frame, Part, coord, items, layer, limits, xy};
use serde_json::{Value, json};

fn height(frame: Frame, pad: &Value) -> Option<i64> {
    Frame {
        x: frame.y,
        y: frame.x,
    }
    .width(pad)
}

fn terminal<'a>(data: &'a Value, frame: Frame, c: &Chain<'_>) -> Option<&'a Value> {
    let end = *c.points.last()?;
    items(&data["objects"]).iter().find(|o| {
        o["type"] == "pad"
            && o["net"] == c.pad["net"]
            && layer(o) == layer(c.pad)
            && o["id"] != c.pad["id"]
            && xy(o) == Some(frame.world(end))
            && rectangular(o)
    })
}

fn rectangular(pad: &Value) -> bool {
    pad["shape"] == "rect"
        && pad["mount"] == "smd"
        && pad.get("contours").is_none()
        && pad["drill"].as_i64().unwrap_or(0) == 0
}

fn half_play(frame: Frame, pad: &Value, width: i64) -> Option<i64> {
    // Keep the complete end cap and a positive manufacturing margin inside
    // the rectangle. Do not use mere edge contact to make a shorter branch.
    let margin = width / 2 + width / 20;
    let play = frame.width(pad)? / 2 - margin;
    (rectangular(pad) && height(frame, pad)? / 2 >= margin && play >= 0).then_some(play)
}

pub(super) struct Channel<'a, 'b> {
    pub data: &'a Value,
    pub frame: Frame,
    pub parts: [Part<'a>; 2],
    pub pairs: [&'a Value; 2],
    pub input: &'b [Chain<'a>; 2],
    pub output: &'b [Chain<'a>; 2],
    pub floor: i64,
}

impl Channel<'_, '_> {
    // Solve the centers of the two series parts and both output lanes
    // together. One lane terminates on the near pad, the other must pass
    // outside its copper before turning into the farther pad.
    pub fn aligned(&self, margin: i64, bias: i64) -> Option<Draft> {
        let frame = self.frame;
        let [positive, negative] = self.output;
        let [left, right] = [
            terminal(self.data, frame, positive)?,
            terminal(self.data, frame, negative)?,
        ];
        let [(x0, y0), (x1, y1)] = [frame.local(xy(left)?), frame.local(xy(right)?)];
        if x0 != x1 || y0 == y1 || positive.points[0].1 != negative.points[0].1 {
            return None;
        }
        let width = positive.width;
        let side = layer(positive.pad);
        let gap = limits(self.data, self.pairs[1], side, "track")?;
        let max = coord(&self.pairs[1]["max_gap"])?;
        let (near, far, sign) = if y0 < y1 {
            (left, right, 1)
        } else {
            (right, left, -1)
        };
        let near_x = x0 + sign * (half_play(frame, near, width)? - margin).max(0);
        // Max gap is an upper bound. Use only enough pitch to get the
        // outer lane past the near land with clearance and landing margin.
        let clearance = limits(self.data, self.pairs[1], side, "pad")?.max(gap);
        let needed = frame.width(near)? / 2 + (width + 1) / 2 + clearance - (near_x - x0).abs();
        let pitch = (needed + margin + width / 20)
            .max(width + gap)
            .min(width + max);
        let outer = near_x + sign * pitch;
        if pitch < needed || pitch < width + gap {
            return None;
        }
        let lanes = if sign > 0 {
            [near_x, outer]
        } else {
            [outer, near_x]
        };
        let span = (self.floor + width / 20).max(pitch);
        let inset = (span - pitch) / 2;
        if inset
            > half_play(frame, positive.pad, width)?.min(half_play(frame, negative.pad, width)?)
        {
            return None;
        }
        let centers = [lanes[0] - inset, lanes[1] + inset];
        let mut draft = self.escape(centers, bias)?;
        for i in 0..2 {
            let chain = &self.output[i];
            let part = self.parts[i];
            let delta = centers[i] - chain.points[0].0;
            if delta != 0 {
                let (dx, dy) = frame.world((delta, 0));
                let (cx, cy) = xy(part.body)?;
                draft
                    .updates
                    .push(json!({"id":part.body["id"],"changes":{"x":cx+dx,"y":cy+dy}}));
            }
            let mut path = vec![(lanes[i], chain.points[0].1)];
            if lanes[i] == near_x {
                path.push((near_x, y0.min(y1)));
            } else {
                let turn = y0.min(y1) + height(frame, near)? / 2 + width;
                let last = y0.max(y1);
                if last <= turn + width / 2 {
                    return None;
                }
                // A single 45-degree entry. Keep the end inside the far pad.
                let end = outer - sign * (last - turn);
                if (end - x0).abs() > half_play(frame, far, width)? {
                    return None;
                }
                path.extend([(outer, turn), (end, last)]);
            }
            draft.reconnect(frame, chain, chain.edges.len(), &path)?;
        }
        Some(draft)
    }

    // Keep copper attached to both ends of the component. A ground via
    // in the middle of a wide pin row may require a longer straight launch.
    fn escape(&self, centers: [i64; 2], bias: i64) -> Option<Draft> {
        let scene = crate::design::engineering::routing_scene(self.data);
        let ignore = self
            .input
            .iter()
            .flat_map(|line| line.edges.iter())
            .chain(self.parts.iter().flat_map(|part| part.pads.iter()))
            .filter_map(|o| o["id"].as_str().map(str::to_owned))
            .collect();
        let gap = self.data["rules"]["clearance"].as_i64().unwrap_or_default();
        let check = crate::design::geometry::route_check(&scene, &ignore, gap);
        (0..=8)
            .filter_map(|i| self.launch(centers, bias, i * self.input[0].width / 4))
            .find(|draft| check(&draft.add))
    }

    fn launch(&self, centers: [i64; 2], bias: i64, extra: i64) -> Option<Draft> {
        let frame = self.frame;
        let [positive, negative] = self.input;
        let left = terminal(self.data, frame, positive)?;
        let right = terminal(self.data, frame, negative)?;
        let (x0, y) = frame.local(xy(left)?);
        let (x1, other) = frame.local(xy(right)?);
        let stop = positive.points[0].1;
        let width = positive.width;
        if x0 >= x1 || y != other || stop <= y || negative.points[0].1 != stop {
            return None;
        }
        let low = width + limits(self.data, self.pairs[0], layer(positive.pad), "track")?;
        let high = width + coord(&self.pairs[0]["max_gap"])?;
        let span = centers[1] - centers[0];
        let play =
            half_play(frame, positive.pad, width)?.min(half_play(frame, negative.pad, width)?);
        let pitch = low.max(span - 2 * play);
        if pitch > high || pitch > span || pitch > x1 - x0 {
            return None;
        }
        let spread = (x1 - x0 - pitch) / 2;
        // Both launch diagonals have integer length. An odd span can
        // increase the actual pitch by one nanometre.
        let pitch = x1 - x0 - 2 * spread;
        if pitch > high || pitch > span {
            return None;
        }
        let inset = (span - pitch) / 2;
        let start = y + height(frame, left)?.max(height(frame, right)?) / 2 + extra;
        let shift = centers[0] + inset - x0 - spread;
        let lead = if shift == 0 {
            0
        } else {
            ((std::f64::consts::SQRT_2 - 1.) * pitch as f64).ceil() as i64
        };
        let room = stop - start - spread - shift.abs() - lead;
        if room < 4 * width {
            return None;
        }
        let bend = start + spread + room * bias / 4;
        let mut draft = Draft::default();
        for (i, &x) in [x0, x1].iter().enumerate() {
            let from = if i == 0 { x + spread } else { x - spread };
            let to = from + shift;
            let mut path = vec![(to, stop)];
            if shift != 0 {
                let knee = bend + if (shift < 0) == (i == 1) { lead } else { 0 };
                path.extend([(to, knee + shift.abs()), (from, knee)]);
            }
            path.extend([(from, start + spread), (x, start), (x, y)]);
            let c = &self.input[i];
            draft.replace(frame, c, c.edges.len(), &path)?;
        }
        Some(draft)
    }
}
