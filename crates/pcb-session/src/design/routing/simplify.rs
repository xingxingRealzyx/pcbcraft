//! Shorten grid-like detours while preserving both terminals. A proposed
//! shortcut or chamfer has to clear actual copper, including pair rules.
use super::{channels, engineering::channel::ChannelMap, geometry, route_segments, strategy};
use pcb_ir::Point;
use pcb_route::{Router, Style};
use serde_json::{Value, json};
use std::collections::HashSet;

fn direction(from: Point, to: Point) -> [i64; 2] {
    [
        (to.x.raw() - from.x.raw()).signum(),
        (to.y.raw() - from.y.raw()).signum(),
    ]
}

fn turn(a: Point, b: Point, c: Point) -> i64 {
    let enter = direction(a, b);
    let leave = direction(b, c);
    enter[0] * leave[0] + enter[1] * leave[1]
}

fn shortcut(points: &[Point], clear: &impl Fn(&[Point]) -> bool) -> Vec<Point> {
    let mut output = vec![points[0]];
    let mut at = 0;
    while at + 1 < points.len() {
        let mut next = at + 1;
        for j in ((at + 2)..=usize::min(at + 20, points.len() - 1)).rev() {
            let choice = Router::candidates(points[at], points[j], Style::FortyFive)
                .into_iter()
                .find(|path| {
                    let last = path.len() - 1;
                    let len = output.len();
                    (len < 2 || turn(output[len - 2], output[len - 1], path[1]) > 0)
                        && (j + 1 == points.len()
                            || turn(path[last - 1], path[last], points[j + 1]) > 0)
                        && clear(path)
                });
            if let Some(path) = choice {
                output.extend_from_slice(&path[1..path.len() - 1]);
                next = j;
                break;
            }
        }
        output.push(points[next]);
        at = next;
    }
    output
}

pub(super) fn chamfer(
    points: &[Point],
    clear: &impl Fn(&[Point]) -> bool,
    width: i64,
) -> Vec<Point> {
    let mut result = vec![points[0]];
    for w in points.windows(3) {
        let prev = *result.last().unwrap();
        let (joint, next) = (w[1], w[2]);
        if direction(prev, joint) == direction(joint, next) {
            continue;
        }
        if turn(prev, joint, next) == 0 {
            let edge = |pt: Point| {
                (pt.x.raw() - joint.x.raw())
                    .abs()
                    .max((pt.y.raw() - joint.y.raw()).abs())
            };
            let d = (edge(prev).min(edge(next)) / 2).min(2 * width);
            let trim = |pt: Point, offset: i64| {
                let [dx, dy] = direction(joint, pt);
                Point::new(joint.x.raw() + dx * offset, joint.y.raw() + dy * offset)
            };
            if let Some(pair) = [d, d / 2, d / 4]
                .into_iter()
                .filter(|&off| off >= width / 4 && off > 0)
                .map(|off| [trim(prev, off), trim(next, off)])
                .find(|pts| clear(pts))
            {
                result.extend(pair);
                continue;
            }
        }
        result.push(joint);
    }
    result.push(*points.last().unwrap());
    result
}

pub(super) fn path(
    board: &Value,
    net: &str,
    layer: &str,
    width: i64,
    gap: i64,
    points: Vec<Point>,
) -> Vec<Point> {
    if points.len() < 3 || points.len() > 256 {
        return points;
    }
    let mut scene = strategy::checked_board(board);
    strategy::set_obstacle_gaps(&mut scene, &[json!({"net":net,"layer":layer})]);
    let adopted = HashSet::new();
    let check = geometry::route_check(&scene, &adopted, gap);
    let map = ChannelMap::new(board, net);
    let extra = |p: &[Point]| channels::penalty(&map, layer, width, p);
    let clear = |p: &[Point]| {
        extra(p).is_some() && check(&route_segments("simplify", 0, p, net, layer, width))
    };
    let path = shortcut(&points, &clear);
    let result = chamfer(&path, &clear, width);
    if clear(&result) && (map.is_empty() || extra(&result) <= extra(&points)) {
        result
    } else {
        points
    }
}
